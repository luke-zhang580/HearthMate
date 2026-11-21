//! 战棋面板宿主 VM：`AppState.bgPanel` 的唯一判定入口
//! [`bg_panel_vm`]，以及置顶（随从 / 种族）的口径与 `bg-pin` 命令的读写决策 [`bg_pin_plan`]。
//!
//! 契约形状在 `hm_contract::bg_panel`，这里全量重导出。宿主帧装配（`hm-app` 的 `compose_frame`）在叠完云端场均 /
//! 英雄候选 / 对手 MMR、做完主播脱敏之后每帧调一次，悬浮层只读这里的结论。
//!
//! # 置顶的读写口径
//!
//! - **生效的置顶**：设置 `bgPinsRemember` 为 `true` 时取设置里的 `bgPinnedMinions` / `bgPinnedRaces`（跨局），否则取宿主
//!   内存里的本局置顶 [`BgPins`]——它挂在战棋会话上（`BgSession.bg_session_pins`），离开战棋 / 换局（会话整份换新）即清空，
//!   重连快照随会话一起带回；全屏层与独立战棋窗看的是同一份。
//! - **写**：只经 `bg-pin`（[`bg_pin_plan`] 决策、宿主在设置串行闸下落地）：没开「记住」时翻转只改本局置顶；开着时翻转
//!   只写那一类的设置列表；打开「记住」把本局这份写进设置，关掉「记住」把当前这份留在本局、设置里的两份清空。随从按根 id
//!   （剥 CORE_ / VAN_ 与金色 _G）、种族按部落口径（MECHANICAL 记成 MECH）记，每类最多 [`BG_PINS_MAX`] 项、超出丢最早的。
//!   悬浮层也可以经 `set-setting` 直接写这三个设置键（它们在悬浮层可写键白名单里），宿主读到的就是它写下的值。

pub use hm_contract::bg_panel::*;

use std::collections::{BTreeSet, HashMap, HashSet};

use serde_json::{Map, Value};

use crate::bg::pool::{bg_pool_base_id, BG_POOL_MAX_TIER};
use crate::bg::tribes::BG_TRIBE_RACES;
use crate::bg::view::pick_opp_combat_source;
use crate::card_id::strip_set_prefix;
use crate::deck_panel::{sort_alerts, IngestAlertFlags, PanelAlertVM};
use crate::game_turn::game_round;
use hm_contract::bg::{
    BgBoardSnapVM, BgCardRefVM, BgHeroVM, BgHpCurvePointVM, BgOfferCandidateVM, BgOfferKind,
    BgOfferVM, BgPoolMinionVM, BgPoolVM, BgShopSlotVM, BgTierUpVM, SessionBgBucket,
    BG_POOL_MECHANICS,
};
use hm_contract::jsfmt::{js_number_to_string, js_round, js_to_fixed, js_trim};
use hm_contract::presentation::UiText;
use hm_contract::types::{BgVM, SessionRecapVM};

/// 每类置顶上限（与宿主设置净化的 `MAX_SETTING_ID_LIST` 同值）。
pub const BG_PINS_MAX: usize = 64;

/// 英雄有效生命（生命 + 护甲）低于它时血量挂 `.low`。
const HP_LOW: i64 = 15;

/// 血线画布：宽按 0–100 归一，高与 CSS 行高 28px 同坐标，上下各留 2px（3px 线宽贴边时不被裁掉半条）。
const HP_PLOT_W: f64 = 100.0;
const HP_PLOT_H: f64 = 28.0;
const HP_PLOT_PAD: f64 = 2.0;

/// 血线键值表只列最近这么多个回合。
const HP_TIP_ROWS: usize = 8;

/// 交手阵容浮层里的历史段数。
const RECENT_BOARDS: usize = 3;

/* ═════════════════════════ 输入 ═════════════════════════ */

/// 一份置顶：随从（根 id）与种族（部落口径），各按置顶顺序。本局置顶挂在战棋会话上（`BgSession.bg_session_pins`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BgPins {
    pub minions: Vec<String>,
    pub races: Vec<String>,
    pub tiers: Vec<String>,
    pub mechanics: Vec<String>,
}

const PIN_KINDS: [BgPinKind; 4] = [
    BgPinKind::Minion,
    BgPinKind::Race,
    BgPinKind::Tier,
    BgPinKind::Mechanic,
];

impl BgPins {
    fn list(&self, kind: BgPinKind) -> &[String] {
        match kind {
            BgPinKind::Minion => &self.minions,
            BgPinKind::Race => &self.races,
            BgPinKind::Tier => &self.tiers,
            BgPinKind::Mechanic => &self.mechanics,
        }
    }

    fn list_mut(&mut self, kind: BgPinKind) -> &mut Vec<String> {
        match kind {
            BgPinKind::Minion => &mut self.minions,
            BgPinKind::Race => &mut self.races,
            BgPinKind::Tier => &mut self.tiers,
            BgPinKind::Mechanic => &mut self.mechanics,
        }
    }
}

fn pin_setting(kind: BgPinKind) -> &'static str {
    match kind {
        BgPinKind::Minion => "bgPinnedMinions",
        BgPinKind::Race => "bgPinnedRaces",
        BgPinKind::Tier => "bgPinnedTiers",
        BgPinKind::Mechanic => "bgPinnedMechanics",
    }
}

/// [`bg_panel_vm`] / [`bg_pin_plan`] 读的设置（各字段注释是对应的设置键与缺省）：帧装配读下发给渲染层的那份设置分片，
/// `bg-pin` 读设置存储。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BgPanelSettings {
    /// `cloudStatsEnabled !== false`（缺省按开）
    pub cloud_on: bool,
    /// `bgMmrSlice ?? 'mmr-100'`
    pub mmr_slice: String,
    /// `bgTimeSlice ?? 'last-patch'`
    pub time_slice: String,
    /// `showSession`（开着才出今日战棋）
    pub show_session: bool,
    /// `bgPinsRemember === true`
    pub pins_remember: bool,
    /// `bgPinnedMinions ?? []`
    pub pinned_minions: Vec<String>,
    /// `bgPinnedRaces ?? []`
    pub pinned_races: Vec<String>,
    pub pinned_tiers: Vec<String>,
    pub pinned_mechanics: Vec<String>,
    pub highlight_golden: bool,
    pub suggest_cards: bool,
    pub suggest_tribes: bool,
}

