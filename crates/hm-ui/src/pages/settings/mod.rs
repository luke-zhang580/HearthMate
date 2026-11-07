//! M-08 设置页（WASM 批 3，w3-ui-settings-core；台账 `ir2/raw/C.md` §1.1 M-08）：`#tab-settings` 整页骨架。
//!
//! 对照 TS：`src/renderer/index.html` 的 `#tab-settings`（3355 起）、`appSettings.ts`（页头 / 导航 / 折叠组 / 普通模式平铺 /
//! 搜索过滤 / 「本版本新增」/ 依赖灰显 / 写回事务 / 动作行）、`settingsRows.ts`（行生成器）、`shared/settingsMeta.ts`。
//!
//! - **行全部由宿主元数据驱动**：打开设置页时取一次 `get-settings-ui-schema`（`hm_contract::settings_ui::SettingsUiSchema`，
//!   整窗口缓存），76 行由一个通用行组件 [`rows::row_view`] 按 `SettingControl.kind` 渲染（体积规约 W-1）；依赖灰显调
//!   `hm_contract::settings_ui::deps_on`，档位 / 专家设置偏离调同模块的纯函数，前端不复刻规则。
//! - **普通 / 专家两种形态**（TS `applyUiModeLayout`）：专家模式 7 个折叠组 + 左侧导航；普通模式导航与折叠组整体退场
//!   （`hidden` + `.hidden`），`mode != expertOnly` 的行按 `normalOrder` 平铺进 `#settings-normal`（`normalWhen` 条件行、
//!   `normalLabelKey` 换标签）。TS 是把行节点搬来搬去；这里按「行在哪」重建，行前后夹带的小标题 / 说明留在折叠组里
//!   （与 TS 搬行只搬 `.setting-row` 同口径）。
//! - **写回**统一走 `set-setting`（语言走 `set-lang`、模式开关走 `set-ui-mode`），每键独立序号与保存点（TS
//!   `shared/settingWrite.ts`），回包 `skinIssues` 记进 [`SettingsCtx::skin_issues`]、该键按失败记账（r10-accept-fix4）。
//! - 搜索过滤、导航高亮、深链露出是对 DOM 的命令式小段（[`dom`]，与 TS 同算法）：过滤单元里有计数器 / 皮肤两包渲染的节点，
//!   只能按选择器扫。
//!
//! 包间接口（IMPL-BRIEF-r12 §3）：计数器组放 [`counters::CountersSection`]，热键行（`kind == hotkey`）的控件位放
//! [`hotkey::HotkeyRow`]，外观组放 [`skin::SkinEditor`]（外观组的通用行作为 children 交给它，DOM 顺序见 [`fold_body`]）；
//! 三个组件由各自的包提供，数据经 [`use_settings`]（= `expect_context::<SettingsCtx>()`）取。

mod actions;
mod counters;
mod dom;
mod hotkey;
mod restore;
mod rows;
mod skin;
mod twitch;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use hm_contract::ipc::IpcReply;
use hm_contract::settings_ui::{
    deps_on, expert_active_anchors, SettingControl, SettingExpertActiveEntry, SettingGroup,
    SettingGroupSchema, SettingNormalWhen, SettingRowMode, SettingRowSchema, SettingsUiSchema,
};
use hm_contract::skin::SkinIssueVM;
use hm_contract::types::{HttpOverlayErrorKind, HttpOverlayErrorVM};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{Map, Value};

use crate::app::{use_app, AppCtx, Tab};
use crate::bridge;
use crate::feedback::{self, ToastKind};
use crate::i18n::Tr;
use crate::pages::status_page::{http_overlay_url, masked_http_overlay_url, report_refused};
use crate::pages::{icon, note, NoteTone};

// 深链露出（壳在 `highlight_anchor` 之前调，TS `revealSettingAnchor`）与收回（壳的切页入口调，TS `clearRevealedSettingFolds`）
pub(crate) use dom::{clear_revealed, reveal_anchor};

/// 一份设置的 JSON 映射（`AppSettings` 的线上形状，camelCase 键）：依赖规则 / 档位等纯函数按键名取值。
pub(crate) type SettingsMap = Arc<Map<String, Value>>;

/// 设置页从 `hs` 读的几位（一个 Memo 挡住每帧的无关变化）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct HsBits {
    /// 本构建配置了更新源（`set-updates` 的可用态与普通模式条件行）
    pub(crate) update_src: bool,
    /// 设置里的安装目录没被采用的原因码（F2-05）
    pub(crate) rejected: Option<String>,
    /// 应用版本的 `major.minor.patch`（「本版本新增」，IR2-G-16）
    pub(crate) version: String,
    /// HTTP 浏览器源已在监听
    pub(crate) http_ready: bool,
    /// HTTP 浏览器源启动失败的原因（开关开着、没在监听时才有）
    pub(crate) http_error: Option<HttpOverlayErrorVM>,
}

