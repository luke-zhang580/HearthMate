//! 悬浮层卡组面板 PoC：复刻 `src/renderer/overlay.html` 的 `#deck-panel` 骨架与
//! `overlayConstructed/deck.ts` 主列表路径的 DOM / 类名（卡牌行槽位同 `shared/cardRow.ts`：
//! `[.shade][.gem][.name][.marks][.cnt][.pct]`），CSS 零改动，可与 TS 构建逐元素截图对拍。
//!
//! 覆盖：标题、职业点、副标题 chip、工具条按钮（静态）、主列表卡牌行（品质标记、剩余计数、抽光压暗、
//! 模型污染降级、抽牌概率列与悬停提示）、底栏「牌库 / 手牌」胶囊。
//!
//! 未覆盖（批 4 正式实现，逐项见 README）：回合行、告警行、阶段区块、手牌区、牌库顶 / 底已知、备牌 /
//! 衍生 / 墓地、计数器徽章、今日 / 思考胶囊、chip 溢出截断、与对手面板的关联高亮、卡牌大图、
//! 拖拽 / 缩放 / 落位几何（面板固定放在左上 24px / 96px）、卡图懒加载（`art=cdn` 时直接写背景）。
//!
//! 状态模型：宿主帧进来时 [`DeckStore::apply`] 按「结构没变就只写行级信号」打补丁——结构（行集合与
//! 顺序、概率列有无）变化才整表重建。这就是 TS 里 5 个指纹模块 + `patchDeckPanelValues` 手写的那套
//! 逻辑，在细粒度信号下退化成十几行（台账 §4.3 推荐理由 1）。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use leptos::either::Either;
use leptos::prelude::*;
use wasm_bindgen::JsValue;

use hm_contract::types::{CardVM, DeckRecord};
use serde::{Deserialize, Serialize};

use crate::boot::{self, Mode, Params, Ready};
use crate::bridge;
use crate::i18n::{I18n, Tr};
use crate::perf::{self, FrameHooks};

/* ───────────────────────── 帧形状（PoC 专用的宽松子集） ───────────────────────── */
//
// 卡牌 / 战绩直接用契约类型（`hm_contract::types::{CardVM, DeckRecord}`，字段与 serde 口径同宿主）。
// 帧外壳不能直接用 `hm_contract::types::AppState`：契约类型的字段全部必填，而 PoC 的样例帧
// （`fixtures/deck-frame.json`）与宿主热帧（不带低频分片 `settings`）都只是子集，`mode=json` 的每帧
// 反序列化成本也要与 r7-wasm0b 的实测口径一致。所以这里保留 PoC 自己的宽松镜像（缺字段取缺省）；
// 批 4 正式实现改走 `state.rs` 的合帧器 + `AppState`（主窗已经这么做）。

/// 我方卡组面板（`DeckVM` 的子集）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DeckLite {
    name: String,
    total_remaining: i64,
    hand_size: i64,
    cards: Vec<CardVM>,
    #[serde(skip_serializing_if = "Option::is_none")]
    record: Option<DeckRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model_tainted: Option<bool>,
}

/// 对局信息（`GameVM` 的子集；`coinPlay` 按线上字面量读）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GameLite {
    in_game: bool,
    turn: i64,
    my_turn: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    game_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    format_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    my_class: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    coin_play: Option<String>,
}

/// 面板尺寸（`OverlaySize`；`h <= 0` 表示自动高度）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct OverlaySizeLite {
    w: f64,
    h: f64,
}

impl Default for OverlaySizeLite {
    fn default() -> Self {
        Self { w: 280.0, h: -1.0 }
    }
}

/// 悬浮层用到的设置子集（`AppSettings`；缺省值照抄宿主出厂值）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct OverlaySettings {
    overlay_opacity: f64,
    overlay_font_scale: f64,
    overlay_scale: f64,
    click_through_locked: bool,
    overlay_show_drawn: bool,
    overlay_draw_odds: bool,
    overlay_size_deck: OverlaySizeLite,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            overlay_opacity: 0.94,
            overlay_font_scale: 1.0,
            overlay_scale: 1.0,
            click_through_locked: false,
            overlay_show_drawn: true,
            overlay_draw_odds: true,
            overlay_size_deck: OverlaySizeLite::default(),
        }
    }
}