impl BgPanelSettings {
    /// 从设置对象读（缺键 / 类型不符按各字段注明的缺省）。
    #[must_use]
    pub fn from_settings_map(settings: &Map<String, Value>) -> Self {
        let text = |key: &str, fallback: &str| {
            settings
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or(fallback)
                .to_string()
        };
        let list = |key: &str| -> Vec<String> {
            settings
                .get(key)
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        BgPanelSettings {
            cloud_on: settings.get("cloudStatsEnabled").and_then(Value::as_bool) != Some(false),
            mmr_slice: text("bgMmrSlice", "mmr-100"),
            time_slice: text("bgTimeSlice", "last-patch"),
            show_session: settings
                .get("showSession")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            pins_remember: settings.get("bgPinsRemember").and_then(Value::as_bool) == Some(true),
            pinned_minions: list("bgPinnedMinions"),
            pinned_races: list("bgPinnedRaces"),
            pinned_tiers: list("bgPinnedTiers"),
            pinned_mechanics: list("bgPinnedMechanics"),
            highlight_golden: settings
                .get("bgShopHighlightGolden")
                .and_then(Value::as_bool)
                == Some(true),
            suggest_cards: settings.get("bgShopSuggestCards").and_then(Value::as_bool)
                == Some(true),
            suggest_tribes: settings.get("bgShopSuggestTribes").and_then(Value::as_bool)
                == Some(true),
        }
    }

    /// 同 [`BgPanelSettings::from_settings_map`]，入参是 JSON 值（不是对象时按空设置）。
    #[must_use]
    pub fn from_settings_json(settings: &Value) -> Self {
        match settings.as_object() {
            Some(map) => Self::from_settings_map(map),
            None => Self::from_settings_map(&Map::new()),
        }
    }
}

/// [`bg_panel_vm`] 的输入：本帧已叠好并已脱敏的几片、引擎带出的随从池与本局置顶、设置。
#[derive(Debug, Clone, Copy)]
pub struct BgPanelInput<'a> {
    /// `state.bg`
    pub bg: &'a BgVM,
    /// `state.bgPool`（低频分片；尚未建池时 `None`）
    pub pool: Option<&'a BgPoolVM>,
    /// `state.session`（引擎按 `showSession` 已给或缺省）
    pub session: Option<&'a SessionRecapVM>,
    /// `game.turn`（日志半回合）
    pub turn: i64,
    /// `game.gameType`（今日战棋选 Duo 桶）
    pub game_type: Option<&'a str>,
    /// 宿主内存里的本局置顶
    pub session_pins: &'a BgPins,
    pub settings: &'a BgPanelSettings,
    /// 「整局视图可能不可信」三条告警的判定输入（`IngestAlertFlags::of(game, hs)`，与卡组面板告警行同一份）
    pub ingest: IngestAlertFlags,
}

/* ═════════════════════════ 入口 ═════════════════════════ */

/// 本帧的战棋面板（`AppState.bgPanel`）。纯函数：同输入同输出、不读时钟。
#[must_use]
pub fn bg_panel_vm(i: &BgPanelInput<'_>) -> BgPanelVM {
    let bg = i.bg;
    let s = i.settings;
    let pins = bg_pins_effective(s, i.session_pins);
    // Duo 的名次是队伍名次（1–4）、前二为胜，着色口径跟着换
    let top_cut = if bg.is_duo.unwrap_or(false) { 2 } else { 4 };
    let session = if s.show_session {
        i.session.and_then(|x| session_line(x, i.game_type))
    } else {
        None
    };
    let shop_pool = i.pool.filter(|_| {
        (!pins.races.is_empty() || !pins.tiers.is_empty() || !pins.mechanics.is_empty())
            && (bg.shop.is_some() || bg.shop_slots.is_some())
    });
    let shop_cards = shop_cards(shop_pool);
    BgPanelVM {
        sub: sub_chips(bg, i.turn),
        gold_tip: gold_tip(bg),
        env: env_vm(bg, &shop_cards, &pins, s),
        shop_marks: shop_marks(bg, &shop_cards, &pins, s),
        highlight_golden: s.highlight_golden.then_some(true),
        suggest_cards: s.suggest_cards.then_some(true),
        suggest_tribes: s.suggest_tribes.then_some(true),
        hp_curve: bg.hp_curve.as_deref().and_then(hp_curve_vm),
        hero_picks: hero_pick_rows(bg),
        offer: offer_vm(bg.offer.as_ref(), s),
        heroes: bg.heroes.iter().map(|h| hero_row(h, top_cut, s)).collect(),
        last_combat: last_combat_vm(bg),
        session,
        pool: i.pool.map(|p| pool_vm(p, &pins)),
        pins: bg_pins_vm(s, i.session_pins),
        alerts: bg_alerts(i.ingest),
    }
}

/// 战棋面板告警行：只有「整局视图可能不可信」三条（战棋局卡组面板整块隐藏，
/// 这三条在战棋局里只能画在 `#bg-alert`），按紧要程度排好；一条都没有时缺省（收起）。
fn bg_alerts(ingest: IngestAlertFlags) -> Option<Vec<PanelAlertVM>> {
    let mut alerts = ingest.alerts();
    sort_alerts(&mut alerts);
    (!alerts.is_empty()).then_some(alerts)
}

/* ═════════════════════════ 通用 ═════════════════════════ */

/// 整数原样（十进制，不加千分位）。
fn n_text(n: i64) -> UiText {
    UiText::raw(n.to_string())
}

/// `bg.turnLabel{n: 游戏回合}`：`turn` 先折成游戏回合再填进去。
fn turn_label(turn: i64) -> UiText {
    UiText::with_vars("bg.turnLabel", [("n", n_text(game_round(turn)))])
}

/// 有限数才算（NaN / ±∞ 当缺省）。
fn finite(v: Option<f64>) -> Option<f64> {
    v.filter(|x| x.is_finite())
}

/// 血线坐标：保留一位小数（`js_round` 四舍五入后由 `js_number_to_string` 出最短数字串）。
fn js_round1(x: f64) -> String {
    js_number_to_string(js_round(x * 10.0) / 10.0)
}

/// 悬浮层的枚举翻译 `tEnum(prefix, raw)`：缺 raw 留空，字典里没有
/// `<prefix>.<raw>` 时原样写 raw。
fn enum_text(prefix: &str, raw: &str) -> UiText {
    if raw.is_empty() {
        return UiText::default();
    }
    UiText::key(format!("{prefix}.{raw}")).or_missing(UiText::raw(raw))
}

/// 一枚种族 chip（显示名 `race.<race>`）。
fn race_chip(race: &str, pinned: bool) -> BgRaceChipVM {
    BgRaceChipVM {
        race: race.to_string(),
        text: enum_text("race", race),
        pinned,
    }
}

/// 云统计切片的展示名：登记过的切片走文案键（字典里没有时写原值），其余原样。
fn cloud_slice_label(value: &str) -> UiText {
    let key = match value {
        "legend-diamond" => "slice.legend-diamond",
        "legend" => "slice.legend",
        "diamond" => "rank.diamond",
        "platinum" => "rank.platinum",
        "gold" => "rank.gold",
        "silver" => "rank.silver",
        "bronze" => "rank.bronze",
        "last-patch" => "slice.last-patch",
        "past-seven" => "slice.past-seven",
        "past-three" => "slice.past-three",
        "current-season" => "slice.current-season",
        "past-3" => "slice.past-3",
        "past-7" => "slice.past-7",
        "past-20" => "slice.past-20",
        "mmr-100" => "slice.mmr-100",
        other => return UiText::raw(other),
    };
    UiText::key(key).or_missing(UiText::raw(value))
}

/// `cloud.avgPlace{n: 两位小数}`。
fn avg_place_text(avg: f64) -> UiText {
    UiText::with_vars("cloud.avgPlace", [("n", UiText::raw(js_to_fixed(avg, 2)))])
}

/// `meta.sampleN{n}`。
fn sample_n(n: i64) -> UiText {
    UiText::with_vars("meta.sampleN", [("n", n_text(n))])
}