/// 设置页上下文（IMPL-BRIEF-r12 §3：`provide_context(SettingsCtx { schema, … })`，计数器 / 皮肤两包以
/// `expect_context::<SettingsCtx>()` 读）。全是 `Copy` 句柄。
#[derive(Clone, Copy)]
pub(crate) struct SettingsCtx {
    pub(crate) app: AppCtx,
    /// 宿主元数据（`get-settings-ui-schema`；首次打开设置页回包前为 `None`）
    pub(crate) schema: RwSignal<Option<Arc<SettingsUiSchema>>>,
    /// 元数据拉取失败（自动重试一次后仍失败）：卡片里挂 `.note.err` +「重试」，见 [`load_schema`]
    schema_failed: RwSignal<bool>,
    /// 生效中的设置：帧里的落盘值 ⊕ 本页待确认写入（乱序回包不盖新值，TS `settingWrites.pending`；写成后等帧追平才撤，
    /// 见 [`actions::Book`]）
    pub(crate) settings: Memo<SettingsMap>,
    /// 普通模式形态（`uiMode != expert`；首帧前按专家形态，同 TS 首帧前的静态 HTML）
    pub(crate) normal: Memo<bool>,
    /// 搜索词（已去首尾空白、转小写；TS `filterQuery`）——行标签 / 说明里的命中词高亮按它画
    pub(crate) query: RwSignal<String>,
    /// 行 id → 行内错误（TS `setRowError`：安装目录「浏览…」被拒、热键冲突 / 注册失败等）
    pub(crate) row_errors: RwSignal<HashMap<String, String>>,
    /// 宿主皮肤闸摘掉 `skinAdvancedJson` 时回包带的原因（`set-setting` / `restore-prev-settings` 的 `skinIssues`）：
    /// 皮肤编辑器据此在 `#skin-msg` 与原因行里列出（TS `noteSkinIssues`）
    pub(crate) skin_issues: RwSignal<Option<Vec<SkinIssueVM>>>,
    /// 帧里的落盘设置（不含待确认层）
    frame: Memo<SettingsMap>,
    hs: Memo<HsBits>,
    update_src: Memo<bool>,
    /// 普通模式下有专家设置偏离出厂值（`set-expert-active` 条件行）
    expert_active: Memo<bool>,
    book: RwSignal<actions::Book>,
    /// 「本版本新增」过滤开着（TS `filterNewOnly`）
    new_only: RwSignal<bool>,
    /// 过滤脚注：(在过滤, 露出的单元数, 专家模式里另有的命中数)
    note: RwSignal<(bool, usize, usize)>,
    /// 左侧导航当前高亮的组（点击 / IntersectionObserver 观察带 / 滚到底写，值没变不通知，见 [`dom::track_nav`]）
    nav: RwSignal<String>,
    /// HTTP 浏览器源地址（带 token，不进帧；拉取式）
    http_url: RwSignal<Option<String>>,
    /// 「清除全部战绩」旁的行内结果（只放失败原因，IR2-E-41）
    clear_msg: RwSignal<String>,
    /// 主播组「连接 Twitch」的流程快照（外部审阅 U6，见 [`twitch`]）
    twitch: twitch::TwitchUi,
    /// 「备份包含回放片段」复选框（审阅 A03 跟进；页外底账 [`BACKUP_REPLAYS`]，不进设置存储）
    pub(crate) backup_replays: RwSignal<bool>,
    /// 回放片段目录体积（元数据的现场字段 `replaysBytes`，进页刷新，见 [`refresh_replays_bytes`]）；拿到前为 `None`
    pub(crate) replays_bytes: RwSignal<Option<u64>>,
}

/// 取设置页上下文（须在 [`SettingsPage`] 之下调用；皮肤 / 计数器两包的组件同样可用）。
pub(crate) fn use_settings() -> SettingsCtx {
    expect_context::<SettingsCtx>()
}

impl SettingsCtx {
    fn new(app: AppCtx) -> Self {
        // 帧里 `settings` 的线上形状由交付时留下（`MainState::settings_json`，不再每帧整份序列化一遍）
        let frame = Memo::new(move |_| {
            app.state
                .with(|s| s.as_deref().map(|s| Arc::clone(&s.settings_json)))
                .unwrap_or_default()
        });
        let book = RwSignal::new(actions::Book::default());
        // r13 ①「帧追平才撤」：写成后等帧的键，帧里的值一离开写成那一刻的值（追上写入值 / 被宿主规整 / 别处改写）就撤
        Effect::new(move |_| {
            let now = frame.get();
            book.maybe_update(|b| b.reconcile(&now));
        });
        let settings = Memo::new(move |_| {
            let base = frame.get();
            book.with(|b| {
                if b.pending.is_empty() {
                    return base;
                }
                let mut merged = (*base).clone();
                merged.extend(b.pending.iter().map(|(k, v)| (k.clone(), v.clone())));
                Arc::new(merged)
            })
        });
        let hs = Memo::new(move |_| {
            app.state.with(|s| {
                s.as_deref()
                    .map(|s| HsBits {
                        update_src: s.hs.update_source_configured,
                        rejected: s.hs.hs_path_rejected.clone(),
                        version: rows::version_core(s.hs.app_version.as_deref().unwrap_or("")),
                        http_ready: s.hs.http_overlay_ready == Some(true),
                        http_error: s.hs.http_overlay_error.clone(),
                    })
                    .unwrap_or_default()
            })
        });
        let schema = RwSignal::new(SCHEMA.with_borrow(Clone::clone));
        let expert_active = Memo::new(move |_| {
            schema.with(|s| {
                s.as_deref().is_some_and(|s| {
                    settings.with(|m| !expert_active_anchors(expert_entries(s), m).is_empty())
                })
            })
        });
        Self {
            app,
            schema,
            schema_failed: RwSignal::new(false),
            settings,
            normal: Memo::new(move |_| {
                settings.with(|m| {
                    m.get("uiMode")
                        .and_then(Value::as_str)
                        .is_some_and(|mode| mode != "expert")
                })
            }),
            query: RwSignal::new(initial_query()),
            row_errors: RwSignal::new(HashMap::new()),
            skin_issues: RwSignal::new(None),
            frame,
            hs,
            update_src: Memo::new(move |_| hs.with(|h| h.update_src)),
            expert_active,
            book,
            new_only: new_only_signal(),
            note: RwSignal::new((false, 0, 0)),
            nav: RwSignal::new(String::new()),
            http_url: http_overlay_url(app),
            clear_msg: RwSignal::new(String::new()),
            twitch: twitch::TwitchUi::new(),
            backup_replays: RwSignal::from(BACKUP_REPLAYS.with(Clone::clone)),
            replays_bytes: RwSignal::from(REPLAYS_BYTES.with(Clone::clone)),
        }
    }

    /// 一组依赖规则此刻是否全部成立（订阅元数据与生效设置；行外挂依赖类的块用，如浏览器源两块的 `dep-http`）。
    pub(crate) fn deps_on(self, deps: &[String]) -> bool {
        self.schema.with(|s| {
            s.as_deref()
                .is_none_or(|s| self.settings.with(|m| deps_on(deps, &s.dep_rules, m)))
        })
    }

