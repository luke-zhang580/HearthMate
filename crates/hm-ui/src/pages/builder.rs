//! M-05 组卡器（对照 `src/renderer/src/appBuilder.ts`；规则对照 `src/shared/deckBuilder.ts` /
//! `src/shared/curve.ts`，已下沉到 `hm_contract::deck_rules`，这里一条都不复刻）。
//!
//! DOM 与 `src/renderer/index.html` 的 `#builder-section`（2722–2877 行）+ `appBuilder.ts` 渲染出的结构逐元素
//! 对应：职业下拉包进 `.builder-hero-pick` 并带职业方块（`syncBuilderHeroTile`）、格式 / 类型 / 稀有度 / 费用
//! 下拉、搜卡框、标准过期提示、结果区（骨架 + `aria-busy` / 结果行）、草稿环 + 计数 / 曲线、草稿行、
//! 编码 / 存入卡组库 / 复制 / 清空 + `#builder-msg` 三态、载入卡组码、`#builder-code` 与图标复制按钮。
//!
//! 页内状态放 `thread_local` 的 [`model::BuilderMemory`]（TS 的模块级变量与常驻 DOM 同寿命：卡组库页切走
//! 再切回，草稿 / 结果 / 下拉值照旧）；挂载中的页面登记一组刷新信号，底账某一块变了就刷新对应信号。
//!
//! 对外接口（`impl/r9/WASM-BRIEF-w2B.md` §3）：
//! - [`BuilderSection`]：渲染 `<section id="builder-section" class="col-12">` 整块（卡组库页在原位放置）；
//! - 存入卡组库成功后调 `crate::pages::decklib::request_reload()`（w2-ui-decklib 提供）。
//!
//! 与 TS 的差异（交付报告里逐条列出）：草稿行 / 结果行沿用 TS 组卡器自己的行结构（`builderRowBody`），
//! 不走公共 `CardRow`（TS 也没走 `cardRow.ts`，换成 `CardRow` 会多出 `.shade` / `.cnt` 槽、截图对拍不过）；
//! 编码回包记下的是**取牌时**的草稿版本（TS 记回包时的版本：编码在途时改了草稿，复制会拿到旧码）。

mod model;
mod sideboard;

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::time::Duration;

use hm_contract::deck_rules::{
    cap_for, draft_curve, draft_runes, is_legal_deck, standard_sets_stale_visible, AddVerdict,
    DraftCard, BUILDER_CLASSES,
};
use hm_contract::ipc::{
    DecodeDeckReply, EncodeDeckReply, HeroDbfReply, IpcResult, SearchCardsReply,
};
use js_sys::{Array, Function, Object, Promise, Reflect};
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use self::model::{
    default_hero, draft_row_text, gem_class, lang_key, parse_format, ring_dasharray, ring_full,
    BuilderMemory, EncodeRequest, Operation, Results,
};
use super::{attr_selector, curve_chart, icon, t_enum};
use crate::app::{use_app, AppCtx};
use crate::bridge;
use crate::feedback::{confirm, focus_key_of, focus_quietly, toast, ConfirmSpec, ToastKind};
use crate::i18n::{I18n, Tr};

/* ───────────────────────── 刷新信号与底账 ───────────────────────── */

/// 底账里会单独变化的几块（每块一个刷新信号，互不牵连）。
#[derive(Clone, Copy, Debug)]
enum Tick {
    /// 草稿：草稿行、计数 / 曲线、环
    Draft,
    /// `#builder-results`
    Results,
    /// `#builder-msg`
    Msg,
    /// `#builder-code`
    Code,
    /// 程序改了控件值（下拉 / 搜卡框 / 载入框）：职业方块、标准过期提示随之更新
    Form,
}

/// 挂载中的页面的刷新信号（全是 `Copy`，可以放进视图闭包）。
#[derive(Clone, Copy)]
struct Ticks {
    draft: RwSignal<u64>,
    results: RwSignal<u64>,
    msg: RwSignal<u64>,
    code: RwSignal<u64>,
    form: RwSignal<u64>,
}

impl Ticks {
    fn new() -> Self {
        Self {
            draft: RwSignal::new(0),
            results: RwSignal::new(0),
            msg: RwSignal::new(0),
            code: RwSignal::new(0),
            form: RwSignal::new(0),
        }
    }

    fn of(self, tick: Tick) -> RwSignal<u64> {
        match tick {
            Tick::Draft => self.draft,
            Tick::Results => self.results,
            Tick::Msg => self.msg,
            Tick::Code => self.code,
            Tick::Form => self.form,
        }
    }
}

/// 卡池首查的 IntersectionObserver（回调闭包与它同寿命，卸载时释放）。
struct PrimeObserver {
    epoch: u64,
    observer: JsValue,
    _callback: Closure<dyn FnMut(JsValue)>,
}

thread_local! {
    static MEMORY: RefCell<BuilderMemory> = RefCell::new(BuilderMemory::default());
    /// 当前挂载的那一份：(挂载代次, 刷新信号)
    static MOUNTED: Cell<Option<(u64, Ticks)>> = const { Cell::new(None) };
    static MOUNT_GEN: Cell<u64> = const { Cell::new(0) };
    /// 主窗上下文（根上建的，整个会话有效）：挂过一次就记下，供异步任务取词 / 读帧
    static PAGE_CTX: Cell<Option<AppCtx>> = const { Cell::new(None) };
    /// 搜卡框 200 ms 防抖
    static SEARCH_TIMER: RefCell<Option<crate::timers::Timer>> = const { RefCell::new(None) };
    static PRIME: RefCell<Option<PrimeObserver>> = const { RefCell::new(None) };
    /// 卡名整理序（IR2-A-12）：`Intl.Collator(['zh-Hans-CN','zh']).compare`，与 TS `CARD_NAME_COLLATOR`、
    /// 宿主 `hm_core::collate::compare_card_name` 同口径。只建一次（`compare` getter 返回已绑定的函数）
    static CARD_NAME_CMP: Function = js_sys::Intl::Collator::new(
        &Array::of2(&JsValue::from_str("zh-Hans-CN"), &JsValue::from_str("zh")),
        &Object::new(),
    )
    .compare();
}

fn with_mem<R>(f: impl FnOnce(&BuilderMemory) -> R) -> R {
    MEMORY.with_borrow(f)
}