/// 云端场均之后的几项：前四（一位小数）/ 冠军（一位小数）只在有限数时出，样本量有就出。
fn cloud_detail_parts(top4: Option<f64>, top1: Option<f64>, n: Option<i64>) -> Vec<UiText> {
    let mut parts = Vec::new();
    if let Some(v) = finite(top4) {
        parts.push(UiText::with_vars(
            "cloud.top4",
            [("n", UiText::raw(js_to_fixed(v, 1)))],
        ));
    }
    if let Some(v) = finite(top1) {
        parts.push(UiText::with_vars(
            "cloud.top1",
            [("n", UiText::raw(js_to_fixed(v, 1)))],
        ));
    }
    if let Some(n) = n {
        parts.push(sample_n(n));
    }
    parts
}

/* ═════════════════════════ 置顶 ═════════════════════════ */

/// 战棋随从根 id：剥 `CORE_` / `VAN_` 前缀与金色 `_G` 后缀（不分大小写）；商店对三连、置顶比对用。
fn bg_base_minion_id(card_id: &str) -> &str {
    bg_pool_base_id(strip_set_prefix(card_id))
}

/// 置顶种族口径：去首尾空白、转大写，`MECHANICAL` 记成 `MECH`（同 `tribes::normalize_bg_race`）。
fn bg_pin_race(race: &str) -> String {
    let upper = js_trim(race).to_uppercase();
    if upper == "MECHANICAL" {
        "MECH".to_string()
    } else {
        upper
    }
}

/// 置顶比对键。
fn pin_key(kind: BgPinKind, id: &str) -> String {
    match kind {
        BgPinKind::Minion => bg_base_minion_id(js_trim(id)).to_string(),
        BgPinKind::Race => bg_pin_race(id),
        BgPinKind::Tier => js_trim(id)
            .parse::<i64>()
            .ok()
            .filter(|tier| (1..=BG_POOL_MAX_TIER).contains(tier))
            .map(|tier| tier.to_string())
            .unwrap_or_default(),
        BgPinKind::Mechanic => BG_POOL_MECHANICS
            .iter()
            .map(|(tag, _)| *tag)
            .find(|tag| tag.eq_ignore_ascii_case(js_trim(id)))
            .unwrap_or_default()
            .to_owned(),
    }
}

/// 翻转一项置顶：没有就追加（超上限丢最早的），有就去掉；键为空时原样交回。
fn bg_pins_toggle(pins: &BgPins, kind: BgPinKind, id: &str) -> BgPins {
    let key = pin_key(kind, id);
    if key.is_empty() {
        return pins.clone();
    }
    let mut next = pins.clone();
    let list = next.list_mut(kind);
    if list.iter().any(|x| pin_key(kind, x) == key) {
        list.retain(|x| pin_key(kind, x) != key);
    } else {
        list.push(key);
        if list.len() > BG_PINS_MAX {
            list.drain(..list.len() - BG_PINS_MAX);
        }
    }
    next
}

/// 生效的置顶：打开「记住」用设置里的（跨局），否则用宿主内存里的本局置顶。
fn bg_pins_effective(settings: &BgPanelSettings, session: &BgPins) -> BgPins {
    if settings.pins_remember {
        BgPins {
            minions: settings.pinned_minions.clone(),
            races: settings.pinned_races.clone(),
            tiers: settings.pinned_tiers.clone(),
            mechanics: settings.pinned_mechanics.clone(),
        }
    } else {
        session.clone()
    }
}

/// 这只随从本身被置顶（按根 id 比）。
fn bg_minion_pinned(card_id: &str, pins: &BgPins) -> bool {
    let key = pin_key(BgPinKind::Minion, card_id);
    !key.is_empty()
        && pins
            .minions
            .iter()
            .any(|x| pin_key(BgPinKind::Minion, x) == key)
}

/// 这个种族被置顶（按部落口径比；`ALL` 只匹配置顶了的 `ALL`）。
fn bg_race_pinned(race: &str, pins: &BgPins) -> bool {
    let key = bg_pin_race(race);
    !key.is_empty() && pins.races.iter().any(|x| bg_pin_race(x) == key)
}

/// 商店高亮：随从本身被置顶 → minion；它的种族被置顶（全部落随从 `ALL` 算任一种族）→ race；
/// 种族查不到（商店 VM 不带种族、池里也没有）时只看随从本身。
fn bg_shop_pin_mark(card_id: &str, races: Option<&[String]>, pins: &BgPins) -> Option<BgPinKind> {
    if card_id.is_empty() {
        return None;
    }
    if bg_minion_pinned(card_id, pins) {
        return Some(BgPinKind::Minion);
    }
    let races = races.filter(|r| !r.is_empty())?;
    if pins.races.is_empty() {
        return None;
    }
    let pinned: HashSet<String> = pins.races.iter().map(|r| bg_pin_race(r)).collect();
    races
        .iter()
        .any(|r| {
            let n = bg_pin_race(r);
            n == "ALL" || pinned.contains(&n)
        })
        .then_some(BgPinKind::Race)
}

/// 置顶 → 契约形状。
fn pins_vm(pins: &BgPins, remember: bool) -> BgPinsVM {
    BgPinsVM {
        minions: pins.minions.clone(),
        races: pins.races.clone(),
        tiers: pins.tiers.clone(),
        mechanics: pins.mechanics.clone(),
        remember,
    }
}

/// 此刻生效的置顶（契约形状）：帧里 `bgPanel.pins` 与 `bg-pin` 回包同一口径——打开「记住」用设置里的两份列表，否则用本局
/// 置顶（`bg_pins_effective`）。`bg-pin` 写完后在同一把设置串行闸下用它重读，回包即「提交时的快照」。
#[must_use]
pub fn bg_pins_vm(settings: &BgPanelSettings, session: &BgPins) -> BgPinsVM {
    pins_vm(
        &bg_pins_effective(settings, session),
        settings.pins_remember,
    )
}

/// `bg-pin` 一次的决策：本局置顶换成什么、设置写什么。宿主在设置串行闸下读到当前设置与本局置顶后调。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgPinPlan {
    /// 本局置顶换成这份；`None` = 不动
    pub session: Option<BgPins>,
    /// 写进设置的补丁（`bgPinsRemember` / `bgPinnedMinions` / `bgPinnedRaces`）；空 = 不写
    pub patch: Map<String, Value>,
    /// 决策预期的置顶（补丁全部写成时的生效值）。命令回包不用它：补丁可能被更晚到达的写按到达序剔除，宿主写完后
    /// 用 [`bg_pins_vm`] 重读提交时的快照
    pub pins: BgPinsVM,
}