    /// 写一组设置（`set-setting`，含保存点 / 待确认层 / `skinIssues` 记账 / 失败 toast；TS `writeSettings`）。返回是否全部写成。
    pub(crate) async fn write(self, patch: Map<String, Value>) -> bool {
        actions::write(self, patch, false).await
    }

    /// 行 id → (元数据, 行下标)。
    fn row_of(self, id: &str) -> Option<(Arc<SettingsUiSchema>, usize)> {
        if id.is_empty() {
            return None;
        }
        let schema = self.schema.try_get_untracked().flatten()?;
        let idx = schema.rows.iter().position(|r| r.id == id)?;
        Some((schema, idx))
    }
}

/// 「正在生效的专家设置」那一行的表项（TS `EXPERT_ACTIVE`）；元数据里没有这一行时为空。
fn expert_entries(schema: &SettingsUiSchema) -> &[SettingExpertActiveEntry] {
    schema
        .rows
        .iter()
        .find_map(|r| match &r.control {
            SettingControl::ExpertActive { entries, .. } => Some(entries.as_slice()),
            _ => None,
        })
        .unwrap_or_default()
}

/// 折叠组的 `data-group` 值（= `SettingGroup` 的线上字面量）。
fn group_key(group: SettingGroup) -> &'static str {
    match group {
        SettingGroup::Appearance => "appearance",
        SettingGroup::Overlay => "overlay",
        SettingGroup::Modules => "modules",
        SettingGroup::Counters => "counters",
        SettingGroup::System => "system",
        SettingGroup::Streamer => "streamer",
        SettingGroup::Data => "data",
    }
}

/* ───────────────────────── 宿主元数据 ───────────────────────── */

const SCHEMA_CMD: &str = "get-settings-ui-schema";
/// 「数据与备份」行「备份」之后的「管理备份…」（用户 10-11 裁定；宿主表里没有这颗，hm-ui 手写，见 `rows::control_view`
/// 的动作行分支；点击走 `actions::click_button`）
const MANAGE_BACKUPS_BTN: &str = "btn-settings-manage-backups";

thread_local! {
    /// 整窗口一份（元数据只随构建变）：再次打开设置页不再拉取
    static SCHEMA: RefCell<Option<Arc<SettingsUiSchema>>> = const { RefCell::new(None) };
    /// 页外底账（r13 §6.2 用户裁定：TS 隐藏页签保留 DOM，搜索框原文、「只看新增」、手动收起的折叠组切页回来原样在；
    /// hm-ui 切页整页重挂），进页时恢复。深链临时露出（`data-hm-revealed`，R12-X3）是另一回事、不进这里，照旧随切页收回。
    static SEARCH_RAW: RefCell<String> = const { RefCell::new(String::new()) };
    static NEW_ONLY: ArcRwSignal<bool> = ArcRwSignal::new(false);
    /// 收起着的折叠组（`data-group`）；不在表里的组展开（出厂默认展开）
    static CLOSED_FOLDS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    /// 「备份包含回放片段」（审阅 A03 跟进）：出厂勾选；只在本次运行内记住，不写设置
    static BACKUP_REPLAYS: ArcRwSignal<bool> = ArcRwSignal::new(true);
    /// 回放片段目录体积（`SettingsUiSchema::replays_bytes`）：元数据缓存着时它仍随进页刷新
    static REPLAYS_BYTES: ArcRwSignal<Option<u64>> = ArcRwSignal::new(None);
}

/// 搜索框原文（进页时回填输入框）。
fn search_raw() -> String {
    SEARCH_RAW.with_borrow(Clone::clone)
}

fn remember_search(raw: &str) {
    SEARCH_RAW.with_borrow_mut(|slot| raw.clone_into(slot));
}

/// 搜索词的过滤口径（TS `filterSettings`：去首尾空白、转小写）。
fn normalize_query(raw: &str) -> String {
    raw.trim().to_lowercase()
}

/// 进页时的搜索词：按底账里的原文回填后的过滤口径（[`SettingsCtx::new`]）。
fn initial_query() -> String {
    normalize_query(&search_raw())
}

/// 进页时「只看新增」的句柄：与页外底账是同一个信号，页面销毁后值还在（[`SettingsCtx::new`]）。
fn new_only_signal() -> RwSignal<bool> {
    RwSignal::from(NEW_ONLY.with(Clone::clone))
}

/// 折叠组进页时展开与否（用户收起过的保持收起）。
fn fold_open(key: &str) -> bool {
    CLOSED_FOLDS.with_borrow(|closed| !closed.contains(&key))
}

/// 记下折叠组的开合（`toggle`）：用户点 summary 之外，导航点击 / 深链 / 搜索命中展开也会到这里——与 TS 常驻 DOM 里
/// `details.open` 的去留一致。
fn remember_fold(key: &'static str, open: bool) {
    CLOSED_FOLDS.with_borrow_mut(|closed| {
        closed.retain(|k| *k != key);
        if !open {
            closed.push(key);
        }
    });
}

/// 元数据已到（深链在行还没铺出来时要不要延后，见 [`dom::reveal_anchor`]）。
fn schema_cached() -> bool {
    SCHEMA.with_borrow(Option::is_some)
}

/// 拉宿主元数据。失败（拒绝 / 失败信封 / 解码失败）照旧落日志；`auto_retry` 时先静默等 1 s 再拉一次，仍失败才在卡片里挂
/// `.note.err` +「重试」并 err toast 一次（r13 w3-parity-fix P2-3：此前只落日志，76 行通用行全不出、页面无提示，
/// 只能切走再切回）。「重试」按钮调本函数（不再自动重试）。回包 / 定时器到点时页面可能已卸载：一律 `try_*`。
fn load_schema(env: SettingsCtx, auto_retry: bool) {
    if env.schema.try_with_untracked(Option::is_some) != Some(false) {
        return;
    }
    spawn_local(async move {
        match bridge::cmd_reply_with(SCHEMA_CMD, &Value::Null, crate::tree_de::settings_schema)
            .await
        {
            Ok(IpcReply::Data(schema)) => {
                if schema.replays_bytes.is_some() {
                    env.replays_bytes.try_set(schema.replays_bytes);
                }
                let schema = Arc::new(schema);
                SCHEMA.with_borrow_mut(|slot| *slot = Some(schema.clone()));
                env.schema.try_set(Some(schema));
                return;
            }
            Ok(IpcReply::Failed(refused)) => report_refused(SCHEMA_CMD, refused.error.as_deref()),
            Err(err) => bridge::report_error(SCHEMA_CMD, &err),
        }
        if let Some((delay, again)) = schema_retry(auto_retry) {
            set_timeout(move || load_schema(env, again), delay);
        } else if env.schema_failed.try_set(true).is_none() {
            feedback::toast(ToastKind::Err, env.app.tr.get("settings.schemaFailed"));
        }
    });
}