fn with_mem_mut<R>(f: impl FnOnce(&mut BuilderMemory) -> R) -> R {
    MEMORY.with_borrow_mut(f)
}

/// 底账某几块变了：刷新挂载中页面的对应信号（页面不在时什么都不做，下次挂载直接读底账）。
/// 一律在 `with_mem_mut` 之外调，不在借用里碰信号。
fn bump(ticks: &[Tick]) {
    if let Some((_, mounted)) = MOUNTED.get() {
        for tick in ticks {
            mounted.of(*tick).update(|n| *n = n.wrapping_add(1));
        }
    }
}

/// 登记当前挂载的一份；卸载时只撤销自己这一代（新的一份可能已经挂上）。
fn mount(ticks: Ticks) -> u64 {
    let epoch = MOUNT_GEN.get().wrapping_add(1);
    MOUNT_GEN.set(epoch);
    MOUNTED.set(Some((epoch, ticks)));
    on_cleanup(move || {
        if MOUNTED.get().is_some_and(|(e, _)| e == epoch) {
            MOUNT_GEN.set(MOUNT_GEN.get().wrapping_add(1));
            with_mem_mut(BuilderMemory::begin_operation);
            MOUNTED.set(None);
        }
        disconnect_prime(Some(epoch));
    });
    epoch
}

/// 当前字典快照（异步任务里取词用；页面从没挂过时回显键名）。
fn i18n_now() -> I18n {
    PAGE_CTX.get().map(|ctx| ctx.tr.now()).unwrap_or_default()
}

/// 当前帧的「界面语言 | 卡库语言」。
fn current_lang_key() -> String {
    match PAGE_CTX.get() {
        Some(ctx) => ctx.state.with_untracked(|s| lang_key(s.as_deref())),
        None => lang_key(None),
    }
}

/// 职业下拉的初值只在第一次挂载时定（TS 启动时 `fillBuilderHeroSelect`，之后保留用户选择）。
fn ensure_hero(ctx: AppCtx) {
    if with_mem(|m| !m.hero.is_empty()) {
        return;
    }
    let my_class = ctx
        .state
        .with_untracked(|s| s.as_ref().and_then(|s| s.game.my_class.clone()));
    with_mem_mut(|m| m.hero = default_hero(my_class.as_deref()));
}

/// 卡名比较器（注入 `deck_rules::draft_from_decoded`）。
fn card_name_cmp(a: &str, b: &str) -> Ordering {
    CARD_NAME_CMP.with(|f| {
        f.call2(&JsValue::NULL, &JsValue::from_str(a), &JsValue::from_str(b))
            .ok()
            .and_then(|v| v.as_f64())
            .map_or(Ordering::Equal, |n| {
                n.partial_cmp(&0.0).unwrap_or(Ordering::Equal)
            })
    })
}

/* ───────────────────────── 搜索 ───────────────────────── */

/// TS `runBuilderSearch`：开跑即铺骨架、撤掉上一轮的搜索提示；回包按序号作废乱序旧响应。
async fn run_search() {
    let key = current_lang_key();
    let started = with_mem_mut(|m| m.begin_search(key));
    let op = with_mem(BuilderMemory::operation);
    bump(&[Tick::Results, Tick::Msg]);
    let Some((seq, query)) = started else {
        return;
    };
    let res: Result<SearchCardsReply, _> = bridge::call("search-cards", query.args())
        .await
        .and_then(|reply| bridge::decode_reply("search-cards", &reply));
    let reply = match res {
        Ok(reply) => Some(reply),
        Err(err) => {
            bridge::report_error("search-cards", &err);
            None
        }
    };
    let i18n = i18n_now();
    if with_mem_mut(|m| {
        let keep = (!m.is_current(op)).then(|| (m.msg.clone(), m.msg_from_search));
        let changed = m.finish_search(seq, reply, &i18n);
        if let Some((msg, from_search)) = keep {
            m.msg = msg;
            m.msg_from_search = from_search;
        }
        changed
    }) {
        bump(&[Tick::Results, Tick::Msg]);
    }
}

/// 搜卡框输入 200 ms 防抖（下拉 change 不走防抖）。
fn schedule_search() {
    SEARCH_TIMER.with_borrow_mut(|t| {
        if let Some(handle) = t.take() {
            handle.clear();
        }
    });
    let handle = crate::timers::timeout(
        || {
            SEARCH_TIMER.with_borrow_mut(|t| *t = None);
            spawn_local(run_search());
        },
        Duration::from_millis(200),
    );
    if let Ok(handle) = handle {
        SEARCH_TIMER.with_borrow_mut(|t| *t = Some(handle));
    }
}

/// 卡池首查（D2-21）：结果区第一次进入视口时按当前筛选查一次（组卡器在卡组库页下方，进页不白查）。
/// 没有 IntersectionObserver 的环境立即查。web-sys 没开这个特性，经 `js_sys::Reflect` 构造。
fn prime_search(epoch: u64, target: &JsValue) {
    if with_mem(|m| m.primed) {
        return;
    }
    let ctor = web_sys::window()
        .and_then(|w| Reflect::get(&w, &JsValue::from_str("IntersectionObserver")).ok())
        .and_then(|c| c.dyn_into::<Function>().ok());
    let Some(ctor) = ctor else {
        fire_prime();
        return;
    };
    let callback = Closure::<dyn FnMut(JsValue)>::new(move |entries: JsValue| {
        if !any_intersecting(&entries) {
            return;
        }
        // 回调里只断开观察、不释放闭包（正在执行的 Closure 不能 drop），释放留到卸载
        PRIME.with_borrow(|slot| {
            if let Some(prime) = slot {
                let _ = bridge::call_js_method(&prime.observer, "disconnect", &Array::new());
            }
        });
        fire_prime();
    });
    let args = Array::new();
    args.push(callback.as_ref());
    let Ok(observer) = Reflect::construct(&ctor, &args) else {
        fire_prime();
        return;
    };
    let targets = Array::new();
    targets.push(target);
    let _ = bridge::call_js_method(&observer, "observe", &targets);
    disconnect_prime(None);
    PRIME.with_borrow_mut(|slot| {
        *slot = Some(PrimeObserver {
            epoch,
            observer,
            _callback: callback,
        });
    });
}