/// `bg-pin` 的决策；入参缺字段回 `None`（命令回 `invalid`）。
///
/// - `toggle`：没开「记住」→ 只改本局置顶；开着 → 只写那一类的设置列表（`bgPinnedMinions` 或 `bgPinnedRaces`）；
///   翻转后与当前相同（键为空）时什么都不做；
/// - `remember`：打开 → 本局这份写进设置（`{bgPinsRemember: true, 两份列表}`）；关掉 → 当前这份留在本局、设置里的
///   两份清空（`{bgPinsRemember: false, [], []}`）；与当前状态相同时什么都不做（渲染层总是发「取反」，同值只会是
///   连点 / 两扇窗交错，照写会拿本局置顶冲掉记住的那份）。
#[must_use]
pub fn bg_pin_plan(
    req: &BgPinRequest,
    settings: &BgPanelSettings,
    session: &BgPins,
) -> Option<BgPinPlan> {
    let current = bg_pins_effective(settings, session);
    match req.op {
        BgPinOp::Toggle => {
            let kind = req.kind?;
            let next = bg_pins_toggle(&current, kind, req.id.as_deref()?);
            let pins = pins_vm(&next, settings.pins_remember);
            if next == current {
                return Some(BgPinPlan {
                    pins,
                    ..BgPinPlan::default()
                });
            }
            if !settings.pins_remember {
                return Some(BgPinPlan {
                    session: Some(next),
                    patch: Map::new(),
                    pins,
                });
            }
            let mut patch = Map::new();
            patch.insert(
                pin_setting(kind).to_string(),
                Value::from(next.list(kind).to_vec()),
            );
            Some(BgPinPlan {
                session: None,
                patch,
                pins,
            })
        }
        BgPinOp::Remember => {
            let on = req.on?;
            if on == settings.pins_remember {
                return Some(BgPinPlan {
                    pins: pins_vm(&current, on),
                    ..BgPinPlan::default()
                });
            }
            let mut patch = Map::new();
            patch.insert("bgPinsRemember".to_string(), Value::Bool(on));
            if on {
                // 打开：本局这份带进设置（跨局）
                for kind in PIN_KINDS {
                    patch.insert(
                        pin_setting(kind).to_string(),
                        Value::from(session.list(kind).to_vec()),
                    );
                }
                Some(BgPinPlan {
                    session: None,
                    patch,
                    pins: pins_vm(session, true),
                })
            } else {
                // 关掉：当前这份留在本局，设置里的清空（不再跨局）
                for kind in PIN_KINDS {
                    patch.insert(pin_setting(kind).to_string(), Value::Array(Vec::new()));
                }
                let pins = pins_vm(&current, false);
                Some(BgPinPlan {
                    session: Some(current),
                    patch,
                    pins,
                })
            }
        }
    }
}

/* ═════════════════════════ 头部 / 环境区 ═════════════════════════ */

/// 头部胶囊：回合由 `game.turn` 折成游戏回合（`> 0` 才出），酒馆取我方英雄等级，金币取 `bg.gold`。
/// 神祇胶囊需要 `deity_atk` 与 `deity_health` 都有值；各项按回合、酒馆、金币、神祇的优先级排列。
fn sub_chips(bg: &BgVM, turn: i64) -> Vec<BgSubChipVM> {
    let mut chips = Vec::new();
    if turn > 0 {
        chips.push(BgSubChipVM {
            kind: BgSubChipKind::Turn,
            text: turn_label(turn),
            prio: 1,
        });
    }
    let my_tier = bg
        .heroes
        .iter()
        .find(|h| h.is_mine.unwrap_or(false))
        .and_then(|h| h.tech_level);
    if let Some(tier) = my_tier {
        chips.push(BgSubChipVM {
            kind: BgSubChipKind::Tier,
            text: UiText::with_vars("bg.subTavern", [("n", n_text(tier))]),
            prio: 2,
        });
    }
    if let Some(gold) = bg.gold {
        chips.push(BgSubChipVM {
            kind: BgSubChipKind::Gold,
            text: UiText::with_vars("bg.gold", [("n", n_text(gold))]),
            prio: 3,
        });
    }
    if let (Some(atk), Some(health)) = (bg.deity_atk, bg.deity_health) {
        chips.push(BgSubChipVM {
            kind: BgSubChipKind::Deity,
            text: UiText::with_vars("bg.deity", [("atk", n_text(atk)), ("hp", n_text(health))]),
            prio: 4,
        });
    }
    chips
}

/// 金币胶囊的说明：金币 · 下回合额外 · 血宝石，有金币才有。
fn gold_tip(bg: &BgVM) -> Option<UiText> {
    let gold = bg.gold?;
    let mut parts = vec![UiText::with_vars("bg.gold", [("n", n_text(gold))])];
    if let Some(next) = bg.gold_next {
        parts.push(UiText::with_vars("bg.goldNext", [("n", n_text(next))]));
    }
    if bg.blood_gem_atk.is_some() || bg.blood_gem_health.is_some() {
        parts.push(UiText::with_vars(
            "bg.bloodGem",
            [
                ("atk", n_text(bg.blood_gem_atk.unwrap_or(0))),
                ("hp", n_text(bg.blood_gem_health.unwrap_or(0))),
            ],
        ));
    }
    Some(UiText::join(parts, " · "))
}

/// 部落条：权威 `availableRaces` 里的白名单部落优先，否则退回已见随从推导（标近似）；
/// 按名字排序（参与比较的只有大写 ASCII 部落名，码点序就是字母序）。
fn tribes_vm(available: Option<&[String]>, seen: Option<&[String]>) -> Option<BgTribesVM> {
    let whitelisted = |list: Option<&[String]>| -> Vec<String> {
        let mut out: Vec<String> = list
            .unwrap_or(&[])
            .iter()
            .filter(|r| BG_TRIBE_RACES.contains(&r.as_str()))
            .cloned()
            .collect();
        out.sort();
        out
    };
    let from_available = whitelisted(available);
    let (races, approx) = if from_available.is_empty() {
        (whitelisted(seen), true)
    } else {
        (from_available, false)
    };
    if races.is_empty() {
        return None;
    }
    Some(BgTribesVM {
        label: UiText::key(if approx { "bg.races" } else { "bg.tribes" }),
        tip: approx.then(|| UiText::key("bg.racesApprox")),
        approx,
        races: races.iter().map(|r| race_chip(r, false)).collect(),
    })
}

/// 商店这张是否补齐「差一张三连」（场 + 手已有一对，按根 id 比）。
fn bg_shop_completes_triple(shop_card_id: &str, near: Option<&[BgCardRefVM]>) -> bool {
    let Some(near) = near.filter(|n| !n.is_empty()) else {
        return false;
    };
    let want = bg_base_minion_id(shop_card_id);
    if want.is_empty() {
        return false;
    }
    near.iter()
        .any(|n| !n.card_id.is_empty() && bg_base_minion_id(&n.card_id) == want)
}

/// 商店的一张：补三连 / 置顶命中与提示。
fn shop_chip(
    card_id: &str,
    name: &str,
    want: bool,
    pin: Option<BgPinKind>,
    golden: bool,
    advice: [Option<&BgCardRefVM>; 2],
) -> BgShopChipVM {
    let mut tips = Vec::new();
    if want {
        tips.push(UiText::key("bg.shopTriple"));
    }
    if let Some(kind) = pin {
        tips.push(UiText::key(match kind {
            BgPinKind::Minion => "bg.pin.shopMinion",
            BgPinKind::Race => "bg.pin.shopRace",
            BgPinKind::Tier => "bg.pin.shopTier",
            BgPinKind::Mechanic => "bg.pin.shopMechanic",
        }));
    }
    if golden {
        tips.push(UiText::key("bg.pin.shopGolden"));
    }
    let suggested = advice.iter().any(Option::is_some);
    let [card, tribe] = advice;
    for source in card
        .into_iter()
        .chain(tribe.filter(|source| Some(*source) != card))
    {
        tips.push(UiText::with_vars(
            "bg.pin.shopSuggestedBy",
            [("name", UiText::raw(&source.name))],
        ));
    }
    BgShopChipVM {
        card_id: card_id.to_owned(),
        name: name.to_owned(),
        want,
        pin,
        golden: golden.then_some(true),
        suggested: suggested.then_some(true),
        tip: (!tips.is_empty()).then(|| UiText::join(tips, " · ")),
    }
}