/// 回放片段目录体积（`replaysBytes`，审阅 A03 跟进）是元数据里唯一的现场值：元数据已缓存时（再次进设置页）仍向宿主
/// 再取一次回包，只读这一个字段——不整份解码、不替换缓存的元数据（行表不重铺）；元数据还没到时由 [`load_schema`] 一并带回。
/// 拿不到（越权 / 桥失败 / 宿主没给）保留上次的值。回包到时页面可能已卸载：`try_set`。
fn refresh_replays_bytes(env: SettingsCtx) {
    if !schema_cached() {
        return;
    }
    spawn_local(async move {
        match bridge::call(SCHEMA_CMD, Value::Null).await {
            Ok(reply) => {
                if let Some(bytes) = reply.get("replaysBytes").and_then(Value::as_u64) {
                    env.replays_bytes.try_set(Some(bytes));
                }
            }
            Err(err) => bridge::report_error(SCHEMA_CMD, &err),
        }
    });
}

/// 元数据拉取失败后的下一步（[`load_schema`]）：进页那一拉（`auto_retry`）静默等 1 s 再拉一次、那一次不再自动重试，
/// 回 `Some((等待, 下一拉的 auto_retry))`；否则 `None`——置 `schema_failed` 挂页内提示并 err toast。
fn schema_retry(auto_retry: bool) -> Option<(Duration, bool)> {
    auto_retry.then_some((Duration::from_secs(1), false))
}

/* ───────────────────────── 页面 ───────────────────────── */

/// 设置页（`Tab::Settings`）。
#[component]
pub fn SettingsPage() -> impl IntoView {
    let app = use_app();
    let env = SettingsCtx::new(app);
    provide_context(env);
    load_schema(env, true);
    refresh_replays_bytes(env);
    dom::track_nav(env.nav);

    // 「本版本新增」：有没有一行标了当前版本（一行都没有时 chip 整个藏起来并退出「只看新增」，TS `syncNewInUi`）
    let any_new = Memo::new(move |_| {
        let version = env.hs.with(|h| h.version.clone());
        env.schema.with(|s| {
            s.as_deref().is_some_and(|s| {
                s.rows
                    .iter()
                    .any(|r| rows::is_new(r.new_in.as_deref(), &version))
            })
        })
    });
    Effect::new(move |_| {
        if !any_new.get() && env.new_only.get_untracked() {
            env.new_only.set(false);
        }
    });

    // 过滤面变了（搜索词 / 只看新增 / 形态 / 行集合 / 语言）：等这一轮 DOM 落定再按选择器扫一遍（TS `applySettingsFilter`）
    Effect::new(move |_| {
        env.query.track();
        env.new_only.track();
        env.normal.track();
        env.schema.track();
        env.update_src.track();
        env.expert_active.track();
        env.hs.track();
        let _dict = app.tr.tracked();
        request_animation_frame(move || dom::apply_filter(env));
    });

    // 元数据到了（折叠组铺出来）的 DOM 落定帧：装导航高亮的观察器；深链在元数据回包前到达（行还没铺出来）的话重发一次，
    // 壳照常展开 / 滚动 / 高亮
    Effect::new(move |_| {
        if env.schema.with(Option::is_none) {
            return;
        }
        request_animation_frame(move || {
            dom::observe_folds();
            if let Some(anchor) = dom::take_deferred() {
                crate::app::deep_link(app, Tab::Settings, Some(anchor));
            }
        });
    });

    view! {
        <section
            id="tab-settings"
            class="tab"
            class:active=move || app.tab.with(|t| *t == Tab::Settings)
        >
            {page_head(env, any_new)}
            {nav_view(env)}
            {card_view(env)}
        </section>
    }
    .into_any()
}

/// 页头：标题、搜索框（Esc 清空）、「本版本新增」chip（TS `bindSettingsHeader`）。
fn page_head(env: SettingsCtx, any_new: Memo<bool>) -> impl IntoView {
    let tr = env.app.tr;
    // 原文进页外底账（切页回来回填输入框，r13 §6.2）
    let on_input = move |ev: web_sys::Event| {
        let raw = event_target::<web_sys::HtmlInputElement>(&ev).value();
        remember_search(&raw);
        env.query.set(normalize_query(&raw));
    };
    let on_key = move |ev: web_sys::KeyboardEvent| {
        if ev.key() != "Escape" {
            return;
        }
        event_target::<web_sys::HtmlInputElement>(&ev).set_value("");
        remember_search("");
        env.query.set(String::new());
    };
    let hidden = move || !any_new.get();
    let pressed = move || env.new_only.get();
    view! {
        <div class="page-head">
            <h1 data-i18n="settings.title">{tr.t("settings.title")}</h1>
            <div class="page-tools">
                <span class="input-wrap">
                    {icon("i-search", "ic prefix")}
                    <input
                        type="search"
                        id="settings-search"
                        data-i18n-aria="a11y.settingsSearch"
                        data-i18n-placeholder="settings.searchPh"
                        aria-label=tr.t("a11y.settingsSearch")
                        placeholder=tr.t("settings.searchPh")
                        prop:value=search_raw()
                        on:input=on_input
                        on:keydown=on_key
                    />
                </span>
                <button
                    type="button"
                    id="btn-settings-new"
                    class="chip"
                    class:active=pressed
                    class:hidden=hidden
                    hidden=hidden
                    aria-pressed=move || if pressed() { "true" } else { "false" }
                    on:click=move |_| env.new_only.update(|on| *on = !*on)
                >
                    {icon("i-sparkle", "ic")}
                    <span data-i18n="settings.newInVersion">{tr.t("settings.newInVersion")}</span>
                </button>
            </div>
        </div>
    }
}