/// 宿主整帧（`AppState` 的子集）。`i18n` 只在 `get-state` 回包里是整字典（热帧不带，M-04）；
/// `settings` 是低频分片，热帧里没有它，缺省时沿用上一份（新值从 `state-shard` 来）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AppStateLite {
    seq: i64,
    lang: String,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    i18n: HashMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<OverlaySettings>,
    game: GameLite,
    deck: Option<DeckLite>,
}

/// `state-shard` 事件载荷（PoC 只关心 `settings`）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StateShardLite {
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<OverlaySettings>,
}

/* ───────────────────────── 纯函数（与 TS 同口径） ───────────────────────── */

/// 品质白名单（同 `cardRow.ts` 的 `premiumTier`）：仅 1/2/3 有效。
fn premium_tier(premium: Option<i64>) -> u8 {
    match premium {
        Some(1) => 1,
        Some(2) => 2,
        Some(3) => 3,
        _ => 0,
    }
}

/// 稀有度白名单（同 `cardRow.ts` 的 `RARITY_CLASS`），未知值不拼 class。
const RARITIES: [&str; 5] = ["FREE", "COMMON", "RARE", "EPIC", "LEGENDARY"];

/// `.gem` 的 class：`gem r-<稀有度小写> q-<品质>`。
fn gem_class(rarity: Option<&str>, premium: u8) -> String {
    let mut cls = String::from("gem");
    if let Some(r) = rarity.filter(|r| RARITIES.contains(r)) {
        cls.push_str(" r-");
        cls.push_str(&r.to_ascii_lowercase());
    }
    if premium > 0 {
        cls.push_str(" q-");
        cls.push_str(&premium.to_string());
    }
    cls
}

/// 品质 → marks 槽图标（同 `cardRow.ts` 的 `QUALITY_ICON`）。
fn quality_icon(premium: u8) -> &'static str {
    match premium {
        1 => "#i-star-f",
        2 => "#i-diamond-f",
        _ => "#i-brush-f",
    }
}

/// 主列表张数标签（同 `deck.ts` 的 `deckMainCountLabel`）：模型污染时剩余只是上界。
fn count_label(remaining: i64, tainted: bool) -> String {
    if !tainted {
        format!("×{remaining}")
    } else if remaining > 0 {
        format!("≤{remaining}")
    } else {
        String::new()
    }
}

/// 同 `shared/overlay/prob.ts` 的 `sane`：份数夹到 `[0, 牌库张数]`。
fn sane(copies: i64, deck: i64) -> (i64, i64) {
    let n = deck.max(0);
    (copies.clamp(0, n), n)
}

/// 下一抽抽到这张牌的概率（`nextDrawChance`）。
fn next_draw_chance(copies: i64, deck: i64) -> f64 {
    let (k, n) = sane(copies, deck);
    if n == 0 {
        0.0
    } else {
        k as f64 / n as f64
    }
}

/// 接下来 `draws` 抽里至少抽到一张的概率（`drawWithinChance`，超几何连乘）。
fn draw_within_chance(copies: i64, deck: i64, draws: i64) -> f64 {
    let (k, n) = sane(copies, deck);
    let d = draws.clamp(0, n);
    if k == 0 || n == 0 || d == 0 {
        return 0.0;
    }
    let mut miss = 1.0;
    for i in 0..d {
        let left = n - k - i;
        if left <= 0 {
            return 1.0;
        }
        miss *= left as f64 / (n - i) as f64;
    }
    1.0 - miss
}

/// 概率 → 一位小数百分比（`formatDrawPct`）。先放大到千分位再四舍五入，
/// 与 JS `toFixed(1)` 的「恰好一半进位」一致（`{:.1}` 是银行家舍入）。
fn format_draw_pct(p: f64) -> String {
    if !p.is_finite() {
        return String::new();
    }
    let tenths = (p.clamp(0.0, 1.0) * 1000.0).round() / 10.0;
    format!("{tenths:.1}%")
}

/// `.pct` 列文案：抽光 / 牌库空时留空（显示 0.0% 会让人以为还有机会）。
fn pct_text(remaining: i64, total: i64) -> String {
    let (k, n) = sane(remaining, total);
    if k == 0 || n == 0 {
        String::new()
    } else {
        format_draw_pct(next_draw_chance(k, n))
    }
}