type ShopCards<'a> = HashMap<&'a str, (i64, &'a BgPoolMinionVM)>;

/// Use the tavern pool for supplementary mechanic tags and normal versions.
fn shop_cards(pool: Option<&BgPoolVM>) -> ShopCards<'_> {
    pool.into_iter()
        .flat_map(|p| &p.tiers)
        .flat_map(|tier| {
            tier.minions
                .iter()
                .map(|card| (bg_base_minion_id(&card.card_id), (tier.tier, card)))
        })
        .collect()
}

fn tier_pinned(tier: i64, pins: &BgPins) -> bool {
    pins.tiers
        .iter()
        .any(|id| js_trim(id).parse::<i64>() == Ok(tier))
}

fn mechanic_pinned(mechanics: &[String], pins: &BgPins) -> bool {
    mechanics.iter().any(|tag| {
        pins.mechanics
            .iter()
            .any(|id| tag.eq_ignore_ascii_case(js_trim(id)))
    })
}

fn shop_highlight(
    card_id: Option<&str>,
    slot: Option<&BgShopSlotVM>,
    cards: &ShopCards<'_>,
    pins: &BgPins,
    allow_golden: bool,
) -> (Option<BgPinKind>, bool) {
    let base = slot
        .and_then(|slot| slot.normal_card_id.as_deref())
        .or(card_id);
    let pooled = base.and_then(|id| cards.get(bg_base_minion_id(id)));
    let races = pooled
        .map(|(_, card)| card.races.as_slice())
        .or_else(|| slot.map(|slot| slot.races.as_slice()));
    let pin = base
        .and_then(|id| bg_shop_pin_mark(id, races, pins))
        .or_else(|| {
            slot.and_then(|slot| slot.tier)
                .or_else(|| pooled.map(|(tier, _)| *tier))
                .filter(|tier| tier_pinned(*tier, pins))
                .map(|_| BgPinKind::Tier)
        })
        .or_else(|| {
            (slot.is_some_and(|slot| mechanic_pinned(&slot.mechanics, pins))
                || pooled.is_some_and(|(_, card)| mechanic_pinned(&card.mechanics, pins)))
            .then_some(BgPinKind::Mechanic)
        });
    let golden = allow_golden
        && base.is_some_and(|id| bg_base_minion_id(id) != "BG32_236")
        && shop_is_golden(card_id, slot);
    (pin, golden)
}

fn shop_is_golden(card_id: Option<&str>, slot: Option<&BgShopSlotVM>) -> bool {
    slot.is_some_and(|slot| slot.golden == Some(true))
        || card_id.is_some_and(crate::bg::session::is_golden_card_id)
}

fn allow_shop_golden(bg: &BgVM, enabled: bool) -> bool {
    enabled
        && bg
            .anomaly
            .as_ref()
            .is_none_or(|card| card.card_id != "BG27_Anomaly_801")
}

fn active_shop_advice<'a>(
    slot: Option<&'a BgShopSlotVM>,
    settings: &BgPanelSettings,
) -> [Option<&'a BgCardRefVM>; 2] {
    [
        slot.filter(|_| settings.suggest_cards)
            .and_then(|slot| slot.card_advice.as_ref()),
        slot.filter(|_| settings.suggest_tribes)
            .and_then(|slot| slot.tribe_advice.as_ref()),
    ]
}

/// 商店 chips（与 `bg.shop` 逐下标对齐）。
fn shop_chips(
    bg: &BgVM,
    cards: &ShopCards<'_>,
    pins: &BgPins,
    settings: &BgPanelSettings,
) -> Vec<BgShopChipVM> {
    let near = bg.triples_near.as_deref();
    let allow_golden = allow_shop_golden(bg, settings.highlight_golden);
    let mut slots: Vec<_> = bg.shop_slots.iter().flatten().collect();
    let mut chips: Vec<_> = bg
        .shop
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let slot = slots
                .iter()
                .position(|slot| slot.minion_card_id.as_deref() == Some(m.card_id.as_str()))
                .map(|position| slots.remove(position));
            let (pin, golden) = shop_highlight(Some(&m.card_id), slot, cards, pins, allow_golden);
            let want = !shop_is_golden(Some(&m.card_id), slot)
                && bg_shop_completes_triple(&m.card_id, near);
            shop_chip(
                &m.card_id,
                &m.name,
                want,
                pin,
                golden,
                active_shop_advice(slot, settings),
            )
        })
        .collect();
    // The minion summary may come from memory. Public spell entities still have their own advice.
    chips.extend(slots.into_iter().filter_map(|slot| {
        let spell = slot.spell.as_ref()?;
        let advice = active_shop_advice(Some(slot), settings);
        advice.iter().any(Option::is_some).then(|| {
            let (pin, golden) = shop_highlight(None, Some(slot), cards, pins, allow_golden);
            shop_chip(&spell.card_id, &spell.name, false, pin, golden, advice)
        })
    }));
    chips
}

fn shop_marks(
    bg: &BgVM,
    cards: &ShopCards<'_>,
    pins: &BgPins,
    settings: &BgPanelSettings,
) -> Option<Vec<BgShopMarkVM>> {
    let near = bg.triples_near.as_deref();
    let allow_golden = allow_shop_golden(bg, settings.highlight_golden);
    let marks: Vec<_> = bg
        .shop_slots
        .as_ref()?
        .iter()
        .map(|slot| {
            let card_id = slot.minion_card_id.as_deref();
            let (pin, golden) = shop_highlight(card_id, Some(slot), cards, pins, allow_golden);
            BgShopMarkVM {
                entity_id: slot.entity_id,
                pinned: pin.is_some() || golden,
                suggested: active_shop_advice(Some(slot), settings)
                    .iter()
                    .any(Option::is_some)
                    .then_some(true),
                triple: !shop_is_golden(card_id, Some(slot))
                    && slot
                        .normal_card_id
                        .as_deref()
                        .or(card_id)
                        .is_some_and(|id| bg_shop_completes_triple(id, near)),
            }
        })
        .collect();
    marks
        .iter()
        .any(|m| m.pinned || m.triple || m.suggested == Some(true))
        .then_some(marks)
}

/// 对手 MMR 一行：宿主只给昵称唯一匹配上的分数（[`crate::bg::leaderboard::lookup_opp_mmr`]），这里逐个列出。
fn opp_mmr_text(bg: &BgVM) -> Option<UiText> {
    let list = bg.opp_mmr.as_ref().filter(|l| !l.is_empty())?;
    let parts = list
        .iter()
        .map(|m| {
            UiText::with_vars(
                "bg.oppMmr",
                [
                    ("name", UiText::raw(m.name.as_str())),
                    ("n", n_text(m.rating)),
                ],
            )
        })
        .collect();
    Some(UiText::join(parts, " · "))
}