/// 首查：标记已跑，结果区空着才真的查（TS `if (!results.childElementCount)`）。
fn fire_prime() {
    let run = with_mem_mut(|m| {
        m.primed = true;
        m.prime_needed()
    });
    if run {
        spawn_local(run_search());
    }
}

/// 观察回调的条目里有没有正在相交的。
fn any_intersecting(entries: &JsValue) -> bool {
    if !Array::is_array(entries) {
        return false;
    }
    let list: Array = entries.clone().unchecked_into();
    (0..list.length()).any(|i| {
        Reflect::get(&list.get(i), &JsValue::from_str("isIntersecting"))
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    })
}

/// 断开并释放首查观察器：`epoch` 给了就只释放那一代登记的。
fn disconnect_prime(epoch: Option<u64>) {
    let taken = PRIME.with_borrow_mut(|slot| {
        let mine = epoch.is_none_or(|e| slot.as_ref().is_some_and(|p| p.epoch == e));
        if mine {
            slot.take()
        } else {
            None
        }
    });
    if let Some(prime) = taken {
        let _ = bridge::call_js_method(&prime.observer, "disconnect", &Array::new());
    }
}

/* ───────────────────────── 载入卡组码 ───────────────────────── */

/// TS `loadBuilderCode`：解码与卡牌明细在宿主（`decode-deck`），卡库未就绪时按 dbfId 降级建行。
/// 职业变了搜索结果面也要跟着换：先等搜索跑完再写载入结果的提示（顺序反了会被搜索的「无结果」盖掉）。
async fn load_code() {
    let i18n = i18n_now();
    let op = with_mem_mut(BuilderMemory::begin_operation);
    let epoch = MOUNT_GEN.get();
    let source = current_lang_key();
    let Some(text) = with_mem_mut(|m| m.begin_load(&i18n)) else {
        bump(&[Tick::Msg]);
        return;
    };
    let res: Result<DecodeDeckReply, _> =
        bridge::call("decode-deck", serde_json::json!({"text": text}))
            .await
            .and_then(|reply| bridge::decode_reply("decode-deck", &reply));
    if !operation_current(op, epoch) {
        return;
    }
    let reply = match res {
        Ok(reply) => Some(reply),
        Err(err) => {
            bridge::report_error("decode-deck", &err);
            None
        }
    };
    let i18n = i18n_now();
    let Some(sideboards) =
        with_mem_mut(|m| m.complete_load(op, &text, reply, &i18n, card_name_cmp))
    else {
        bump(&[Tick::Msg]);
        return;
    };
    let loaded = with_mem(BuilderMemory::operation);
    with_mem_mut(|m| m.adopt_facts(source));
    bump(&[Tick::Draft, Tick::Code, Tick::Form]);
    run_search().await;
    if !operation_current(loaded, epoch) {
        return;
    }
    let i18n = i18n_now();
    with_mem_mut(|m| m.loaded_msg(sideboards, &i18n));
    bump(&[Tick::Msg]);
}

/* ───────────────────────── 编码 / 保存 / 复制 ───────────────────────── */

/// `hero-dbf-for-class`（TS `heroDbfForBuilder`）：拿到英雄 dbfId 就返回；拿不到时按错误码（`no-class` /
/// `cards-unavailable` / 其余一律 `hero-missing`）写 err 提示并返回 `None`。
async fn hero_dbf(klass: String) -> Result<i64, String> {
    let error = if klass.is_empty() {
        "no-class".to_owned()
    } else {
        let res: Result<HeroDbfReply, _> = bridge::call(
            "hero-dbf-for-class",
            serde_json::json!({"cardClass": klass}),
        )
        .await
        .and_then(|reply| bridge::decode_reply("hero-dbf-for-class", &reply));
        match res {
            Ok(reply) => match reply.dbf_id {
                Some(dbf) if reply.ok && dbf != 0 => return Ok(dbf),
                _ => reply.error.unwrap_or_else(|| "hero-missing".to_owned()),
            },
            Err(err) => {
                bridge::report_error("hero-dbf-for-class", &err);
                "hero-missing".to_owned()
            }
        }
    };
    Err(error)
}

fn operation_current(op: Operation, epoch: u64) -> bool {
    MOUNT_GEN.get() == epoch && with_mem(|m| m.is_current(op))
}

/// 已发出的桥请求可以完成，只有仍拥有草稿的操作可以继续编码或产生副作用。
async fn encode(
    mut request: Box<EncodeRequest>,
    epoch: u64,
) -> Option<(String, Box<EncodeRequest>)> {
    if request.payload.heroes.is_empty() {
        let hero = hero_dbf(request.hero.clone()).await;
        if !operation_current(request.operation, epoch) {
            return None;
        }
        match hero {
            Ok(hero) => request.payload.heroes = vec![hero],
            Err(error) => {
                with_mem_mut(|m| m.hero_failed(&error, &i18n_now()));
                bump(&[Tick::Msg]);
                return None;
            }
        }
    }
    if !operation_current(request.operation, epoch) {
        return None;
    }
    let res: Result<EncodeDeckReply, _> = bridge::call("encode-deck", request.payload.args())
        .await
        .and_then(|reply| bridge::decode_reply("encode-deck", &reply));
    if !operation_current(request.operation, epoch) {
        return None;
    }
    let code = match res {
        Ok(reply) if reply.ok => reply.code.filter(|c| !c.is_empty()),
        Ok(_) => None,
        Err(err) => {
            bridge::report_error("encode-deck", &err);
            None
        }
    };
    let i18n = i18n_now();
    match code {
        Some(code) => {
            with_mem_mut(|m| {
                m.encoded(
                    code.clone(),
                    m.draft_rev,
                    is_legal_deck(&request.problems),
                    &i18n,
                )
            });
            bump(&[Tick::Code, Tick::Msg]);
            Some((code, request))
        }
        None => {
            with_mem_mut(|m| m.encode_failed(&i18n));
            bump(&[Tick::Msg]);
            None
        }
    }
}

fn begin_encode() -> Option<Box<EncodeRequest>> {
    // 异步任务只搬运一个指针，整份快照不在多层 Future 的状态中重复展开。
    let request = with_mem_mut(|m| m.begin_encode(&i18n_now()).map(Box::new));
    bump(&[Tick::Msg]);
    request
}