/// `.pct` 悬停提示（`deckRowPct` 的概率部分；PoC 没有 metaStats，不含胜率行）。
fn pct_tip(tr: Tr, remaining: i64, total: i64) -> Option<String> {
    let (k, n) = sane(remaining, total);
    if k == 0 || n == 0 {
        return None;
    }
    let mut lines = vec![format!(
        "{} {}",
        tr.t("overlay.drawNext")(),
        format_draw_pct(next_draw_chance(k, n))
    )];
    for draws in [2_i64, 3] {
        let draws_text = draws.to_string();
        let label = tr.fmt("overlay.drawWithin", &[("n", draws_text.as_str())]);
        let chance = format_draw_pct(draw_within_chance(k, n, draws));
        lines.push(format!("{label} {chance}"));
    }
    Some(lines.join("\n"))
}

/* ───────────────────────── 状态 ───────────────────────── */

/// 面板头部用到的字段（整体比较，变了才通知）。
#[derive(Clone, Debug, Default, PartialEq)]
struct HeaderVM {
    deck_name: String,
    my_class: Option<String>,
    format_type: Option<String>,
    record: Option<DeckRecord>,
    coin_play: Option<String>,
}

/// 写在 `<html>` 上的悬浮层根变量（变了才写 CSSOM）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct RootVars {
    opacity: f64,
    scale: f64,
    font_scale: f64,
    locked: bool,
}

/// 主列表的一行：身份字段是结构（变了整表重建），`remaining` 是行级信号（只打补丁）。
#[derive(Clone)]
struct RowModel {
    card_id: String,
    name: String,
    cost: i64,
    rarity: Option<String>,
    premium: u8,
    remaining: RwSignal<i64>,
}

impl RowModel {
    fn from_card(c: &CardVM) -> Self {
        Self {
            card_id: c.card_id.clone(),
            name: c.name.clone(),
            cost: c.cost,
            rarity: c.rarity.clone(),
            premium: premium_tier(c.premium),
            remaining: RwSignal::new(c.remaining),
        }
    }

    fn same_card(&self, c: &CardVM) -> bool {
        self.card_id == c.card_id
            && self.name == c.name
            && self.cost == c.cost
            && self.rarity == c.rarity
            && self.premium == premium_tier(c.premium)
    }
}

/// 值没变就不写（`RwSignal::set` 不比较，写了就通知）。返回是否写入。
fn set_if_ne<T: PartialEq + Send + Sync + 'static>(sig: RwSignal<T>, value: T) -> bool {
    let changed = sig.with_untracked(|cur| *cur != value);
    if changed {
        sig.set(value);
    }
    changed
}

/// 卡组面板的全部信号（`Copy`，可放进视图闭包）。
#[derive(Clone, Copy)]
struct DeckStore {
    header: RwSignal<HeaderVM>,
    rows: RwSignal<Vec<RowModel>>,
    has_deck: RwSignal<bool>,
    total_remaining: RwSignal<i64>,
    hand_size: RwSignal<i64>,
    tainted: RwSignal<bool>,
    draw_odds: RwSignal<bool>,
    show_drawn: RwSignal<bool>,
    width_px: RwSignal<f64>,
    font_px: RwSignal<i64>,
    root: RwSignal<RootVars>,
    /// `mode=rebuild` 每帧自增，迫使整张列表重建
    rebuild_tick: RwSignal<u64>,
}

impl DeckStore {
    fn create() -> Self {
        Self {
            header: RwSignal::new(HeaderVM::default()),
            rows: RwSignal::new(Vec::new()),
            has_deck: RwSignal::new(false),
            total_remaining: RwSignal::new(0),
            hand_size: RwSignal::new(0),
            tainted: RwSignal::new(false),
            draw_odds: RwSignal::new(true),
            show_drawn: RwSignal::new(true),
            width_px: RwSignal::new(280.0),
            font_px: RwSignal::new(13),
            root: RwSignal::new(RootVars::default()),
            rebuild_tick: RwSignal::new(0),
        }
    }