/// 环境区：异常 / 饰品 / 部落 / 三连 / 血线 / 商店 / MMR 任一有才出。
/// 金币不在这里（在头部胶囊）。
fn env_vm(
    bg: &BgVM,
    cards: &ShopCards<'_>,
    pins: &BgPins,
    settings: &BgPanelSettings,
) -> Option<BgEnvVM> {
    let non_empty = |list: Option<&Vec<BgCardRefVM>>| list.is_some_and(|l| !l.is_empty());
    let tribes = tribes_vm(bg.available_races.as_deref(), bg.seen_races.as_deref());
    let shop = shop_chips(bg, cards, pins, settings);
    let opp_mmr = opp_mmr_text(bg);
    let show = bg.anomaly.is_some()
        || non_empty(bg.my_trinkets.as_ref())
        || tribes.is_some()
        || non_empty(bg.triples_near.as_ref())
        || bg.hp_curve.as_ref().is_some_and(|c| !c.is_empty())
        || !shop.is_empty()
        || opp_mmr.is_some();
    show.then_some(BgEnvVM {
        tribes,
        shop,
        opp_mmr,
    })
}

/// 一条血线的 points：只收有值的点（对手缺省的回合跳过、线段直接连到下一个点）；
/// 只有一个点时画成贯穿画布的一小段横线（单点 polyline 不可见）。
fn hp_polyline_points(values: &[Option<i64>], max_hp: f64) -> String {
    let n = values.len();
    let pts: Vec<(String, String)> = values
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let v = (*v)?;
            let x = if n > 1 {
                (i as f64 / (n - 1) as f64) * HP_PLOT_W
            } else {
                HP_PLOT_W / 2.0
            };
            let y = HP_PLOT_PAD
                + (1.0 - (v as f64).max(0.0) / max_hp) * (HP_PLOT_H - 2.0 * HP_PLOT_PAD);
            Some((js_round1(x), js_round1(y)))
        })
        .collect();
    if let [(_, y)] = pts.as_slice() {
        // 单点：从 x=0 画到 x=HP_PLOT_W 的一段横线
        return format!("0,{y} 100,{y}");
    }
    pts.iter()
        .map(|(x, y)| format!("{x},{y}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// 生命曲线行：我方 / 对手两条折线 + 两项图例（带最新值）+ 最近 8 个回合的键值表。
fn hp_curve_vm(curve: &[BgHpCurvePointVM]) -> Option<BgHpCurveVM> {
    let last = curve.last()?;
    let max_hp = curve
        .iter()
        .map(|p| p.mine.max(p.opp.unwrap_or(0)))
        .fold(1, i64::max) as f64;
    let has_opp = curve.iter().any(|p| p.opp.is_some());
    let mine: Vec<Option<i64>> = curve.iter().map(|p| Some(p.mine)).collect();
    let opp: Vec<Option<i64>> = curve.iter().map(|p| p.opp).collect();
    let legend = |key: &str, value: i64| UiText::join(vec![UiText::key(key), n_text(value)], " ");
    let start = curve.len().saturating_sub(HP_TIP_ROWS);
    let rows = curve[start..]
        .iter()
        .map(|p| BgKvRowVM {
            key: turn_label(p.turn),
            value: UiText::raw(match p.opp {
                Some(o) => format!("{} / {o}", p.mine),
                None => p.mine.to_string(),
            }),
        })
        .collect();
    Some(BgHpCurveVM {
        mine_points: hp_polyline_points(&mine, max_hp),
        opp_points: has_opp.then(|| hp_polyline_points(&opp, max_hp)),
        mine_legend: legend("bg.myBoard", last.mine),
        opp_legend: curve
            .iter()
            .rev()
            .find_map(|p| p.opp)
            .map(|v| legend("bg.oppBoard", v)),
        tip: BgKvTipVM {
            title: UiText::key("bg.hpCurve"),
            rows,
        },
    })
}

/* ═════════════════════════ 候选 ═════════════════════════ */

/// 选人阶段的候选表：「场均 · 前四 · 冠军 · 样本」；云端没有场均时这一栏为空，只留英雄名。
fn hero_pick_rows(bg: &BgVM) -> Option<Vec<BgHeroPickRowVM>> {
    let picks = bg.hero_picks.as_ref().filter(|p| !p.is_empty())?;
    Some(
        picks
            .iter()
            .map(|p| BgHeroPickRowVM {
                hero_card_id: p.hero_card_id.clone(),
                name: p.name.clone(),
                stat: finite(p.avg_place).map_or_else(UiText::default, |avg| {
                    let mut bits = vec![avg_place_text(avg)];
                    bits.extend(cloud_detail_parts(p.top4_pct, p.top1_pct, p.cloud_n));
                    UiText::join(bits, " · ")
                }),
            })
            .collect(),
    )
}

/// 候选的云端一栏：云统计开着且 Firestone 有场均时才有（黑暗赠礼没有公开统计）。
#[derive(Debug, Clone, PartialEq, Eq)]
struct OfferCloudView {
    /// 平均名次，两位小数
    avg: String,
    /// 选取率百分比，整数
    pick: Option<String>,
    n: Option<i64>,
}

/// 候选的本机一栏：出现过或选过才有。
#[derive(Debug, Clone, PartialEq, Eq)]
struct OfferMineView {
    /// 选了它的局都没名次时缺省
    avg: Option<String>,
    pick: String,
    picked: i64,
    offered: i64,
}

fn offer_cloud_view(c: &BgOfferCandidateVM, cloud_on: bool) -> Option<OfferCloudView> {
    if !cloud_on {
        return None;
    }
    let avg = finite(c.cloud_avg_place)?;
    Some(OfferCloudView {
        avg: js_to_fixed(avg, 2),
        pick: finite(c.cloud_pick_pct).map(|p| js_to_fixed(p, 0)),
        n: c.cloud_n,
    })
}

fn offer_mine_view(c: &BgOfferCandidateVM) -> Option<OfferMineView> {
    let offered = c.my_offered.unwrap_or(0).max(0);
    let picked = c.my_picked.unwrap_or(0).max(0);
    if offered <= 0 && picked <= 0 {
        return None;
    }
    // 选中次数比出现次数多（手改过的战绩）按选中次数封顶，选取率不超过 100%
    let seen = offered.max(picked);
    Some(OfferMineView {
        avg: finite(c.my_avg_place).map(|a| js_to_fixed(a, 2)),
        pick: js_to_fixed(picked as f64 / seen as f64 * 100.0, 0),
        picked,
        offered: seen,
    })
}

/// `bg.offer.picks{picked, offered}`。
fn picks_text(picked: i64, offered: i64) -> UiText {
    UiText::with_vars(
        "bg.offer.picks",
        [("picked", n_text(picked)), ("offered", n_text(offered))],
    )
}

/// 云端一栏文案；没有数值时为空。
fn offer_cloud_text(view: Option<&OfferCloudView>) -> UiText {
    let Some(OfferCloudView { avg, pick, n }) = view else {
        return UiText::default();
    };
    let mut bits = vec![
        UiText::raw("Firestone"),
        UiText::with_vars("cloud.avgPlace", [("n", UiText::raw(avg.as_str()))]),
    ];
    if let Some(pick) = pick {
        bits.push(UiText::with_vars(
            "bg.offer.pickRate",
            [("n", UiText::raw(pick.as_str()))],
        ));
    }
    if let Some(n) = n {
        bits.push(sample_n(*n));
    }
    UiText::join(bits, " · ")
}

/// 本机一栏文案；没有数值时为空。
fn offer_mine_text(view: Option<&OfferMineView>) -> UiText {
    let Some(OfferMineView {
        avg,
        pick,
        picked,
        offered,
    }) = view
    else {
        return UiText::default();
    };
    let mut bits = vec![UiText::key("bg.offer.mine")];
    if let Some(avg) = avg {
        bits.push(UiText::with_vars(
            "cloud.avgPlace",
            [("n", UiText::raw(avg.as_str()))],
        ));
    }
    bits.push(UiText::with_vars(
        "bg.offer.pickRate",
        [("n", UiText::raw(pick.as_str()))],
    ));
    bits.push(picks_text(*picked, *offered));
    UiText::join(bits, " · ")
}

/// 候选的名字（黑暗赠礼接礼品名；礼品名缺省或是空串时只写名字）。
fn offer_label(c: &BgOfferCandidateVM, dark_gift: bool) -> UiText {
    let name = UiText::raw(c.name.as_str());
    let gift = c
        .gift_name
        .as_deref()
        .filter(|g| dark_gift && !g.is_empty());
    match gift {
        Some(gift) => UiText::join(vec![name, UiText::raw(gift)], " · "),
        None => name,
    }
}

/// 饰品 / 黑暗赠礼选择块：选择窗口关着（没有候选）时缺省；数据来源写进标题提示。
fn offer_vm(offer: Option<&BgOfferVM>, s: &BgPanelSettings) -> Option<BgOfferPanelVM> {
    let offer = offer.filter(|o| !o.candidates.is_empty())?;
    let dark_gift = offer.kind == BgOfferKind::DarkGift;
    let hint = if s.cloud_on {
        UiText::with_vars(
            "bg.offer.hint",
            [
                ("mmr", cloud_slice_label(&s.mmr_slice)),
                ("time", cloud_slice_label(&s.time_slice)),
            ],
        )
    } else {
        UiText::key("bg.offer.hintCloudOff")
    };
    let rows = offer
        .candidates
        .iter()
        .map(|c| BgOfferRowVM {
            card_id: c.card_id.clone(),
            label: offer_label(c, dark_gift),
            cloud: offer_cloud_text(offer_cloud_view(c, s.cloud_on).as_ref()),
            mine: offer_mine_text(offer_mine_view(c).as_ref()),
        })
        .collect();
    Some(BgOfferPanelVM {
        kind: offer.kind,
        title: UiText::key(if dark_gift {
            "bg.offer.darkGift"
        } else {
            "bg.offer.trinket"
        }),
        hint,
        rows,
    })
}

/* ═════════════════════════ 英雄列表 ═════════════════════════ */

/// 酒馆等级胶囊：最近一次升本的游戏回合 + 提示（标题 `bg.tier{n}`，升过本时带全部历史的键值表）。
fn hero_tier(level: i64, ups: Option<&[BgTierUpVM]>) -> BgHeroTierVM {
    let ups = ups.unwrap_or(&[]);
    BgHeroTierVM {
        last_up_round: ups.last().map(|u| game_round(u.turn)),
        tip: BgKvTipVM {
            title: UiText::with_vars("bg.tier", [("n", n_text(level))]),
            rows: ups
                .iter()
                .map(|u| BgKvRowVM {
                    key: UiText::raw(format!("T{}", u.tier)),
                    value: turn_label(u.turn),
                })
                .collect(),
        },
    }
}

/// Firestone 公开场均胶囊（top1 / top4 缺分布时是缺省：只在有限数时展示，杜绝 NaN% / 0% 误导）。
fn hero_cloud(h: &BgHeroVM, s: &BgPanelSettings) -> Option<BgHeroCloudVM> {
    let avg = finite(h.avg_place)?;
    let mut details = cloud_detail_parts(h.top4_pct, h.top1_pct, h.cloud_n);
    details.push(UiText::with_vars(
        "cloud.bgSlice",
        [
            ("source", UiText::raw("Firestone")),
            ("mmr", cloud_slice_label(&s.mmr_slice)),
            ("time", cloud_slice_label(&s.time_slice)),
        ],
    ));
    Some(BgHeroCloudVM {
        text: avg_place_text(avg),
        tip: UiText::join(details, " · "),
    })
}

/// 悬停展开的交手阵容：最新一次（lastBoard 优先）+ 交手 2 次以上时最近 3 次历史 + 交手次数。
fn hero_board(h: &BgHeroVM) -> Option<BgHeroBoardVM> {
    let has_last = h.last_board.as_ref().is_some_and(|b| !b.is_empty());
    let boards = h.boards.as_deref().filter(|b| !b.is_empty());
    if !has_last && boards.is_none() {
        return None;
    }
    // 回合倒序；同回合保持原顺序（稳定排序）
    let mut order: Vec<usize> = (0..boards.map_or(0, |b| b.len())).collect();
    if let Some(list) = boards {
        order.sort_by_key(|&i| std::cmp::Reverse(list[i].turn));
    }
    let index = |i: usize| i64::try_from(i).unwrap_or(i64::MAX);
    let recent = match boards {
        Some(list) if list.len() > 1 => order
            .iter()
            .take(RECENT_BOARDS)
            .map(|&i| BgRecentBoardVM {
                index: index(i),
                label: turn_label(list[i].turn),
            })
            .collect(),
        _ => Vec::new(),
    };
    let encounters = boards.map_or(1, |b| index(b.len()));
    Some(BgHeroBoardVM {
        latest: if has_last {
            None
        } else {
            order.first().map(|&i| index(i))
        },
        recent,
        encounters: UiText::with_vars("bg.encounters", [("n", n_text(encounters))]),
    })
}

/// 英雄列表一行。
fn hero_row(h: &BgHeroVM, top_cut: i64, s: &BgPanelSettings) -> BgHeroRowVM {
    BgHeroRowVM {
        hero_card_id: h.hero_card_id.clone(),
        place: h.place.map(|p| BgPlaceVM {
            tone: if p == 1 {
                BgPlaceTone::Top1
            } else if p <= top_cut {
                BgPlaceTone::Top4
            } else {
                BgPlaceTone::Bottom
            },
            tip: UiText::with_vars("matches.bgPlace", [("n", n_text(p))]),
        }),
        hp_text: if h.armor > 0 {
            format!("{}+{}", h.health, h.armor)
        } else {
            h.health.to_string()
        },
        hp_low: h.health.saturating_add(h.armor) < HP_LOW,
        tier: h
            .tech_level
            .map(|level| hero_tier(level, h.tier_ups.as_deref())),
        cloud: hero_cloud(h, s),
        trinkets: h.trinkets.as_ref().filter(|t| !t.is_empty()).map(|t| {
            t.iter()
                .map(|x| x.name.as_str())
                .collect::<Vec<_>>()
                .join(" · ")
        }),
        board: hero_board(h),
    }
}

/* ═════════════════════════ 上次战斗 / 今日战棋 ═════════════════════════ */

/// 「上次战斗」的一列：标题各段以 ` · ` 连接，盘面带回合（`> 0`）时再接回合标签。
fn combat_column(
    side: BgCombatSide,
    mut parts: Vec<UiText>,
    turn: Option<i64>,
) -> BgCombatColumnVM {
    if let Some(turn) = turn.filter(|t| *t > 0) {
        parts.push(turn_label(turn));
    }
    BgCombatColumnVM {
        side,
        title: UiText::join(parts, " · "),
    }
}

/// Duo 队友列标题：列名后接英雄名，没有英雄名只写列名。
fn teammate_title(key: &str, hero_name: Option<&str>) -> Vec<UiText> {
    std::iter::once(UiText::key(key))
        .chain(hero_name.filter(|n| !n.is_empty()).map(UiText::raw))
        .collect()
}

/// 「上次战斗」区块：我方与对手都没有盘面时缺省。
fn last_combat_vm(bg: &BgVM) -> Option<BgLastCombatVM> {
    let opp = pick_opp_combat_source(&bg.heroes);
    let mine = bg.my_combat_board.as_ref();
    if mine.is_none() && opp.is_none() {
        return None;
    }
    let duo = bg.duo_boards.as_ref();
    let mut columns = vec![combat_column(
        BgCombatSide::Mine,
        vec![UiText::key("bg.myBoard")],
        mine.map(|b| b.turn),
    )];
    if let Some(mate) = duo.and_then(|d| d.my_teammate.as_ref()) {
        columns.push(combat_column(
            BgCombatSide::MyTeammate,
            teammate_title("bg.myTeammateBoard", mate.hero_name.as_deref()),
            Some(mate.board.turn),
        ));
    }
    let opp_title = match opp {
        Some(p) => vec![
            UiText::key("bg.oppBoard"),
            UiText::raw(p.hero.name.as_str()),
        ],
        None => vec![UiText::key("bg.oppBoard")],
    };
    columns.push(combat_column(
        BgCombatSide::Opp,
        opp_title,
        opp.map(|p| p.turn),
    ));
    if let Some(mate) = duo.and_then(|d| d.opp_teammate.as_ref()) {
        columns.push(combat_column(
            BgCombatSide::OppTeammate,
            teammate_title("bg.oppTeammateBoard", mate.hero_name.as_deref()),
            Some(mate.board.turn),
        ));
    }
    Some(BgLastCombatVM {
        opp_board: opp.map(|p| BgBoardSnapVM {
            turn: p.turn,
            cards: p.cards.to_vec(),
        }),
        columns,
    })
}

/// 今日名次墙（下标 0 = 第 1 名的次数）→ `1×2 · 3×1`，只列出现过的名次；全 0 / 缺省回 `None`。
fn bg_places_summary(places: Option<&[i64]>) -> Option<String> {
    let parts: Vec<String> = places
        .unwrap_or(&[])
        .iter()
        .enumerate()
        .filter(|(_, n)| **n > 0)
        .map(|(i, n)| format!("{}×{n}", i + 1))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// 「今日战棋」一行：按桶取四项（有值才出）。名次分布固定读单人桶的
/// `bgPlaces`（Duo 桶也读这一份；Duo 名次要不要另记待拍板）。
fn session_line(session: &SessionRecapVM, game_type: Option<&str>) -> Option<BgSessionLineVM> {
    // 选桶与卡组面板「今日」胶囊、主窗状态页会话条同一份（P4：此前本模块另抄一份）
    let bucket = crate::deck_panel::session_bg_bucket(Some(session), game_type)?;
    let int = |n: Option<i64>| n.map(|n| n.to_string());
    let signed = |n: Option<i64>| {
        n.map(|n| {
            if n > 0 {
                format!("+{n}")
            } else {
                n.to_string()
            }
        })
    };
    let items: [(&str, Option<String>); 4] = match bucket {
        SessionBgBucket::Duo => [
            (
                "session.duoAvg",
                session.bg_duo_avg_place.map(js_number_to_string),
            ),
            ("session.duoTop1", int(session.bg_duo_top1)),
            ("session.duoTop2", int(session.bg_duo_top2)),
            ("session.duoRating", signed(session.bg_duo_rating_delta)),
        ],
        SessionBgBucket::Solo => [
            (
                "session.bgAvg",
                session.bg_avg_place.map(js_number_to_string),
            ),
            ("session.bgTop1", int(session.bg_top1)),
            ("session.bgTop4", int(session.bg_top4)),
            ("session.bgRating", signed(session.bg_rating_delta)),
        ],
    };
    let metrics: Vec<BgSessionMetricVM> = items
        .into_iter()
        .filter_map(|(key, value)| {
            value.map(|value| BgSessionMetricVM {
                label_key: key.to_string(),
                value,
            })
        })
        .collect();
    if metrics.is_empty() {
        return None;
    }
    let text = UiText::join(
        metrics
            .iter()
            .map(|m| {
                UiText::with_vars(m.label_key.as_str(), [("n", UiText::raw(m.value.as_str()))])
            })
            .collect(),
        " · ",
    );
    Some(BgSessionLineVM {
        bucket,
        text,
        metrics,
        places: bg_places_summary(session.bg_places.as_deref()),
    })
}

/* ═════════════════════════ 随从池 ═════════════════════════ */

/// 随从池的置顶 / 种族派生。
fn pool_vm(pool: &BgPoolVM, pins: &BgPins) -> BgPoolPanelVM {
    // 池里出现过的种族原名，按名字排序（种族名是大写 ASCII，码点序就是字母序）
    let mut races: BTreeSet<&str> = BTreeSet::new();
    // 根 id → (等级, 原 cardId)：同根 id 取池里第一次出现的那只
    let mut first_by_key: HashMap<&str, (i64, &str)> = HashMap::new();
    let mut pinned_rows = Vec::new();
    let mut pinned_minions = Vec::new();
    for tier in &pool.tiers {
        for m in &tier.minions {
            races.extend(m.races.iter().map(String::as_str));
            first_by_key
                .entry(bg_base_minion_id(&m.card_id))
                .or_insert((tier.tier, m.card_id.as_str()));
            let minion_pinned = bg_minion_pinned(&m.card_id, pins);
            if minion_pinned {
                pinned_minions.push(m.card_id.clone());
            }
            if minion_pinned
                || m.races.iter().any(|r| bg_race_pinned(r, pins))
                || tier_pinned(tier.tier, pins)
                || mechanic_pinned(&m.mechanics, pins)
            {
                pinned_rows.push(m.card_id.clone());
            }
        }
    }
    // 「已置顶」分组：按置顶顺序，同一根 id 只出一次，本局池里没有的跳过
    let mut listed: HashSet<String> = HashSet::new();
    let pinned = pins
        .minions
        .iter()
        .filter_map(|id| {
            let key = pin_key(BgPinKind::Minion, id);
            let &(tier, card_id) = first_by_key.get(key.as_str())?;
            listed.insert(key).then(|| BgPoolPinnedVM {
                tier,
                card_id: card_id.to_string(),
            })
        })
        .collect();
    BgPoolPanelVM {
        races: races
            .into_iter()
            .map(|r| race_chip(r, bg_race_pinned(r, pins)))
            .collect(),
        pinned,
        pinned_rows,
        pinned_minions,
    }
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