/// 左侧分组导航（普通模式整体退场）。点击：展开该组、平滑滚过去、锁住观察回调 900 ms（IR2-E-14）。
fn nav_view(env: SettingsCtx) -> impl IntoView {
    let hidden = move || env.normal.get();
    let buttons = move || {
        env.schema.get().map(|s| {
            s.groups
                .iter()
                .map(|g| nav_button(env, g))
                .map(IntoAny::into_any)
                .collect_view()
        })
    };
    view! {
        <nav
            class="settings-nav col-4 is-sticky"
            class:hidden=hidden
            hidden=hidden
            on:click=move |ev: web_sys::MouseEvent| dom::nav_click(env, &ev)
        >
            {buttons}
        </nav>
    }
}

fn nav_button(env: SettingsCtx, g: &SettingGroupSchema) -> impl IntoView {
    let tr = env.app.tr;
    let key = group_key(g.group);
    let group = g.group;
    let label = g.label_key.clone();
    let text_key = label.clone();
    let active = move || env.nav.with(|n| n == key);
    let changed = Memo::new(move |_| {
        env.schema.with(|s| {
            s.as_ref().map_or(0, |s| {
                env.settings.with(|cur| changed_count(&s.rows, group, cur))
            })
        })
    });
    // 「已改 n」：本组没有偏离出厂值的行时不出
    let changed_view = move || {
        let n = changed.get();
        (n > 0).then(|| {
            let tip = tr.fmt_plural("settings.navChangedTip", i64::try_from(n).unwrap_or(0), &[]);
            let n = n.to_string();
            view! {
                <span class="nav-changed" data-tip=tip.clone() title=tip.clone() aria-label=tip>
                    {tr.fmt("settings.navChanged", &[("n", n.as_str())])}
                </span>
            }
        })
    };
    view! {
        <button
            type="button"
            class="nav-btn"
            data-group=key
            class:active=active
            aria-current=move || active().then_some("page")
        >
            {icon(&g.icon, "ic")}
            <span data-i18n=label>{rows::tr_key(tr, text_key)}</span>
            {changed_view}
        </button>
    }
}

/// 一组里当前值偏离出厂值的行数：只数宿主给了出厂值、帧里也有当前值的行；普通模式专属行在专家导航里看不到，不数。
fn changed_count(
    rows: &[SettingRowSchema],
    group: SettingGroup,
    cur: &Map<String, Value>,
) -> usize {
    rows.iter()
        .filter(|r| r.group == group && r.mode != SettingRowMode::NormalOnly)
        .filter_map(|r| Some((cur.get(r.key.as_deref()?)?, r.factory.as_ref()?)))
        .filter(|(now, factory)| now != factory)
        .count()
}

/// `.card.settings`：普通模式平铺容器 + 7 个折叠组 + 过滤脚注；行内控件的 click / change / input / keydown / focusout 都委托在
/// 这里（W-2）。
fn card_view(env: SettingsCtx) -> impl IntoView {
    let normal = env.normal;
    let body = move || {
        env.schema.get().map(|schema| {
            let folds = schema
                .groups
                .iter()
                .map(|g| fold_view(env, &schema, g))
                .collect_view();
            view! {
                {folds}
                {normal_host(env, schema.clone())}
            }
        })
    };
    view! {
        <div
            class="card settings"
            class:col-8=move || !normal.get()
            class:col-12=move || normal.get()
            on:click=move |ev: web_sys::MouseEvent| actions::on_click(env, &ev)
            on:change=move |ev: web_sys::Event| actions::on_change(env, &ev)
            on:input=move |ev: web_sys::Event| actions::on_input(env, &ev)
            on:keydown=move |ev: web_sys::KeyboardEvent| actions::on_keydown(env, &ev)
            on:focusout=move |ev: web_sys::FocusEvent| actions::on_focusout(env, &ev)
        >
            {schema_note(env)}
            {body}
            {filter_note()}
        </div>
    }
}

/// 卡片顶上那行元数据提示挂哪一档：失败优先（`.note.err` +「重试」）；没失败、元数据还没到时挂中性的「正在加载设置…」
/// （外部审阅 UI8：此前首拉回包前、以及首轮失败后静默等 1 s 重拉那段，卡片是空的、没有任何提示）；到了就不挂。
fn schema_note_tone(failed: bool, loaded: bool) -> Option<NoteTone> {
    if failed {
        Some(NoteTone::Err)
    } else if loaded {
        None
    } else {
        Some(NoteTone::Info)
    }
}

/// 每档元数据提示取哪个词条：失败「加载设置失败」（另带「重试」），其余「正在加载设置…」。
fn schema_note_key(tone: NoteTone) -> &'static str {
    match tone {
        NoteTone::Err => "settings.schemaFailed",
        NoteTone::Info | NoteTone::Unknown => "settings.schemaLoading",
    }
}

/// 元数据的页内提示（[`load_schema`]，档位见 [`schema_note_tone`]）：拉取失败挂 `.note.err` +「重试」，点了先收起再重拉
/// （重拉期间回到「正在加载设置…」）；元数据未到挂 `.note.info`；成功后不再出现。
fn schema_note(env: SettingsCtx) -> impl IntoView {
    let tr = env.app.tr;
    move || {
        let loaded = env.schema.with(Option::is_some);
        schema_note_tone(env.schema_failed.get(), loaded).map(|tone| match tone {
            NoteTone::Err => {
                let retry = move || {
                    env.schema_failed.set(false);
                    load_schema(env, false);
                };
                note(
                    NoteTone::Err,
                    tr.get(schema_note_key(NoteTone::Err)),
                    Some((tr.get("act.retry"), Box::new(retry) as Box<dyn Fn()>)),
                )
            }
            tone => note(tone, tr.get(schema_note_key(tone)), None),
        })
    }
}