    /// 设置分片（同 `overlay.ts` 的根变量注入与 `overlayFrame.applySize` 的宽度 / 字号）。
    fn apply_settings(self, s: &OverlaySettings) {
        set_if_ne(self.draw_odds, s.overlay_draw_odds);
        set_if_ne(self.show_drawn, s.overlay_show_drawn);
        let w = s.overlay_size_deck.w;
        set_if_ne(self.width_px, if w > 0.0 { w } else { 280.0 });
        // overlayFontPx：round(13 × 字号倍率)
        set_if_ne(self.font_px, (13.0 * s.overlay_font_scale).round() as i64);
        let vars = RootVars {
            opacity: s.overlay_opacity,
            scale: s.overlay_scale,
            font_scale: s.overlay_font_scale,
            locked: s.click_through_locked,
        };
        if set_if_ne(self.root, vars) {
            apply_root_vars(vars);
        }
    }

    /// 一帧进来：结构没变只写行级信号，变了整表重建。
    fn apply(self, frame: &AppStateLite) {
        if let Some(settings) = &frame.settings {
            self.apply_settings(settings);
        }
        let deck = frame.deck.as_ref();
        set_if_ne(
            self.header,
            HeaderVM {
                deck_name: deck.map(|d| d.name.clone()).unwrap_or_default(),
                my_class: frame.game.my_class.clone(),
                format_type: frame.game.format_type.clone(),
                record: deck.and_then(|d| d.record.clone()),
                coin_play: frame.game.coin_play.clone(),
            },
        );
        set_if_ne(
            self.tainted,
            deck.and_then(|d| d.model_tainted).unwrap_or(false),
        );
        set_if_ne(self.has_deck, deck.is_some_and(|d| !d.cards.is_empty()));
        set_if_ne(self.total_remaining, deck.map_or(0, |d| d.total_remaining));
        set_if_ne(self.hand_size, deck.map_or(0, |d| d.hand_size));

        // 「显示已抽」两档（同 `deckTrackerVisibleCards`）：隐藏档只留仍在牌库里的
        let show_drawn = self.show_drawn.get_untracked();
        let visible: Vec<&CardVM> = deck
            .map(|d| {
                d.cards
                    .iter()
                    .filter(|c| show_drawn || c.remaining > 0)
                    .collect()
            })
            .unwrap_or_default();
        let same = self.rows.with_untracked(|rows| {
            rows.len() == visible.len() && rows.iter().zip(&visible).all(|(r, c)| r.same_card(c))
        });
        if same {
            self.rows.with_untracked(|rows| {
                for (row, card) in rows.iter().zip(&visible) {
                    set_if_ne(row.remaining, card.remaining);
                }
            });
        } else {
            self.rows
                .set(visible.into_iter().map(RowModel::from_card).collect());
        }
    }
}

/// 悬浮层根变量：`--panel-alpha`（无皮肤引擎时 TS 的兜底写法）、缩放、字号倍率、锁定 / 光晕 / 校准态。
fn apply_root_vars(v: RootVars) {
    boot::set_root_style("--panel-alpha", &v.opacity.to_string());
    boot::set_root_style("--overlay-scale", &v.scale.to_string());
    boot::set_root_style("--overlay-user-scale", &v.scale.to_string());
    boot::set_root_style("--overlay-font-scale", &v.font_scale.to_string());
    boot::set_root_attr("data-locked", if v.locked { "true" } else { "false" });
    // UI-07：面板实际不透明度 < .7 时文字加光晕
    boot::set_root_attr("data-halo", if v.opacity < 0.7 { "on" } else { "off" });
    boot::set_root_attr("data-calib", "off");
}

/* ───────────────────────── 合成帧（帧驱动用） ───────────────────────── */

/// 从最近一帧出发模拟对局：每帧「抽一张」（轮转挑一张还有剩余的牌 −1，手牌 +1），
/// 牌库抽空就复位。每帧都会改 1 行张数、全部行的概率列与底栏两个数字。
struct Sim {
    frame: AppStateLite,
    cursor: usize,
    json: String,
}

impl Sim {
    fn new(frame: AppStateLite) -> Self {
        Self {
            frame,
            cursor: 0,
            json: String::new(),
        }
    }

    fn advance(&mut self) {
        let Some(deck) = self.frame.deck.as_mut() else {
            return;
        };
        let n = deck.cards.len();
        if n == 0 {
            return;
        }
        if deck.total_remaining <= 0 {
            for card in &mut deck.cards {
                card.remaining = card.initial;
            }
            deck.hand_size = 3;
        } else {
            for step in 0..n {
                let i = (self.cursor + step) % n;
                if deck.cards[i].remaining > 0 {
                    deck.cards[i].remaining -= 1;
                    self.cursor = i + 1;
                    break;
                }
            }
            deck.hand_size = (deck.hand_size + 1).min(10);
        }
        deck.total_remaining = deck.cards.iter().map(|c| c.remaining.max(0)).sum();
        self.frame.seq += 1;
    }
}