async fn encode_only() {
    if let Some(request) = begin_encode() {
        encode(request, MOUNT_GEN.get()).await;
    }
}

async fn save() {
    let epoch = MOUNT_GEN.get();
    let Some(request) = begin_encode() else {
        return;
    };
    let Some((code, request)) = encode(request, epoch).await else {
        return;
    };
    if !operation_current(request.operation, epoch) {
        return;
    }
    // IPC 发出即为持久化提交边界；之后的编辑不能取消这份已捕获的卡组。
    let args = serde_json::json!({"payload": {
        "name": request.name, "code": code, "tags": [], "notes": "",
    }});
    let res: Result<IpcResult, _> = bridge::call("deck-lib-save", args)
        .await
        .and_then(|reply| bridge::decode_reply("deck-lib-save", &reply));
    let ok = match res {
        Ok(reply) => reply.ok,
        Err(err) => {
            bridge::report_error("deck-lib-save", &err);
            false
        }
    };
    if ok {
        crate::pages::decklib::request_reload();
    }
    if !operation_current(request.operation, epoch) {
        return;
    }
    let i18n = i18n_now();
    with_mem_mut(|m| m.saved(ok, &i18n));
    bump(&[Tick::Msg]);
    toast(
        if ok { ToastKind::Ok } else { ToastKind::Err },
        i18n.text(if ok {
            "toast.saved"
        } else {
            "builder.saveFail"
        }),
    );
}

async fn copy_code() {
    let epoch = MOUNT_GEN.get();
    let (op, cached) = with_mem_mut(|m| (m.begin_operation(), m.reusable_code()));
    let (op, code) = if let Some(code) = cached {
        (op, code)
    } else {
        let Some(request) = begin_encode() else {
            return;
        };
        let Some((code, request)) = encode(request, epoch).await else {
            return;
        };
        (request.operation, code)
    };
    if !operation_current(op, epoch) {
        return;
    }
    let ok = write_clipboard(&code).await;
    if !operation_current(op, epoch) {
        return;
    }
    let i18n = i18n_now();
    with_mem_mut(|m| m.copied(ok, &i18n));
    bump(&[Tick::Msg]);
    toast(
        if ok { ToastKind::Ok } else { ToastKind::Err },
        i18n.text(if ok {
            "toast.copied"
        } else {
            "settings.httpOverlay.copyFailed"
        }),
    );
}

/// `navigator.clipboard.writeText(text)`（web-sys 没开 Clipboard 特性，经 Reflect）；不可用或被拒为 `false`。
async fn write_clipboard(text: &str) -> bool {
    let clipboard = web_sys::window()
        .and_then(|w| Reflect::get(&w, &JsValue::from_str("navigator")).ok())
        .filter(JsValue::is_object)
        .and_then(|n| Reflect::get(&n, &JsValue::from_str("clipboard")).ok())
        .filter(JsValue::is_object);
    let Some(clipboard) = clipboard else {
        return false;
    };
    let args = Array::new();
    args.push(&JsValue::from_str(text));
    let promise = bridge::call_js_method(&clipboard, "writeText", &args)
        .ok()
        .and_then(|p| p.dyn_into::<Promise>().ok());
    match promise {
        Some(promise) => bridge::promise_future(&promise).await.is_ok(),
        None => false,
    }
}

/* ───────────────────────── 草稿行 / 结果行的交互 ───────────────────────── */

/// 点搜索结果行：加一张（规则在 `deck_rules::add_one`）；加上时该行 120 ms accent 闪一下（§5.4）。
fn pick_card(tr: Tr, card: &DraftCard, ev: &web_sys::MouseEvent) {
    if let Some(owner) = with_mem(|m| m.editing_sideboard) {
        sideboard::pick(owner, card.clone());
        return;
    }
    let i18n = tr.now();
    let verdict = with_mem_mut(|m| m.add_card(card, &i18n));
    if verdict == AddVerdict::Ok {
        bump(&[Tick::Draft, Tick::Code, Tick::Msg]);
        flash_row(ev);
    } else {
        bump(&[Tick::Msg]);
    }
}

/// `.just-added` 闪一下（动画时长由 `--hm-motion-fast` 决定）。委托事件没有可靠的 `currentTarget`，
/// 从 `target` 往上找行。
fn flash_row(ev: &web_sys::MouseEvent) {
    let row = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .and_then(|el| el.closest(".card-row").ok().flatten());
    let Some(row) = row else {
        return;
    };
    let classes = row.class_list();
    let _ = classes.remove_1("just-added");
    // 读一次布局强制回流：连点同一行时动画能重放
    let _ = row.get_bounding_client_rect();
    let _ = classes.add_1("just-added");
    set_timeout(
        move || {
            let _ = row.class_list().remove_1("just-added");
        },
        Duration::from_millis(120),
    );
}

/// 草稿行「−」：整表重建后焦点留在同一张牌的「−」上；那张减没了落到剩下的第一行，全空了落到搜卡框（D1-07）。
fn remove_card(dbf_id: i64) {
    let focus = capture_list_focus();
    let owner = with_mem(|m| {
        let copies: i64 = m
            .draft
            .iter()
            .filter(|c| c.dbf_id == dbf_id)
            .map(|c| c.count)
            .sum();
        (copies == 1 && m.sideboards.iter().any(|s| s.owner == dbf_id)).then(|| {
            m.draft
                .iter()
                .find(|c| c.dbf_id == dbf_id)
                .map_or_else(|| format!("#{dbf_id}"), |c| c.name.clone())
        })
    });
    if let Some(name) = owner {
        let op = with_mem(BuilderMemory::operation);
        let epoch = MOUNT_GEN.get();
        spawn_local(async move {
            let i18n = i18n_now();
            if confirm(ConfirmSpec {
                title: i18n.text("builder.sideboardRemoveOwnerTitle"),
                body: i18n.format("builder.sideboardRemoveOwnerBody", &[("owner", &name)]),
                confirm_label: i18n.text("builder.sideboardRemoveOwner"),
                danger: true,
            })
            .await
                && operation_current(op, epoch)
            {
                with_mem_mut(|m| m.remove_sideboard(dbf_id, None));
                finish_remove_card(dbf_id, focus);
            }
        });
        return;
    }
    finish_remove_card(dbf_id, focus);
}