/// 普通模式平铺（TS `enterNormalLayout`：`#settings-normal` 是卡片第一个子节点，行按 `normalOrder`）。
///
/// 「正在生效的专家设置」那一行（`normalWhen: expertActive`）单独跟着 `expert_active` 增删：切到普通模式时宿主补丁把专家
/// 设置复位、`expert_active` 随帧翻转，若整块平铺跟着重建，模式开关会被二次重建、焦点掉到 body（r13 ①）。
fn normal_host(env: SettingsCtx, schema: Arc<SettingsUiSchema>) -> impl IntoView {
    move || {
        env.normal.get().then(|| {
            let update_src = env.update_src.get();
            let flat = schema
                .normal_order
                .iter()
                .filter_map(|id| schema.rows.iter().position(|r| &r.id == id))
                .filter_map(|idx| {
                    let row = schema.rows.get(idx)?;
                    if row.group == SettingGroup::Appearance {
                        return None;
                    }
                    if row.normal_when != Some(SettingNormalWhen::ExpertActive) {
                        return (rows::place(row, true, update_src, false) == rows::Place::Normal)
                            .then(|| rows::row_view(env, &schema, idx, true));
                    }
                    let schema = schema.clone();
                    let gated = move || {
                        let active = env.expert_active.get();
                        schema
                            .rows
                            .get(idx)
                            .is_some_and(|r| {
                                rows::place(r, true, update_src, active) == rows::Place::Normal
                            })
                            .then(|| rows::row_view(env, &schema, idx, true))
                    };
                    Some(gated.into_any())
                })
                .collect_view();
            view! { <div id="settings-normal">{flat}</div> }
        })
    }
}

/// 一个折叠组（`details.settings-fold[data-group]`，默认展开；普通模式整组 `hidden` + `.hidden`，深链临时露出的除外）。
/// 开合进页外底账（r13 §6.2）：进页按底账恢复，`toggle` 记下。
fn fold_view(env: SettingsCtx, schema: &Arc<SettingsUiSchema>, g: &SettingGroupSchema) -> AnyView {
    let tr = env.app.tr;
    let key = group_key(g.group);
    let label = g.label_key.clone();
    let text_key = label.clone();
    let hidden = move || env.normal.get() && key != "appearance";
    let body = fold_body(env, schema, g.group, key);
    let on_toggle = move |ev: web_sys::Event| {
        remember_fold(key, event_target::<web_sys::HtmlDetailsElement>(&ev).open());
    };
    view! {
        <details
            class="settings-fold"
            data-group=key
            open=fold_open(key)
            class:hidden=hidden
            hidden=hidden
            on:toggle=on_toggle
        >
            <summary>
                <h2 data-i18n=label>{rows::tr_key(tr, text_key)}</h2>
            </summary>
            {body}
        </details>
    }
    .into_any()
}

/// 各组的内容（index.html 顺序）：通用行宿主 `[data-setting-rows]` 在前，手写行（模式开关 / 数据与备份）与手写块在后。
///
/// 外观组：预览 / 预设画廊 / 通用行 / 高级 JSON / 「恢复全部」的顺序由皮肤包的 `SkinEditor` 排——通用行宿主作为它的
/// children（`<aside#skin-preview>` `<div#skin-presets>` {children} `<details#skin-advanced-fold>` `.btn-row`）。
fn fold_body(
    env: SettingsCtx,
    schema: &Arc<SettingsUiSchema>,
    group: SettingGroup,
    key: &'static str,
) -> AnyView {
    match group {
        SettingGroup::Appearance => {
            let schema = schema.clone();
            view! { <skin::SkinEditor>{rows_host(env, &schema, group, key)}</skin::SkinEditor> }
                .into_any()
        }
        SettingGroup::Counters => view! { <counters::CountersSection/> }.into_any(),
        SettingGroup::Modules => rows_host(env, schema, group, key),
        SettingGroup::Overlay => view! {
            {rows_host(env, schema, group, key)}
            <div class="btn-row">
                {plain_button(env, "btn-reset-overlay", "i-reset", "btn.resetOverlay", "btn secondary")}
            </div>
        }
        .into_any(),
        SettingGroup::System => view! {
            {rows_host(env, schema, group, key)}
            {rows::group_rows(env, schema, group, true)}
            {system_tail(env)}
        }
        .into_any(),
        SettingGroup::Streamer => view! {
            {rows_host(env, schema, group, key)}
            {streamer_tail(env)}
        }
        .into_any(),
        SettingGroup::Data => view! {
            {rows_host(env, schema, group, key)}
            {rows::group_rows(env, schema, group, true)}
            {data_tail(env)}
        }
        .into_any(),
    }
}

/// 通用行宿主（TS `[data-setting-rows="<组>"]`：`settingsRows.fillSettingRows` 的落点）。
fn rows_host(
    env: SettingsCtx,
    schema: &Arc<SettingsUiSchema>,
    group: SettingGroup,
    key: &'static str,
) -> AnyView {
    view! { <div data-setting-rows=key>{rows::group_rows(env, schema, group, false)}</div> }
        .into_any()
}

/// 常驻可点的手写按钮。
fn plain_button(
    env: SettingsCtx,
    id: &'static str,
    icon_name: &'static str,
    label_key: &'static str,
    class: &'static str,
) -> impl IntoView {
    rows::button_view(
        env.app.tr,
        id.to_owned(),
        Some(icon_name.to_owned()),
        label_key.to_owned(),
        class,
        Signal::stored(false),
    )
}

/// 系统组末尾：重看引导 / 恢复上次设置（`mode` 快照，没有可恢复的键时禁用）+ `settings.hint1`。
fn system_tail(env: SettingsCtx) -> impl IntoView {
    let tr = env.app.tr;
    let no_snapshot = Signal::derive(move || env.settings.with(|m| !actions::has_mode_snapshot(m)));
    view! {
        <div class="btn-row">
            {plain_button(env, "btn-onboard-reshow", "i-play", "onboard.reshow", "btn secondary")}
            {rows::button_view(
                tr,
                "btn-restore-prev".to_owned(),
                Some("i-undo".to_owned()),
                "onboard.restorePrev".to_owned(),
                "btn ghost",
                no_snapshot,
            )}
        </div>
        <p class="hnt hint" data-i18n="settings.hint1">{tr.t("settings.hint1")}</p>
    }
}