fn with_owner<T>(owner: Option<&Owner>, f: impl FnOnce() -> T) -> T {
    match owner {
        Some(owner) => owner.with(f),
        None => f(),
    }
}

fn frame_hooks(
    mode: Mode,
    store: DeckStore,
    owner: Option<Owner>,
    sim: Rc<RefCell<Option<Sim>>>,
) -> FrameHooks {
    let prepare: Box<dyn FnMut()> = {
        let sim = Rc::clone(&sim);
        Box::new(move || {
            if let Some(s) = sim.borrow_mut().as_mut() {
                s.advance();
                if mode == Mode::Json {
                    s.json = serde_json::to_string(&s.frame).unwrap_or_default();
                }
            }
        })
    };
    let apply: Box<dyn FnMut()> = Box::new(move || {
        let guard = sim.borrow();
        let Some(s) = guard.as_ref() else {
            return;
        };
        with_owner(owner.as_ref(), || match mode {
            Mode::Fine => store.apply(&s.frame),
            Mode::Json => match serde_json::from_str::<AppStateLite>(&s.json) {
                Ok(frame) => store.apply(&frame),
                Err(err) => leptos::logging::warn!("[hm-ui] 合成帧反序列化失败：{err}"),
            },
            Mode::Rebuild => {
                store.apply(&s.frame);
                store.rebuild_tick.update(|n| *n += 1);
            }
        });
    });
    FrameHooks { prepare, apply }
}

/* ───────────────────────── 数据源 ───────────────────────── */

fn decode_frame(payload: &JsValue) -> Option<AppStateLite> {
    let text = bridge::to_json_text(payload)?;
    match serde_json::from_str(&text) {
        Ok(frame) => Some(frame),
        Err(err) => {
            leptos::logging::warn!("[hm-ui] 宿主帧解析失败：{err}");
            None
        }
    }
}