fn finish_remove_card(dbf_id: i64, focus: Option<Option<String>>) {
    if with_mem_mut(|m| m.remove_card(dbf_id)) {
        with_mem_mut(|m| m.apply_status(&i18n_now()));
        bump(&[
            Tick::Draft,
            Tick::Code,
            Tick::Msg,
            Tick::Form,
            Tick::Results,
        ]);
    }
    if let Some(key) = focus {
        restore_list_focus_later(key);
    }
}

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

/// 焦点在 `#builder-list` 里（不含容器本身）时返回它的焦点身份（TS `preserveFocus` + `focusKeyOf`）；不在为 `None`。
fn capture_list_focus() -> Option<Option<String>> {
    let doc = document()?;
    let list = doc.get_element_by_id("builder-list")?;
    let active = doc.active_element()?;
    let active_node: &web_sys::Node = active.as_ref();
    if list.is_same_node(Some(active_node)) || !list.contains(Some(active_node)) {
        return None;
    }
    Some(focus_key_of(&active))
}

/// 重建落到 DOM 之后（下一帧）找回焦点：同键 → 剩下的第一个「−」→ 搜卡框 → 容器本身（不掉回 `<body>`）。
fn restore_list_focus_later(key: Option<String>) {
    request_animation_frame(move || {
        let Some(doc) = document() else {
            return;
        };
        let Some(list) = doc.get_element_by_id("builder-list") else {
            return;
        };
        if let Some(key) = key.as_deref() {
            let same = list
                .query_selector(&attr_selector("data-focus-key", key))
                .ok()
                .flatten();
            if same.is_some_and(|el| focus_quietly(&el)) {
                return;
            }
        }
        let fallback = list
            .query_selector("[data-focus-key^=\"builder:minus:\"]")
            .ok()
            .flatten()
            .or_else(|| doc.get_element_by_id("builder-search"));
        if fallback.is_some_and(|el| focus_quietly(&el)) {
            return;
        }
        if !list.has_attribute("tabindex") {
            let _ = list.set_attribute("tabindex", "-1");
        }
        focus_quietly(&list);
    });
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 哪一个下拉（change 处理与选中判定共用）。
#[derive(Clone, Copy, Debug)]
enum Field {
    Hero,
    Format,
    Type,
    Rarity,
    Cost,
}

/// 选项是否选中（`prop:selected`：选项先于挂进 `<select>` 建好，`prop:value` 在 `<select>` 上来不及生效；
/// 改 `selected` 属性比改特性可靠——用户动过下拉后特性不再决定选中项）。
fn selected(ticks: Ticks, field: Field, value: &str) -> bool {
    ticks.form.track();
    with_mem(|m| match field {
        Field::Hero => m.hero == value,
        Field::Format => m.format.to_string() == value,
        Field::Type => m.card_type == value,
        Field::Rarity => m.rarity == value,
        Field::Cost => m.cost == value,
    })
}

/// 下拉 change（TS `bindBuilderEvents` 的五个 change）：职业 / 格式变了作废卡组码；都查一次职业冲突并重搜。
fn on_select(tr: Tr, ev: &web_sys::Event, field: Field) {
    let value = event_target::<web_sys::HtmlSelectElement>(ev).value();
    let i18n = tr.now();
    with_mem_mut(|m| {
        if m.read_only && matches!(field, Field::Hero | Field::Format) {
            return;
        }
        match field {
            Field::Hero => {
                m.hero = value;
                m.invalidate_code();
            }
            Field::Format => {
                m.format = parse_format(&value);
                m.invalidate_code();
            }
            Field::Type => m.card_type = value,
            Field::Rarity => m.rarity = value,
            Field::Cost => m.cost = value,
        }
        m.apply_status(&i18n);
    });
    bump(&[Tick::Form, Tick::Code, Tick::Msg]);
    spawn_local(run_search());
}

/// 文案走 `data-i18n` 的选项（`index.html` 里的静态选项）。
fn i18n_option(
    tr: Tr,
    ticks: Ticks,
    field: Field,
    value: &'static str,
    key: &'static str,
) -> impl IntoView {
    view! {
        <option value=value data-i18n=key prop:selected=move || selected(ticks, field, value)>
            {tr.t(key)}
        </option>
    }
}

/// 文案就是值的选项（费用 0–6）。
fn plain_option(ticks: Ticks, field: Field, value: &'static str) -> impl IntoView {
    view! { <option value=value prop:selected=move || selected(ticks, field, value)>{value}</option> }
}

/// 职业方块的 `data-klass`（TS `(sel.value || 'NEUTRAL').toUpperCase()`）。
fn hero_tile_klass(hero: &str) -> String {
    if hero.is_empty() {
        "NEUTRAL".to_owned()
    } else {
        hero.to_uppercase()
    }
}

/// 职业下拉：方块与下拉包进同一个行内容器 `.builder-hero-pick`（D2-21：方块直接插在 select 前会自占一行）。
fn hero_filter(tr: Tr, ticks: Ticks) -> impl IntoView {
    let options = BUILDER_CLASSES
        .iter()
        .map(|&klass| {
            view! {
                <option value=klass prop:selected=move || selected(ticks, Field::Hero, klass)>
                    {move || t_enum(tr, "class", Some(klass))}
                </option>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    let tile = move || {
        ticks.form.track();
        with_mem(|m| hero_tile_klass(&m.hero))
    };
    view! {
        <label>
            <span data-i18n="builder.hero">{tr.t("builder.hero")}</span>
            <span class="builder-hero-pick">
                <span class="klass-tile sm" data-klass=tile></span>
                <select
                    id="builder-hero"
                    disabled=move || { ticks.form.track(); with_mem(|m| m.read_only) }
                    on:change=move |ev: web_sys::Event| on_select(tr, &ev, Field::Hero)
                >
                    {options}
                </select>
            </span>
        </label>
    }
}

/// `.toolbar`：五个筛选下拉 + 搜卡框。
fn toolbar(tr: Tr, ticks: Ticks) -> impl IntoView {
    let query = move || {
        ticks.form.track();
        with_mem(|m| m.query.clone())
    };
    let on_input = move |ev: web_sys::Event| {
        let text = event_target_value(&ev);
        with_mem_mut(|m| m.query = text);
        schedule_search();
    };
    view! {
        <div class="toolbar">
            <div class="matches-filters">
                {hero_filter(tr, ticks)}
                <label>
                    <span data-i18n="builder.format">{tr.t("builder.format")}</span>
                    <select
                        id="builder-format"
                        disabled=move || { ticks.form.track(); with_mem(|m| m.read_only) }
                        on:change=move |ev: web_sys::Event| on_select(tr, &ev, Field::Format)
                    >
                        {i18n_option(tr, ticks, Field::Format, "2", "ft.FT_STANDARD")}
                        {i18n_option(tr, ticks, Field::Format, "1", "ft.FT_WILD")}
                        {move || { ticks.form.track(); with_mem(|m| {
                            (![1, 2].contains(&m.format)).then(|| view! {
                                <option value=m.format.to_string() selected=true>{m.format.to_string()}</option>
                            })
                        }) }}
                    </select>
                </label>
                <label>
                    <span data-i18n="builder.type">{tr.t("builder.type")}</span>
                    <select
                        id="builder-type"
                        on:change=move |ev: web_sys::Event| on_select(tr, &ev, Field::Type)
                    >
                        {i18n_option(tr, ticks, Field::Type, "", "matches.filter.all")}
                        {i18n_option(tr, ticks, Field::Type, "MINION", "analysis.minion")}
                        {i18n_option(tr, ticks, Field::Type, "SPELL", "analysis.spell")}
                        {i18n_option(tr, ticks, Field::Type, "WEAPON", "analysis.weapon")}
                        {i18n_option(tr, ticks, Field::Type, "LOCATION", "analysis.location")}
                        {i18n_option(tr, ticks, Field::Type, "HERO", "analysis.hero")}
                    </select>
                </label>
                <label>
                    <span data-i18n="builder.rarity">{tr.t("builder.rarity")}</span>
                    <select
                        id="builder-rarity"
                        on:change=move |ev: web_sys::Event| on_select(tr, &ev, Field::Rarity)
                    >
                        {i18n_option(tr, ticks, Field::Rarity, "", "matches.filter.all")}
                        {i18n_option(tr, ticks, Field::Rarity, "COMMON", "analysis.rarity.common")}
                        {i18n_option(tr, ticks, Field::Rarity, "RARE", "analysis.rarity.rare")}
                        {i18n_option(tr, ticks, Field::Rarity, "EPIC", "analysis.rarity.epic")}
                        {i18n_option(
                            tr,
                            ticks,
                            Field::Rarity,
                            "LEGENDARY",
                            "analysis.rarity.legendary",
                        )}
                    </select>
                </label>
                <label>
                    <span data-i18n="builder.cost">{tr.t("builder.cost")}</span>
                    <select
                        id="builder-cost"
                        on:change=move |ev: web_sys::Event| on_select(tr, &ev, Field::Cost)
                    >
                        {i18n_option(tr, ticks, Field::Cost, "", "matches.filter.all")}
                        {plain_option(ticks, Field::Cost, "0")}
                        {plain_option(ticks, Field::Cost, "1")}
                        {plain_option(ticks, Field::Cost, "2")}
                        {plain_option(ticks, Field::Cost, "3")}
                        {plain_option(ticks, Field::Cost, "4")}
                        {plain_option(ticks, Field::Cost, "5")}
                        {plain_option(ticks, Field::Cost, "6")}
                        {i18n_option(tr, ticks, Field::Cost, "7+", "builder.cost7")}
                    </select>
                </label>
            </div>
            <label class="builder-search-label">
                <span data-i18n="builder.search">{tr.t("builder.search")}</span>
                <span class="input-wrap">
                    {icon("i-search", "ic prefix")}
                    <input
                        type="search"
                        id="builder-search"
                        data-i18n-placeholder="builder.searchPlaceholder"
                        placeholder=tr.t("builder.searchPlaceholder")
                        prop:value=query
                        on:input=on_input
                    />
                </span>
            </label>
        </div>
    }
}

/// 有值才写的悬停说明（TS `setTip(el, '')` 会移除属性）。
fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

/// 搜索结果行（TS `builderRowBody(row, cost, name, klass, true, rarity)`）：职业后缀拆成独立的 `.t-3` 小字
/// 并加分隔（IR-H2-01）；宝石按稀有度上色（IR2-E-19）。
fn result_row(tr: Tr, card: DraftCard) -> impl IntoView {
    let suffix = card
        .card_class
        .as_deref()
        .filter(|k| !k.is_empty())
        .map(|k| t_enum(tr, "class", Some(k)));
    let name_body = match suffix {
        Some(suffix) => {
            let name = card.name.clone();
            view! {
                {name}
                " · "
                <span class="t-3">{suffix}</span>
            }
            .into_any()
        }
        None => card.name.clone().into_any(),
    };
    let tip = non_empty(&card.name);
    let tip_title = tip.clone();
    let gem = gem_class(card.rarity.as_deref());
    let cost = card.cost.to_string();
    let data_cost = cost.clone();
    let data_id = card.card_id.clone();
    let data_name = card.name.clone();
    view! {
        // `card-row` 必须保留（CSS 字面声明被 renderShellFixes.test 锁住）；`.hm-cardrow` 是 34px 规范类
        <button
            type="button"
            class="card-row hm-cardrow"
            data-card-id=data_id
            data-card-name=data_name
            data-card-cost=data_cost
            on:click=move |ev: web_sys::MouseEvent| pick_card(tr, &card, &ev)
        >
            <span class=gem>{cost}</span>
            <span class="name" data-tip=tip title=tip_title>
                {name_body}
            </span>
        </button>
    }
}

/// `#builder-results`：在途 3 条骨架行 + `aria-busy`（别让旧结果冒充新查询的结果）。
fn results_area(tr: Tr, ticks: Ticks, node: NodeRef<leptos::html::Div>) -> impl IntoView {
    let busy = move || {
        ticks.results.track();
        with_mem(|m| matches!(m.results, Results::Loading)).then_some("true")
    };
    let body = move || {
        ticks.results.track();
        match with_mem(|m| m.results.clone()) {
            Results::Idle => ().into_any(),
            Results::Loading => view! {
                <div class="skel-row" aria-hidden="true"></div>
                <div class="skel-row" aria-hidden="true"></div>
                <div class="skel-row" aria-hidden="true"></div>
            }
            .into_any(),
            Results::Rows(rows) => rows
                .iter()
                .cloned()
                .map(|card| result_row(tr, card))
                .map(IntoAny::into_any)
                .collect_view()
                .into_any(),
        }
    };
    view! {
        // 首查已登记（TS `results.dataset.primed = '1'`，进页即写）
        <div id="builder-results" class="deck-list" data-primed="1" aria-busy=busy node_ref=node>
            {body}
        </div>
    }
}

/// 草稿栏：32px 环形进度（§5.4，`stroke-dasharray` 按 n / cap；齐了 `.is-full`）+ `#builder-meta` 计数与曲线。
/// 分母按主牌中的雷纳索尔确定为 30 或 40 张（`deck_rules::cap_for`）。
fn draft_area(tr: Tr, ticks: Ticks) -> impl IntoView {
    let counts = Memo::new(move |_| {
        ticks.draft.track();
        with_mem(|m| (m.total(), cap_for(&m.draft)))
    });
    let count_text = move || {
        let (n, cap) = counts.get();
        let (n, cap) = (n.to_string(), cap.to_string());
        tr.fmt("builder.count", &[("n", n.as_str()), ("cap", cap.as_str())])
    };
    let full = move || {
        let (n, cap) = counts.get();
        ring_full(n, cap) && with_mem(|m| is_legal_deck(&m.problems()))
    };
    let dash = move || {
        let (n, cap) = counts.get();
        ring_dasharray(n, cap)
    };
    let meta = move || {
        ticks.draft.track();
        ticks.form.track();
        let dict = tr.tracked();
        let (n, curve, runes, reason) = with_mem(|m| {
            (
                m.total(),
                draft_curve(&m.draft),
                (m.hero == "DEATHKNIGHT").then(|| draft_runes(&m.draft)),
                m.validation_hint(&dict),
            )
        });
        let count = count_text();
        let chart = (n > 0).then(|| curve_chart(tr.get("analysis.curve"), &curve, ""));
        let rune_text = runes.map(|runes| {
            dict.format(
                "builder.runes",
                &[
                    ("blood", &runes.blood.to_string()),
                    ("frost", &runes.frost.to_string()),
                    ("unholy", &runes.unholy.to_string()),
                ],
            )
        });
        view! {
            <div class="hint">{count}</div>
            {chart}
            {rune_text.map(|text| view! { <div class="hint">{text}</div> })}
            {(n > 0).then(|| view! { <div class="hint" role="status">{reason}</div> })}
        }
    };
    view! {
        <div class="builder-draft" class:is-full=full>
            <svg
                class="builder-ring"
                viewBox="0 0 32 32"
                width="32"
                height="32"
                aria-hidden="true"
                data-tip=count_text
                title=count_text
            >
                <circle
                    cx="16"
                    cy="16"
                    r="14"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="3"
                    opacity="0.18"
                ></circle>
                <circle
                    class="fg"
                    cx="16"
                    cy="16"
                    r="14"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="3"
                    stroke-linecap="round"
                    stroke-dasharray=dash
                    transform="rotate(-90 16 16)"
                ></circle>
            </svg>
            <div id="builder-meta">{meta}</div>
        </div>
    }
}

/// 草稿行（TS `fillBuilderList`）：`.gem` 费用 + `.name`「卡名 ×N」+ 图标按钮「−」（不用「−」字符当图标，§2.4）。
fn draft_row(card: DraftCard, remove: &str) -> impl IntoView {
    let dbf = card.dbf_id;
    let focus_key = format!("builder:minus:{dbf}");
    let text = draft_row_text(&card.name, card.count);
    let tip = non_empty(&card.name);
    let tip_title = tip.clone();
    let gem = gem_class(card.rarity.as_deref());
    let cost = card.cost.to_string();
    let data_cost = cost.clone();
    let aria = remove.to_owned();
    let btn_tip = remove.to_owned();
    let btn_title = remove.to_owned();
    view! {
        <div
            class="card-row"
            data-card-id=card.card_id
            data-card-name=card.name
            data-card-cost=data_cost
        >
            <span class=gem>{cost}</span>
            <span class="name" data-tip=tip title=tip_title>
                {text}
            </span>
            <button
                type="button"
                class="btn ghost icon sm"
                data-focus-key=focus_key
                disabled=with_mem(|m| m.read_only)
                aria-label=aria
                data-tip=btn_tip
                title=btn_title
                on:click=move |_: web_sys::MouseEvent| remove_card(dbf)
            >
                {icon("i-minus", "ic")}
            </button>
        </div>
    }
}

/// `#builder-list`：整表随草稿重建（切语言也重建：卡名 / 「移除一张」可访问名跟着换，IR-E-11）。
fn draft_list(tr: Tr, ticks: Ticks) -> impl IntoView {
    let rows = move || {
        ticks.draft.track();
        let remove = tr.get("builder.removeOne");
        with_mem(|m| m.draft.clone())
            .into_iter()
            .map(|card| draft_row(card, &remove))
            .map(IntoAny::into_any)
            .collect_view()
    };
    view! { <div id="builder-list" class="deck-list">{rows}</div> }
}

/// 编码 / 存入卡组库 / 复制 / 清空 + `#builder-msg`。
fn actions(tr: Tr, ticks: Ticks) -> impl IntoView {
    let msg_class = move || {
        ticks.msg.track();
        with_mem(|m| m.msg.tone.class())
    };
    let msg_body = move || {
        ticks.msg.track();
        let msg = with_mem(|m| m.msg.clone());
        (!msg.text.is_empty()).then(|| {
            let mark = msg.tone.icon().map(|name| icon(name, "ic"));
            let text = msg.text;
            view! {
                {mark}
                <span>{text}</span>
            }
        })
    };
    let clear = move |_: web_sys::MouseEvent| {
        let i18n = tr.now();
        with_mem_mut(|m| m.clear_draft(&i18n));
        bump(&[Tick::Draft, Tick::Code, Tick::Msg, Tick::Form]);
    };
    view! {
        <div class="btn-row">
            <button
                type="button"
                id="btn-builder-encode"
                disabled=move || { ticks.draft.track(); ticks.form.track(); with_mem(|m| m.editing_problem().is_some()) }
                class="btn primary"
                on:click=move |_: web_sys::MouseEvent| spawn_local(encode_only())
            >
                {icon("i-copy", "ic")}
                <span data-i18n="builder.encode">{tr.t("builder.encode")}</span>
            </button>
            <button
                type="button"
                id="btn-builder-save"
                disabled=move || { ticks.draft.track(); ticks.form.track(); with_mem(|m| m.editing_problem().is_some()) }
                class="btn"
                on:click=move |_: web_sys::MouseEvent| spawn_local(save())
            >
                {icon("i-download", "ic")}
                <span data-i18n="builder.saveLib">{tr.t("builder.saveLib")}</span>
            </button>
            <button
                type="button"
                id="btn-builder-copy"
                class="btn"
                on:click=move |_: web_sys::MouseEvent| spawn_local(copy_code())
            >
                {icon("i-copy", "ic")}
                <span data-i18n="builder.copy">{tr.t("builder.copy")}</span>
            </button>
            <button type="button" id="btn-builder-clear" class="btn ghost" on:click=clear>
                {icon("i-trash", "ic")}
                <span data-i18n="builder.clear">{tr.t("builder.clear")}</span>
            </button>
            <span id="builder-msg" class=msg_class>
                {msg_body}
            </span>
        </div>
    }
}

/// 载入卡组码：回车即载入（这个输入框不在 `<form>` 里，不会有默认提交）。
fn load_row(tr: Tr, ticks: Ticks) -> impl IntoView {
    let value = move || {
        ticks.form.track();
        with_mem(|m| m.load_code.clone())
    };
    let on_input = move |ev: web_sys::Event| {
        let text = event_target_value(&ev);
        with_mem_mut(|m| m.load_code = text);
    };
    let on_keydown = move |ev: web_sys::KeyboardEvent| {
        if ev.key() == "Enter" {
            spawn_local(load_code());
        }
    };
    view! {
        <div class="builder-load-row">
            <label class="builder-load-label">
                <span data-i18n="builder.loadCode">{tr.t("builder.loadCode")}</span>
                <span class="input-wrap">
                    <input
                        type="text"
                        id="builder-load-code"
                        spellcheck="false"
                        autocomplete="off"
                        data-i18n-placeholder="builder.loadCodePlaceholder"
                        placeholder=tr.t("builder.loadCodePlaceholder")
                        prop:value=value
                        on:input=on_input
                        on:keydown=on_keydown
                    />
                </span>
            </label>
            <button
                type="button"
                id="btn-builder-load"
                class="btn secondary"
                on:click=move |_: web_sys::MouseEvent| spawn_local(load_code())
            >
                {icon("i-download", "ic")}
                <span data-i18n="builder.load">{tr.t("builder.load")}</span>
            </button>
        </div>
    }
}

/// `#builder-code` + 右侧图标复制按钮（与「复制」按钮同一条路径，§5.4）。
fn code_row(tr: Tr, ticks: Ticks) -> impl IntoView {
    let code = move || {
        ticks.code.track();
        with_mem(|m| m.code.clone())
    };
    view! {
        <div class="input-wrap builder-code-wrap">
            <textarea id="builder-code" rows="2" readonly=true prop:value=code></textarea>
            <button
                type="button"
                id="btn-builder-code-copy"
                class="btn icon sm suffix"
                data-i18n-aria="a11y.copyDeckCode"
                aria-label=tr.t("a11y.copyDeckCode")
                on:click=move |_: web_sys::MouseEvent| spawn_local(copy_code())
            >
                {icon("i-copy", "ic")}
            </button>
        </div>
    }
}

/// M-05 组卡器区块（`#builder-section`，卡组库页里原位放置）。
#[component]
pub(crate) fn BuilderSection() -> impl IntoView {
    let ctx = use_app();
    let tr = ctx.tr;
    PAGE_CTX.set(Some(ctx));
    let ticks = Ticks::new();
    let epoch = mount(ticks);
    ensure_hero(ctx);
    sideboard::watch(ctx, ticks);

    // 「标准过滤表可能已过期」（X-07）：标准格式 + 卡牌库哨兵 degraded 才显示，随帧与格式切换更新
    let degraded = Memo::new(move |_| {
        ctx.state
            .with(|s| s.as_ref().and_then(|s| s.hs.card_sets_degraded))
    });
    let stale_hidden = move || {
        ticks.form.track();
        let format = with_mem(|m| m.format);
        !standard_sets_stale_visible(format, degraded.get())
    };

    // 切语言后重画搜索结果（IR-E-11）：卡库按新语言重载完（cardsDb.locale 变了）要再查一次卡名才换过来，
    // 所以按「界面语言 | 卡库语言」判；没有结果行时什么都不做。进页时也判一次（切走期间换了语言）
    let lang = Memo::new(move |_| ctx.state.with(|s| lang_key(s.as_deref())));
    Effect::new(move |_| {
        let key = lang.get();
        if with_mem(|m| m.refresh_needed(&key)) {
            spawn_local(run_search());
        }
    });

    let results_ref = NodeRef::<leptos::html::Div>::new();
    results_ref.on_load(move |el| prime_search(epoch, &JsValue::from(el)));

    view! {
        <section id="builder-section" class="col-12">
            <div class="card">
                <h2 data-i18n="builder.title">{tr.t("builder.title")}</h2>
                <p class="hint" data-i18n="builder.hint">
                    {tr.t("builder.hint")}
                </p>
                <div class="decklib-form">
                    {toolbar(tr, ticks)}
                    {sideboard::search_target(tr, ticks)}
                    <p
                        id="builder-standard-stale"
                        class="hint"
                        class:hidden=stale_hidden
                        data-i18n="builder.standardSetsStale"
                    >
                        {tr.t("builder.standardSetsStale")}
                    </p>
                    {results_area(tr, ticks, results_ref)}
                    {draft_area(tr, ticks)}
                    {draft_list(tr, ticks)}
                    {sideboard::section(tr, ctx, ticks)}
                    {actions(tr, ticks)}
                    {load_row(tr, ticks)}
                    {code_row(tr, ticks)}
                </div>
            </div>
        </section>
    }
}