/// 主播组末尾：浏览器源地址（脱敏显示）+ 复制 / 换新地址（两块挂 `dep-http`，TS `renderSettings` 尾段）。
fn streamer_tail(env: SettingsCtx) -> impl IntoView {
    let tr = env.app.tr;
    let off = Memo::new(move |_| !env.deps_on(&["dep-http".to_owned()]));
    let enabled = move || {
        env.settings
            .with(|m| m.get("httpOverlayEnabled") == Some(&Value::Bool(true)))
    };
    let url_view = move || {
        let url = env.http_url.get();
        env.hs
            .with(|h| http_overlay_cell(tr, enabled(), h, url.as_deref()))
    };
    let no_url =
        Signal::derive(move || off.get() || !enabled() || env.http_url.with(Option::is_none));
    view! {
        <div class="kv dep dep-http" class:off=move || off.get()>
            <span class="k" data-i18n="settings.streamer.httpOverlayUrl">
                {tr.t("settings.streamer.httpOverlayUrl")}
            </span>
            <span class=move || url_view().0 id="set-http-overlay-url">{move || url_view().1}</span>
        </div>
        <div class="row actions btn-row dep dep-http" class:off=move || off.get()>
            {rows::button_view(
                tr,
                "btn-http-overlay-copy".to_owned(),
                Some("i-copy".to_owned()),
                "settings.httpOverlay.copy".to_owned(),
                "btn secondary",
                no_url,
            )}
            {rows::button_view(
                tr,
                "btn-http-overlay-rotate".to_owned(),
                Some("i-refresh".to_owned()),
                "settings.httpOverlay.rotate".to_owned(),
                "btn danger",
                no_url,
            )}
        </div>
    }
}

/// 主播组浏览器源地址一格的（类名, 文案）：开着且没在监听时，宿主给了失败原因是那句原因（错误样式，
/// [`http_overlay_reason`]），没给是「启动中」（普通样式）；在监听且拉到地址显示脱敏地址，其余「—」。
fn http_overlay_cell(
    tr: Tr,
    enabled: bool,
    hs: &HsBits,
    url: Option<&str>,
) -> (&'static str, String) {
    if enabled && !hs.http_ready {
        return match &hs.http_error {
            Some(err) => ("v err", http_overlay_reason(tr, err)),
            None => ("v", tr.get("status.httpOverlay.starting")),
        };
    }
    match url.filter(|_| enabled) {
        Some(url) => ("v ok", masked_http_overlay_url(url)),
        None => ("v", String::new()),
    }
}

/// 浏览器源启动失败的那句原因（与状态页同两条键）：端口被占说出端口，其余复述系统原文。
fn http_overlay_reason(tr: Tr, err: &HttpOverlayErrorVM) -> String {
    match (err.kind, err.port) {
        (HttpOverlayErrorKind::PortInUse, Some(port)) => tr.fmt(
            "status.httpOverlay.reason.portInUse",
            &[("port", port.to_string().as_str())],
        ),
        _ => tr.fmt(
            "status.httpOverlay.reason.other",
            &[("detail", err.detail.as_str())],
        ),
    }
}

/// 数据组末尾：清除全部战绩（行内只放失败原因）+ 备份说明折叠（「查看恢复说明」）。
fn data_tail(env: SettingsCtx) -> impl IntoView {
    let tr = env.app.tr;
    view! {
        <div class="btn-row clear-matches-row">
            {plain_button(env, "btn-clear-matches", "i-trash", "btn.clearMatches", "btn danger")}
            <span id="clear-matches-msg" class="hint">{move || env.clear_msg.get()}</span>
        </div>
        // 三段说明在 `.fold` 单元里，是 TS `highlightUnit` 会画的 `.hnt` 槽（LOG-r12 §6.2 ④）
        <details class="fold" id="backup-restore-fold">
            <summary data-i18n="settings.backupRestore">{tr.t("settings.backupRestore")}</summary>
            <p class="hnt hint" data-i18n="settings.clearMatchesHint1">
                {dom::hl_slot(env.query, tr.t("settings.clearMatchesHint1"))}
            </p>
            <p class="hnt hint" data-i18n="settings.clearMatchesHint2">
                {dom::hl_slot(env.query, tr.t("settings.clearMatchesHint2"))}
            </p>
            <p class="hnt hint" data-i18n="settings.clearMatchesHint3">
                {dom::hl_slot(env.query, tr.t("settings.clearMatchesHint3"))}
            </p>
            <div class="btn-row">
                {plain_button(env, "btn-restore-doc", "i-note", "settings.restoreHint", "btn ghost")}
            </div>
        </details>
    }
}

/// 过滤脚注（TS `syncFilterNote`）：空态，或普通模式下「另有 N 项在专家模式下 · 切换」。挂在卡片末尾、不在任何过滤宿主里。
fn filter_note() -> impl IntoView {
    let env = use_settings();
    let tr = env.app.tr;
    let shown = move || {
        env.note
            .with(|&(filtering, shown, hidden)| filtering && (shown == 0 || hidden > 0))
    };
    let body = move || {
        let (_, _, hidden) = env.note.get();
        shown().then(|| {
            let text = if hidden > 0 {
                tr.fmt_plural("settings.filterMoreInExpert", hidden as i64, &[])
            } else {
                tr.get("settings.filterEmpty")
            };
            // 切过去后当前查询原样保留（用户刚打的几个字不该被模式切换吃掉）
            let switch = (hidden > 0).then(|| {
                view! {
                    <button
                        type="button"
                        class="btn ghost"
                        on:click=move |_| actions::switch_mode(env, true)
                    >
                        <span>{tr.get("settings.filterSwitchExpert")}</span>
                    </button>
                }
            });
            view! {
                <span class="hnt hint">{text}</span>
                {switch}
            }
        })
    };
    view! {
        <div id="settings-filter-note" class="settings-filter-note" class:hidden=move || !shown()>
            {body}
        </div>
    }
}