/// 有宿主：`get_state` 取首帧（带整字典），`state` / `state-shard` / `i18n` 三条流增量；
/// 订阅挂上后 `renderer_ready` 请宿主补发一帧（同 TS 桥的时序，防订阅窗口期漏帧）。
/// 无宿主：先读 `locales/<lang>.json`，再读 `fixtures/deck-frame.json`（字典先到，首帧不闪键名）。
fn start_data(params: &Params, tr: Tr, store: DeckStore, accept: Rc<dyn Fn(AppStateLite)>) {
    if params.tauri {
        let on_state = Rc::clone(&accept);
        let subscribed = bridge::listen("state", move |payload| {
            if let Some(frame) = decode_frame(&payload) {
                on_state(frame);
            }
        });
        if let Err(err) = bridge::listen("state-shard", move |payload| {
            let shard = bridge::to_json_text(&payload)
                .and_then(|text| serde_json::from_str::<StateShardLite>(&text).ok());
            if let Some(settings) = shard.and_then(|s| s.settings) {
                store.apply_settings(&settings);
            }
        }) {
            leptos::logging::warn!("[hm-ui] 订阅 state-shard 失败：{err:?}");
        }
        if let Err(err) = bridge::listen("i18n", move |payload| {
            let dict = bridge::to_json_text(&payload)
                .and_then(|text| serde_json::from_str::<HashMap<String, String>>(&text).ok());
            if let Some(dict) = dict {
                tr.set_dict(dict);
            }
        }) {
            leptos::logging::warn!("[hm-ui] 订阅 i18n 失败：{err:?}");
        }
        match subscribed {
            Ok(promise) => bridge::on_settle(&promise, |res| {
                if res.is_err() {
                    leptos::logging::warn!("[hm-ui] 订阅 state 失败");
                    return;
                }
                match bridge::invoke("renderer_ready") {
                    Ok(p) => bridge::on_settle(&p, |r| {
                        if let Err(err) = r {
                            leptos::logging::warn!("[hm-ui] renderer_ready 失败：{err:?}");
                        }
                    }),
                    Err(err) => leptos::logging::warn!("[hm-ui] renderer_ready 失败：{err:?}"),
                }
            }),
            Err(err) => leptos::logging::warn!("[hm-ui] 订阅 state 失败：{err:?}"),
        }
        match bridge::invoke("get_state") {
            Ok(promise) => bridge::on_settle(&promise, move |res| match res {
                Ok(payload) => {
                    if let Some(frame) = decode_frame(&payload) {
                        accept(frame);
                    }
                }
                Err(err) => leptos::logging::warn!("[hm-ui] get_state 失败：{err:?}"),
            }),
            Err(err) => leptos::logging::warn!("[hm-ui] get_state 失败：{err:?}"),
        }
        return;
    }

    let lang = params.lang.clone();
    bridge::fetch_text(&format!("./locales/{lang}.json"), move |res| {
        match res.map(|text| serde_json::from_str::<HashMap<String, String>>(&text)) {
            Ok(Ok(dict)) => tr.set(I18n::new(lang.clone(), dict)),
            Ok(Err(err)) => leptos::logging::warn!("[hm-ui] 字典解析失败：{err}"),
            Err(err) => leptos::logging::warn!("[hm-ui] 读取字典失败：{err:?}"),
        }
        bridge::fetch_text("./fixtures/deck-frame.json", move |res| match res {
            Ok(text) => match serde_json::from_str::<AppStateLite>(&text) {
                Ok(mut frame) => {
                    // 样例模式以 URL 的 lang 为准（字典就是按它读的）
                    frame.lang = lang;
                    accept(frame);
                }
                Err(err) => leptos::logging::warn!("[hm-ui] 样例帧解析失败：{err}"),
            },
            Err(err) => leptos::logging::warn!("[hm-ui] 读取样例帧失败：{err:?}"),
        });
    });
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 工具条按钮（静态；TS 由 `overlay.ts` 绑定行为，读屏名走 `data-i18n-aria`）。
fn tool_button(
    tr: Tr,
    id: &'static str,
    tool: &'static str,
    aria_key: &'static str,
    icon: &'static str,
) -> impl IntoView {
    view! {
        <button
            type="button"
            class="btn icon xs"
            id=id
            data-tool=tool
            data-i18n-aria=aria_key
            aria-label=tr.t(aria_key)
            tabindex="-1"
        >
            <svg class="ic" aria-hidden="true">
                <use href=icon></use>
            </svg>
        </button>
    }
}

/// 副标题 chip（同 `deck.ts` 的 subChips：职业 1 < 格式 2 < W-L 3 < 先后手 4）。
/// PoC 不做溢出截断（TS 的 `renderSubChips` 放不下时按优先级摘掉）。
fn sub_chips(store: DeckStore, tr: Tr) -> impl IntoView {
    move || {
        let header = store.header.get();
        let mut chips: Vec<(String, u8)> = vec![
            (tr.enum_or_empty("class", header.my_class.as_deref()), 1),
            (tr.enum_or_empty("ft", header.format_type.as_deref()), 2),
        ];
        if let Some(r) = &header.record {
            let (w, l, rate) = (r.w.to_string(), r.l.to_string(), r.rate.to_string());
            chips.push((
                tr.fmt(
                    "decklib.record",
                    &[
                        ("w", w.as_str()),
                        ("l", l.as_str()),
                        ("rate", rate.as_str()),
                    ],
                ),
                3,
            ));
        }
        match header.coin_play.as_deref() {
            Some("play") => chips.push((tr.t("overlay.goesFirst")(), 4)),
            Some("coin") => chips.push((tr.t("overlay.goesSecond")(), 4)),
            _ => {}
        }
        chips
            .into_iter()
            .filter(|(text, _)| !text.is_empty())
            .map(|(text, prio)| {
                view! { <span class="sub-chip" data-prio=prio.to_string()>{text}</span> }
            })
            .map(IntoAny::into_any)
            .collect_view()
    }
}

/// 一行卡牌（同 `shared/cardRow.ts` 的 `buildCardRow` + `deck.ts` 主列表的行级属性）。
fn card_row(row: RowModel, store: DeckStore, tr: Tr, odds: bool, art: bool) -> impl IntoView {
    let RowModel {
        card_id,
        name,
        cost,
        rarity,
        premium,
        remaining,
    } = row;
    let row_class = if premium > 0 {
        format!("row q-{premium}")
    } else {
        "row".to_owned()
    };
    let gem = gem_class(rarity.as_deref(), premium);
    // TS 走 card-art:// 缓存协议 + 进视口懒加载；PoC 缺省不加载卡图（实测稳定、离线可跑）
    let art_css =
        art.then(|| format!("url(\"https://art.hearthstonejson.com/v1/tiles/{card_id}.png\")"));
    let premium_attr = (premium > 0).then(|| premium.to_string());
    let name_tip = {
        let name = name.clone();
        move || {
            if premium > 0 {
                let quality = tr.get(&format!("quality.{premium}"));
                tr.fmt(
                    "overlay.premiumName",
                    &[("name", name.as_str()), ("quality", quality.as_str())],
                )
            } else {
                name.clone()
            }
        }
    };
    let depleted = move || !store.tainted.get() && remaining.get() == 0;
    let cnt = move || count_label(remaining.get(), store.tainted.get());
    let marks = (premium > 0).then(|| {
        let label = move || tr.get(&format!("quality.{premium}"));
        view! {
            <div class="marks">
                <svg class=format!("ic q q-{premium}") aria-hidden="true" data-tip=label title=label>
                    <use href=quality_icon(premium)></use>
                </svg>
            </div>
        }
    });
    // 概率列的有无是结构（同 TS：结构指纹里有 overlayDrawOdds），值是行级
    let pct = odds.then(|| {
        let text = move || pct_text(remaining.get(), store.total_remaining.get());
        let tip = move || pct_tip(tr, remaining.get(), store.total_remaining.get());
        view! { <div class="pct" data-tip=tip title=tip>{text}</div> }
    });
    view! {
        <div
            class=row_class
            class:depleted=depleted
            data-card-id=card_id
            data-deck-main="1"
            data-premium=premium_attr
            style:order="0"
            style:background-image=art_css
        >
            <div class="shade"></div>
            <div class=gem>{cost.to_string()}</div>
            <div class="name" data-tip=name_tip.clone() title=name_tip data-tip-overflow="">
                <span>{name}</span>
            </div>
            {marks}
            <div class="cnt">{cnt}</div>
            {pct}
        </div>
    }
}

/// 主列表：`rows` / 概率列开关 / `rebuild_tick` 变了才重建；张数与概率只走行级信号。
fn deck_rows(store: DeckStore, tr: Tr, art: bool) -> impl IntoView {
    move || {
        store.rebuild_tick.track();
        let odds = store.draw_odds.get() && !store.tainted.get();
        let rows = store.rows.get();
        if rows.is_empty() {
            Either::Left(view! {
                <div class="placeholder" style:order="-2">{tr.t("overlay.noDeck")}</div>
            })
        } else {
            Either::Right(
                rows.into_iter()
                    .map(|row| card_row(row, store, tr, odds, art))
                    .map(IntoAny::into_any)
                    .collect_view(),
            )
        }
    }
}

/// 底栏（同 `deck.ts` 的 `renderDeckFooter`，PoC 只有「牌库 / 手牌」两枚）。
fn deck_footer(store: DeckStore, tr: Tr) -> impl IntoView {
    move || {
        store.has_deck.get().then(|| {
            let deck_text =
                move || format!("{} {}", tr.t("overlay.deck")(), store.total_remaining.get());
            let hand_text = move || format!("{} {}", tr.t("overlay.hand")(), store.hand_size.get());
            view! {
                <span class="foot-pill deck">
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-deck"></use>
                    </svg>
                    <span>{deck_text}</span>
                </span>
                <span class="foot-pill hand">
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-hand"></use>
                    </svg>
                    <span>{hand_text}</span>
                </span>
            }
        })
    }
}

/// 悬浮层 PoC 页面。
pub fn page(params: Params, ready: Rc<Ready>) -> impl IntoView {
    let tr = Tr::default();
    let store = DeckStore::create();
    let owner = Owner::current();
    let sim: Rc<RefCell<Option<Sim>>> = Rc::new(RefCell::new(None));

    // 帧入口：seq 单调（同 TS 桥，丢弃乱序旧帧）；整字典随帧来时换字典；合成帧从最新宿主帧出发
    let accept: Rc<dyn Fn(AppStateLite)> = {
        let owner = owner.clone();
        let sim = Rc::clone(&sim);
        let ready = Rc::clone(&ready);
        let last_seq = Cell::new(i64::MIN);
        Rc::new(move |mut frame: AppStateLite| {
            if frame.seq <= last_seq.get() {
                return;
            }
            last_seq.set(frame.seq);
            if frame.i18n.is_empty() {
                tr.set_lang(&frame.lang);
            } else {
                let dict = std::mem::take(&mut frame.i18n);
                tr.set(I18n::new(frame.lang.clone(), dict));
            }
            with_owner(owner.as_ref(), || store.apply(&frame));
            *sim.borrow_mut() = Some(Sim::new(frame));
            ready.frame_done();
        })
    };
    start_data(&params, tr, store, accept);
    perf::start(&params, ready, frame_hooks(params.mode, store, owner, sim));

    let art = params.art;
    let klass = move || {
        store
            .header
            .with(|h| h.my_class.clone().unwrap_or_default())
    };
    let klass_tip = move || {
        let raw = store.header.with(|h| h.my_class.clone());
        raw.filter(|c| !c.is_empty())
            .map(|c| tr.enum_or_empty("class", Some(c.as_str())))
    };
    let title = move || {
        let name = store.header.with(|h| h.deck_name.clone());
        if name.is_empty() {
            tr.t("overlay.myDeck")()
        } else {
            name
        }
    };

    view! {
        <div id="calib-zones" class="calib-zones" aria-hidden="true"></div>
        <div
            id="deck-panel"
            class="panel"
            data-klass=klass
            style:left="24px"
            style:top="96px"
            style:width=move || format!("{}px", store.width_px.get())
            style:font-size=move || format!("{}px", store.font_px.get())
        >
            <div class="panel-header">
                <div class="panel-title-row">
                    <span
                        class="klass-dot"
                        aria-hidden="true"
                        data-klass=klass
                        data-tip=klass_tip
                        title=klass_tip
                    ></span>
                    <span class="panel-title" id="deck-title">{title}</span>
                    <span
                        class="lock-badge"
                        data-i18n-tip="status.overlay.locked"
                        data-tip=tr.t("status.overlay.locked")
                        aria-hidden="true"
                    >
                        <svg class="ic xs" aria-hidden="true">
                            <use href="#i-lock"></use>
                        </svg>
                    </span>
                    <span class="hud-pills panel-hp" id="deck-hp"></span>
                </div>
                <div class="panel-sub-row">
                    <span class="deck-runes" id="deck-runes"></span>
                    <span class="panel-sub" id="deck-sub">{sub_chips(store, tr)}</span>
                    <div class="panel-tools" tabindex="-1">
                        {tool_button(tr, "deck-tool-deck", "deck", "tools.deck", "#i-library")}
                        {tool_button(tr, "deck-tool-adjust", "adjust", "tools.adjust", "#i-sliders")}
                        {tool_button(tr, "deck-tool-blocks", "blocks", "tools.blocks", "#i-layers")}
                        {tool_button(tr, "deck-tool-lock", "lock", "tools.lock", "#i-lock")}
                        {tool_button(tr, "deck-tool-legend", "legend", "tools.legend", "#i-question")}
                    </div>
                </div>
            </div>
            <div class="tools-pop hidden" id="deck-tools-pop"></div>
            <div class="tip-once hidden" id="deck-tool-tip"></div>
            <div class="panel-turn" id="turn-line"></div>
            <div class="alert-line hidden" id="deck-alert">
                <svg class="ic" aria-hidden="true"></svg>
                <span class="txt"></span>
                <span class="more"></span>
            </div>
            <div class="panel-body" id="deck-body">
                <div class="waiting-card hidden" id="deck-waiting">
                    <div class="head">
                        <svg class="ic" aria-hidden="true">
                            <use href="#i-hourglass"></use>
                        </svg>
                        <span class="t"></span>
                    </div>
                    <div class="state"></div>
                    <div class="coach"></div>
                    <div class="btn-row"></div>
                </div>
                {deck_rows(store, tr, art)}
            </div>
            <div class="panel-counters" id="deck-counters">
                <button type="button" class="counter-more hidden" id="deck-counter-more"></button>
            </div>
            <div class="panel-footer" id="deck-footer">{deck_footer(store, tr)}</div>
            <div class="resize-grip" aria-hidden="true">
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-resize"></use>
                </svg>
            </div>
        </div>
    }
}