#[cfg(test)]
mod port_tests;

#[cfg(test)]
mod http_overlay_cell_tests {
    use super::{http_overlay_cell, HsBits};
    use crate::test_support::tr_with;
    use hm_contract::types::{HttpOverlayErrorKind, HttpOverlayErrorVM};

    /// 浏览器源地址一格与状态页同一套三态：开着且没在监听时，宿主没给失败原因是「启动中」（普通样式），给了是
    /// 那句原因（错误样式：端口被占说出端口，其余复述系统原文）；在监听且拉到地址显示脱敏地址；地址还没拉到或
    /// 开关关着写「—」。
    #[test]
    fn starting_failed_and_running() {
        let tr = tr_with(&[
            ("status.httpOverlay.starting", "启动中"),
            (
                "status.httpOverlay.reason.portInUse",
                "端口 {port} 已被占用",
            ),
            ("status.httpOverlay.reason.other", "无法启动：{detail}"),
        ]);
        let url = Some("http://127.0.0.1:9666/deck?token=abcdef123456");
        assert_eq!(
            http_overlay_cell(tr, true, &HsBits::default(), None),
            ("v", "启动中".to_owned())
        );
        let failed = HsBits {
            http_error: Some(HttpOverlayErrorVM {
                kind: HttpOverlayErrorKind::PortInUse,
                port: Some(9666),
                detail: "address in use".to_owned(),
            }),
            ..HsBits::default()
        };
        assert_eq!(
            http_overlay_cell(tr, true, &failed, None),
            ("v err", "端口 9666 已被占用".to_owned())
        );
        let denied = HsBits {
            http_error: Some(HttpOverlayErrorVM {
                kind: HttpOverlayErrorKind::Other,
                port: None,
                detail: "拒绝访问".to_owned(),
            }),
            ..HsBits::default()
        };
        assert_eq!(
            http_overlay_cell(tr, true, &denied, None),
            ("v err", "无法启动：拒绝访问".to_owned())
        );
        let running = HsBits {
            http_ready: true,
            ..HsBits::default()
        };
        assert_eq!(
            http_overlay_cell(tr, true, &running, url),
            (
                "v ok",
                "http://127.0.0.1:9666/deck?token=••••••123456".to_owned()
            )
        );
        assert_eq!(
            http_overlay_cell(tr, true, &running, None),
            ("v", String::new()),
            "地址还没拉到"
        );
        assert_eq!(
            http_overlay_cell(tr, false, &failed, url),
            ("v", String::new()),
            "开关关着"
        );
    }
}

#[cfg(test)]
mod schema_note_tests {
    use super::{schema_note_key, schema_note_tone, NoteTone};

    /// 外部审阅 UI8：元数据未到且未失败（首拉回包前、首轮失败后静默等 1 s 重拉那段）挂中性的「正在加载设置…」；失败挂
    /// `.note.err` +「重试」（与改前一致，失败优先）；元数据到了不挂。
    #[test]
    fn loading_note_until_schema_arrives_and_failure_wins() {
        assert_eq!(
            schema_note_tone(false, false),
            Some(NoteTone::Info),
            "未到且未失败：正在加载设置…"
        );
        assert_eq!(schema_note_tone(false, true), None, "元数据到了不挂");
        assert_eq!(
            schema_note_tone(true, false),
            Some(NoteTone::Err),
            "拉取失败：.note.err +「重试」"
        );
        assert_eq!(
            schema_note_tone(true, true),
            Some(NoteTone::Err),
            "失败优先"
        );
        // A10：原 `schema_note` 函数体源码锁改为断言抽出的 `schema_note_key`
        assert_eq!(
            schema_note_key(NoteTone::Info),
            "settings.schemaLoading",
            "加载中提示"
        );
        assert_eq!(
            schema_note_key(NoteTone::Err),
            "settings.schemaFailed",
            "失败提示"
        );
        for locale in [
            include_str!("../../../../../locales/zh-CN.json"),
            include_str!("../../../../../locales/en-US.json"),
        ] {
            assert!(
                locale.contains(r#""settings.schemaLoading":"#),
                "两种语言都有加载中文案"
            );
        }
    }
}

#[cfg(test)]
mod changed_count_tests {
    use hm_contract::settings_ui::{SettingGroup, SettingRowMode, SettingRowSchema};
    use serde_json::{json, Map, Value};

    use super::changed_count;

    fn row(
        key: &str,
        group: SettingGroup,
        mode: SettingRowMode,
        factory: Option<Value>,
    ) -> SettingRowSchema {
        SettingRowSchema {
            id: format!("set-{key}"),
            key: Some(key.to_owned()),
            group,
            mode,
            factory,
            ..SettingRowSchema::default()
        }
    }

    /// 「已改 n」只数本组、有出厂值、帧里有当前值且与出厂值不同的行；普通模式专属行与没给出厂值的行不数。
    #[test]
    fn counts_only_rows_that_differ_from_factory() {
        use SettingGroup::{Data, Overlay, System};
        use SettingRowMode::{Both, ExpertOnly, NormalOnly};
        let rows = [
            row("a", Overlay, ExpertOnly, Some(json!(true))),
            row("b", Overlay, Both, Some(json!(0.6))),
            row("c", Overlay, ExpertOnly, Some(json!("dark"))),
            row("d", Overlay, NormalOnly, Some(json!(false))),
            row("e", Overlay, ExpertOnly, None),
            row("f", System, ExpertOnly, Some(json!(1))),
        ];
        let cur: Map<String, Value> = serde_json::from_value(json!({
            "a": false, "b": 0.6, "d": true, "e": "x", "f": 2
        }))
        .expect("对象");
        // a 改过；b 没改；c 帧里没有当前值；d 普通模式专属；e 没有出厂值
        assert_eq!(changed_count(&rows, Overlay, &cur), 1);
        assert_eq!(changed_count(&rows, System, &cur), 1);
        assert_eq!(changed_count(&rows, Data, &cur), 0);
    }
}
