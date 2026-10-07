//! 悬浮层构筑·卡组面板的宿主口径（WASM 批 4 O-01，台账 `ir2/raw/C.md` §1.1）：抽牌概率、「显示已抽」过滤与灰显、
//! 与对手面板的两向联动键、meta 胜率的多键回查与来源注记、牌库顶 / 底已知牌与手牌的标签、告警行、底栏「今日」
//! 与思考胶囊。
//!
//! 契约形状在 `hm_contract::deck_panel`（另有几处挂在 `CardVM` / `DeckVM` / `DeckKnownCardVM` / `OwnHandCardVM` 末尾），
//! 这里全量重导出并给出唯一入口 [`attach_deck_panel`]：宿主帧装配（`hm-app` 的 `compose_frame`）每帧调一次，金标
//! `tracker_vm` 以出厂设置、无 meta 调一次。TS 渲染层本波照旧自己算（发布仍是 TS 悬浮层），WASM 悬浮层读这里的结论。
//!
//! # TS → Rust 对照
//!
//! | TS | Rust |
//! | --- | --- |
//! | `shared/overlay/prob.ts` `nextDrawChance` / `drawWithinChance` / `formatDrawPct` / `drawOddsFor` / `DRAW_WITHIN_STEPS` | `next_draw_chance` / `draw_within_chance` / `format_draw_pct` / `draw_odds_vm` / `DRAW_WITHIN_STEPS` |
//! | `overlayConstructed/deck.ts` `deckRowPct`（`oddsOn = overlayDrawOdds && !modelTainted`）、`buildDeckBody` 主列表循环 | `decorate_deck`（`CardVM.drawOdds` / `.meta` / `.linked` / `.depleted`、`DeckVM.oddsColumn`） |
//! | `shared/overlay/panel.ts` `deckTrackerVisibleCards`（`overlayShowDrawn`） | `CardVM.hidden` |
//! | `overlayConstructed/deck.ts` `buildDeckSideboards` 的 `depleted: remaining === 0` | `decorate_deck` 备牌段 |
//! | `overlayConstructed/opp.ts` 导入卡组行的 `drawOddsFor(remaining, deckCount)` / `depleted`（`deckModelReliable`） | `decorate_opp` |
//! | `shared/overlay/panel.ts` `remainingDeckLinkKeys` | `remaining_deck_link_keys`（`DeckVM.linkKeys`） |
//! | `shared/overlay/panel.ts` `oppCreatedLinkKeys(Set)` / `cardLinkedToOpp(Set)` | `opp_created_link_keys` / `linked_to` |
//! | `overlayMath.ts` `metaOf` / `metaSourceOf`（`cardIdLookupKeys` 多键回查）、`overlayMetaNum` | `lookup_entry` / `card_meta` / `meta_num` |
//! | `overlayMath.ts` `metaSampleSuffix` / `constructedSliceSuffix` / `cloudSliceLabel` / `cloudFormatLabel` | `note_kind` / `cloud_source_text` / `constructed_slice_suffix` / `cloud_slice_label` / `cloud_format_label` |
//! | `shared/overlay/panel.ts` `DECK_KNOWN_SOURCE_I18N` / `deckKnownPositionLabel`、`deckKnown.ts` 的两个文案函数 | `decorate_known` |
//! | `shared/overlay/panel.ts` `ownHandSource` / `ownHandCostDelta` / `ownHandTurnLabel` / `gameRound` | `decorate_hand` |
//! | `overlayConstructed/deck.ts` `buildDeckAlerts` + `panel.ts` `ingestAlertKeys` / `pendingOverflowShouldShow` + `ui.ts` `ALERT_RANK` | `deck_alerts` |
//! | `shared/overlay/bg.ts` `bgSessionBucket` / `sessionPillFace`、`overlayHud.ts` `sessionPillText` / `sessionFootPill` | [`session_bg_bucket`] / `session_pill` |
//! | `overlayHud.ts` `thinkLineText` / `panel.ts` `thinkLineShouldShow` / `shared/format.ts` `formatMmSs` | `think_text` / `format_mm_ss` |
//!
//! 符文显隐（`deckRunesVisible`）不另设字段：`DeckVM.runes` 由 `Tracker::deck_vm` 只在某一系 > 0 时给出，「有即画」。
//!
//! # 仍留在渲染层的
//!
//! - 折叠态（`overlayFold` / 备牌每组的 `spare:<id>`）、区块顺序（`DECK_ORDER`）、副标题 chip 的宽度截断、整建 / 原位
//!   补丁的指纹——窗口里的会话记忆与 DOM 细节；
//! - 行内固定格式：`×n` / 污染时的 `≤n`（读 `DeckVM.modelTainted`）、概率悬停里 `overlay.drawNext` / `overlay.drawWithin`
//!   两个固定标签、胜率行的拼接次序（见 `CardMetaVM` 文档）、`.linked` 行的「卡组联动」前缀；
//! - 手牌行右端「现费←原费」（`costDelta` 有值时，数字取行上的 `cost` / `baseCost`）与键值表的版式。

pub use hm_contract::deck_panel::*;

use std::cmp::Ordering;
use std::collections::HashSet;

use serde_json::Value;

use crate::card_id::{card_id_lookup_keys, strip_set_prefix};
use crate::game_type::{is_arena_type, is_battlegrounds_duo};
use crate::types::{
    AppState, CardVM, CloudConstructedVM, CloudSource, CoinPlay, DeckKnownCardVM, DeckKnownSource,
    DeckPosition, DeckPositionNamed, DeckVM, GameVM, HsVM, MetaStatEntry, MetaStatSource,
    MetaStatSourceEntry, OppHandOrigin, OppVM, OwnHandCardVM, SessionBgBucket, SessionRecapVM,
    StatusTone, UiText, UiTextFormat, UnsupportedMode,
};

/// 悬停给出的累计档（`prob.ts` 的 `DRAW_WITHIN_STEPS`）：下一抽之外再看 2 / 3 抽内。
const DRAW_WITHIN_STEPS: [i64; 2] = [2, 3];

/// 卡组面板读的四项设置（TS 读 `state.settings.overlayDrawOdds` / `.overlayShowDrawn` / `.showSession` / `.showTimer`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeckPanelSettings {
    /// `overlayDrawOdds`：概率列（我方主列表 / 对手导入卡组行）
    pub draw_odds: bool,
    /// `overlayShowDrawn`：抽光的牌灰显留位；关 = 不进主列表
    pub show_drawn: bool,
    /// `showSession`：底栏「今日」胶囊
    pub show_session: bool,
    /// `showTimer`：底栏思考时间
    pub show_timer: bool,
}

impl DeckPanelSettings {
    /// 从设置的 JSON 形态取（宿主传下发给渲染层的那份脱敏设置分片——四项都不是密钥）。缺键 / 类型不符按 `false`
    ///（TS `!!st.overlayDrawOdds` 同口径）。
    #[must_use]
    pub fn from_settings_json(settings: &Value) -> Self {
        let flag = |key: &str| settings.get(key).and_then(Value::as_bool).unwrap_or(false);
        DeckPanelSettings {
            draw_odds: flag("overlayDrawOdds"),
            show_drawn: flag("overlayShowDrawn"),
            show_session: flag("showSession"),
            show_timer: flag("showTimer"),
        }
    }
}

/// meta 胜率与来源注记读的几片低频分片（原值：宿主数据面按版本号记忆化的 `Value`，不逐帧反序列化整张表）。
#[derive(Debug, Clone, Copy, Default)]
pub struct MetaTables<'a> {
    /// `AppState.metaStats`：卡 id → [`MetaStatEntry`] 的对象；没有数据时 `None` 或 `null`
    pub stats: Option<&'a Value>,
    /// `AppState.metaStatsSources`：卡 id → [`MetaStatSourceEntry`] 的对象
    pub sources: Option<&'a Value>,
    /// `AppState.metaStatsSample`
    pub sample: bool,
    /// `AppState.cloud`（取其中的 `constructed`，见 [`CloudConstructedVM`]）
    pub cloud: Option<&'a Value>,
}

/// 把卡组面板的宿主口径叠到本帧快照上：`deck`（逐行概率 / 胜率 / 联动 / 过滤 / 灰显、联动键、概率列、来源注记、
/// 牌库顶底已知牌与手牌的标签）、`opp`（导入卡组行的概率 / 灰显、牌库已知牌的标签）与 `deckPanel`（告警行、底栏胶囊）。
///
/// 读本帧已叠好的 `game` / `hs` / `deck` / `opp` / `session`；纯函数（不读时钟），同一帧重复调结果不变。
pub fn attach_deck_panel(state: &mut AppState, settings: DeckPanelSettings, meta: &MetaTables<'_>) {
    let opp_keys = opp_created_link_keys(&state.opp);
    let arena = is_arena_type(state.game.game_type.as_deref());
    if let Some(deck) = state.deck.as_mut() {
        decorate_deck(deck, settings, meta, arena, &opp_keys);
    }
    decorate_opp(&mut state.opp, settings);
    let game_type = state.game.game_type.as_deref();
    let panel = DeckPanelVM {
        alerts: deck_alerts(&state.game, &state.hs, state.deck.as_ref()),
        session: state
            .session
            .as_ref()
            .filter(|_| settings.show_session)
            .map(|s| session_pill(s, game_type)),
        think: think_text(&state.game, settings.show_timer),
    };
    state.deck_panel = Some(panel);
}

/// 今日会话该看哪个战棋桶（`shared/overlay/bg.ts` 的 `bgSessionBucket`，IR-B-06）：当前对局是 Duo 且今天有 Duo 局 →
/// Duo；否则有单人局看单人，只有 Duo 局看 Duo；两桶都空 → `None`。主窗状态页会话条（`hm-app::status_page`）同用这一份。
#[must_use]
pub fn session_bg_bucket(
    session: Option<&SessionRecapVM>,
    game_type: Option<&str>,
) -> Option<SessionBgBucket> {
    let session = session?;
    let solo = session.bg_games;
    let duo = session.bg_duo_games.unwrap_or(0);
    if duo > 0 && is_battlegrounds_duo(game_type) {
        return Some(SessionBgBucket::Duo);
    }
    if solo > 0 {
        return Some(SessionBgBucket::Solo);
    }
    (duo > 0).then_some(SessionBgBucket::Duo)
}

/* ───────────────────────── 我方卡组 ───────────────────────── */

fn decorate_deck(
    deck: &mut DeckVM,
    settings: DeckPanelSettings,
    meta: &MetaTables<'_>,
    arena: bool,
    opp_keys: &HashSet<String>,
) {
    let tainted = deck.model_tainted == Some(true);
    // 概率列：设置开着且模型没被污染（B2-16：逐张剩余只是上界时不拿错数冒充精度）
    let odds_on = settings.draw_odds && !tainted;
    let deck_left = deck.total_remaining;
    // 胜率行只在概率列开着时有出口（悬停挂在 pct 格上）：列关着时连云统计来源都不必解析
    let constructed = if odds_on {
        cloud_constructed(meta)
    } else {
        None
    };
    let mut notes = NotesUsed::default();
    for c in &mut deck.cards {
        let hidden = !settings.show_drawn && c.remaining <= 0;
        let shown = !hidden;
        c.hidden = hidden.then_some(true);
        c.depleted = (shown && !tainted && c.remaining == 0).then_some(true);
        c.linked = (c.remaining > 0 && linked_to(&c.card_id, opp_keys)).then_some(true);
        if shown && odds_on {
            c.draw_odds = draw_odds_vm(c.remaining, deck_left);
            c.meta = card_meta(&c.card_id, meta, arena, constructed.is_some());
        } else {
            c.draw_odds = None;
            c.meta = None;
        }
        if let Some(kind) = c.meta.as_ref().and_then(|m| m.note) {
            notes.mark(kind);
        }
    }
    // 备牌区：抽光即灰显（剩余跟主人走的模块也一样），不看污染
    for group in &mut deck.sideboards {
        for c in &mut group.cards {
            c.depleted = (c.remaining == 0).then_some(true);
        }
    }
    let keys = remaining_deck_link_keys(&deck.cards);
    deck.link_keys = (!keys.is_empty()).then_some(keys);
    deck.odds_column = odds_on.then_some(true);
    deck.meta_notes = notes.build(constructed.as_ref());
    for known in deck
        .top_known
        .iter_mut()
        .chain(deck.bottom_known.iter_mut())
    {
        decorate_known(known);
    }
    for card in deck.hand.iter_mut().flatten() {
        decorate_hand(card);
    }
}

/// 对手导入卡组行：概率只在模型可信时给（`deckModelReliable` 的定义就是「Σremaining 恰好等于对手牌库张数」——那正是
/// 超几何要的分母）；抽光的行在模型可信时灰显。牌库已知牌的标签与我方同一份。
fn decorate_opp(opp: &mut OppVM, settings: DeckPanelSettings) {
    let reliable = opp.deck_model_reliable;
    let odds_on = settings.draw_odds && reliable;
    let left = opp.deck_count;
    for c in &mut opp.deck {
        c.depleted = (reliable && c.remaining == 0).then_some(true);
        c.draw_odds = if odds_on {
            draw_odds_vm(c.remaining, left)
        } else {
            None
        };
    }
    for known in &mut opp.deck_known {
        decorate_known(known);
    }
}

/* ───────────────────────── 抽牌概率（prob.ts） ───────────────────────── */

/// 分母（牌库剩余张数）与分子（该牌剩余份数）夹到合法区间：份数比牌库还多（模型出偏差）时夹到牌库张数。
fn sane(copies: i64, deck_size: i64) -> (i64, i64) {
    let n = deck_size.max(0);
    let k = copies.max(0).min(n);
    (k, n)
}

/// 下一抽正好抽到这张牌的概率；牌库空或已抽光 → 0（不是 NaN）。
fn next_draw_chance(copies: i64, deck_size: i64) -> f64 {
    let (k, n) = sane(copies, deck_size);
    if n == 0 {
        0.0
    } else {
        k as f64 / n as f64
    }
}

/// 接下来 `draws` 抽里至少抽到一张的概率：`1 − ∏(N−k−i)/(N−i)`（超几何，连乘不溢出）。
fn draw_within_chance(copies: i64, deck_size: i64, draws: i64) -> f64 {
    let (k, n) = sane(copies, deck_size);
    let d = draws.max(0).min(n);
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

/// 概率 → 一位小数百分比（34px 的 pct 槽放得下「100.0%」）；夹在 0–100，非有限值给空串。
fn format_draw_pct(p: f64) -> String {
    if !p.is_finite() {
        return String::new();
    }
    format!("{}%", js_fixed1(p.clamp(0.0, 1.0) * 100.0))
}

/// 一行的概率组；已抽光 / 牌库空 → `None`（那一格留空，写 `0.0%` 会让人以为还有机会）。
fn draw_odds_vm(copies: i64, deck_size: i64) -> Option<DrawOddsVM> {
    let (k, n) = sane(copies, deck_size);
    if k == 0 || n == 0 {
        return None;
    }
    Some(DrawOddsVM {
        pct: format_draw_pct(next_draw_chance(k, n)),
        within: DRAW_WITHIN_STEPS
            .iter()
            .map(|&draws| DrawWithinVM {
                draws,
                pct: format_draw_pct(draw_within_chance(k, n, draws)),
            })
            .collect(),
    })
}

/// JS `x.toFixed(1)`：按双精度的精确十进制值取舍，恰好一半时取大（与 `hm-app::status_page::js_fixed1` 同算法）。
fn js_fixed1(x: f64) -> String {
    if !x.is_finite() {
        return if x.is_nan() {
            "NaN".to_string()
        } else if x > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    // 双精度的精确十进制展开：本用途的量级（< 2^53）60 位小数足够把全部有效位写出来
    let exact = format!("{:.60}", x.abs());
    let (int_part, frac) = exact.split_once('.').unwrap_or((exact.as_str(), ""));
    let mut digits = frac.chars().map(|c| c.to_digit(10).unwrap_or(0));
    let first = digits.next().unwrap_or(0);
    let second = digits.next().unwrap_or(0);
    let mut tenths = int_part.parse::<u128>().unwrap_or(0) * 10 + u128::from(first);
    if second >= 5 {
        tenths += 1;
    }
    let text = format!("{}.{}", tenths / 10, tenths % 10);
    if x < 0.0 {
        format!("-{text}")
    } else {
        text
    }
}

/* ───────────────────────── 联动键 ───────────────────────── */

/// 我方剩余牌库 → 对手面板手牌高亮用的联动键（TS `remainingDeckLinkKeys`）：还有剩余的牌剥前缀、去空、保序去重。
fn remaining_deck_link_keys(cards: &[CardVM]) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut keys = Vec::new();
    for c in cards.iter().filter(|c| c.remaining > 0) {
        let key = strip_set_prefix(&c.card_id);
        if !key.is_empty() && seen.insert(key) {
            keys.push(key.to_string());
        }
    }
    keys
}

/// 对手生成 / 衍生物的可能牌 → 我方主列表的联动键（TS `oppCreatedLinkKeys`）：对手手牌里生成的（或带创建者 / 可能牌的）
/// 与召唤区每一条，取本体、创建者与可能牌的 id，剥前缀。
fn opp_created_link_keys(opp: &OppVM) -> HashSet<String> {
    let mut keys = HashSet::new();
    let mut add = |id: Option<&str>| {
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            keys.insert(strip_set_prefix(id).to_string());
        }
    };
    for h in &opp.hand {
        let created = h.origin == OppHandOrigin::Created;
        let has_creator = h
            .creator_card_id
            .as_deref()
            .is_some_and(|id| !id.is_empty());
        let has_possible = h.possible_cards.as_ref().is_some_and(|p| !p.is_empty());
        if !created && !has_creator && !has_possible {
            continue;
        }
        add(h.card_id.as_deref());
        add(h.creator_card_id.as_deref());
        for p in h.possible_cards.iter().flatten() {
            add(Some(p.card_id.as_str()));
        }
    }
    for s in &opp.summoned {
        add(Some(s.card_id.as_str()));
        add(s.creator_card_id.as_deref());
        for p in s.possible_cards.iter().flatten() {
            add(Some(p.card_id.as_str()));
        }
    }
    keys
}

/// TS `cardLinkedToOppSet`：剥前缀后的 id 非空且在联动键里。
fn linked_to(card_id: &str, keys: &HashSet<String>) -> bool {
    let key = strip_set_prefix(card_id);
    !key.is_empty() && keys.contains(key)
}

/* ───────────────────────── meta 胜率 ───────────────────────── */

/// 本帧胜率行引用到的来源注记种类。
#[derive(Debug, Default)]
struct NotesUsed {
    sample: bool,
    cloud: bool,
    cloud_unsliced: bool,
}

impl NotesUsed {
    fn mark(&mut self, kind: MetaNoteKind) {
        match kind {
            MetaNoteKind::Sample => self.sample = true,
            MetaNoteKind::Cloud => self.cloud = true,
            MetaNoteKind::CloudUnsliced => self.cloud_unsliced = true,
        }
    }

    /// 只给被引用的那几条；一条都没引用时整段缺省。云统计两条只在有构筑摘要时会被引用（[`note_kind`]）。
    fn build(&self, constructed: Option<&CloudConstructedVM>) -> Option<MetaNotesVM> {
        if !(self.sample || self.cloud || self.cloud_unsliced) {
            return None;
        }
        let cloud_text = |used: bool, sliced: bool| {
            constructed
                .filter(|_| used)
                .map(|src| cloud_source_text(src, sliced))
        };
        Some(MetaNotesVM {
            sample: self.sample.then(|| UiText::key("meta.sampleTag")),
            cloud: cloud_text(self.cloud, true),
            cloud_unsliced: cloud_text(self.cloud_unsliced, false),
        })
    }
}

/// 本帧构筑云统计摘要（`AppState.cloud.constructed`）；云统计关着 / 没有构筑段时 `None`。
fn cloud_constructed(meta: &MetaTables<'_>) -> Option<CloudConstructedVM> {
    let constructed = meta.cloud?.get("constructed")?;
    if constructed.is_null() {
        return None;
    }
    serde_json::from_value(constructed.clone()).ok()
}

/// TS `metaOf` / `metaSourceOf` 的多键回查：按 `cardIdLookupKeys` 的顺序取第一个在表里的键。`metaSourceOf` 遇到
/// 空值会接着找下一个键（`if (sources)`），`metaOf` 不会（`Object.hasOwn` 命中即返回）——由 `skip_null` 区分。
fn lookup_entry<'v>(table: Option<&'v Value>, card_id: &str, skip_null: bool) -> Option<&'v Value> {
    let map = table?.as_object()?;
    card_id_lookup_keys(card_id).iter().find_map(|key| {
        map.get(key.as_str())
            .filter(|v| !(skip_null && v.is_null()))
    })
}

/// 一行的胜率（TS `deckRowPct` 的胜率段）：有胜率写 `meta.wr`（样本不可信挂「样本少」、带来源注记与样本数）；竞技场对局里
/// 宿主清掉了胜率并标样本不可信时写「胜率 —（竞技场样本不足）」，不挂构筑注记；其余不给。
fn card_meta(
    card_id: &str,
    meta: &MetaTables<'_>,
    arena: bool,
    cloud_present: bool,
) -> Option<CardMetaVM> {
    let entry: MetaStatEntry =
        serde_json::from_value(lookup_entry(meta.stats, card_id, false)?.clone()).ok()?;
    // TS `meta.wrN ? … : ''`：0 不写
    let sample_n = entry.wr_n.filter(|n| *n != 0);
    if let Some(wr) = entry.wr {
        let head = UiText::with_vars("meta.wr", [("wr", UiText::raw(meta_num(wr)))]);
        let line = if entry.wr_reliable == Some(false) {
            UiText::join(vec![head, UiText::key("state.lowSample")], " · ")
        } else {
            head
        };
        let source = lookup_entry(meta.sources, card_id, true)
            .and_then(|v| serde_json::from_value::<MetaStatSourceEntry>(v.clone()).ok())
            .and_then(|s| s.wr);
        return Some(CardMetaVM {
            line,
            note: note_kind(source, entry.wr_sliced, meta.sample, cloud_present),
            sample_n,
        });
    }
    if entry.wr_reliable == Some(false) && arena {
        return Some(CardMetaVM {
            line: UiText::key("meta.wrArenaLowSample"),
            note: None,
            sample_n,
        });
    }
    None
}

/// TS `metaSampleSuffix` 的分支：来源标着示例（或来源缺省而整表是示例数据）→ 示例注记；来源是云统计且有构筑摘要 →
/// 云统计来源句（胜率从非切片的原型总表补回时不带切片）；其余不挂。
fn note_kind(
    source: Option<MetaStatSource>,
    sliced: Option<bool>,
    sample: bool,
    cloud_present: bool,
) -> Option<MetaNoteKind> {
    if source == Some(MetaStatSource::Sample) || (source.is_none() && sample) {
        return Some(MetaNoteKind::Sample);
    }
    if source != Some(MetaStatSource::Cloud) || !cloud_present {
        return None;
    }
    Some(if sliced == Some(false) {
        MetaNoteKind::CloudUnsliced
    } else {
        MetaNoteKind::Cloud
    })
}

/// TS `overlayMetaNum`：整数原样，否则四舍五入到一位小数（JS `String(n)` 的最短写法）。
fn meta_num(n: f64) -> String {
    format!("{}", (n * 10.0).round() / 10.0)
}

/// 云统计来源句（TS `metaSampleSuffix` 的云统计段）：命中单一原型且不是聚合表时说原型与命中张数，否则说切片。
fn cloud_source_text(src: &CloudConstructedVM, sliced: bool) -> UiText {
    let updated = match src.updated_at {
        Some(ts) if ts != 0 => UiText::localized(UiTextFormat::LocalTime, ts as f64),
        _ => UiText::key("meta.sourceTimeUnknown"),
    };
    let fetched = match src.fetched_at {
        Some(ts) if ts != 0 => UiText::localized(UiTextFormat::LocalTime, ts as f64),
        _ => UiText::raw("—"),
    };
    let slice = if sliced {
        constructed_slice_suffix(src)
    } else {
        UiText::raw("")
    };
    let source = UiText::raw(match src.source {
        CloudSource::Firestone => "Firestone",
    });
    let format = cloud_format_label(&src.format);
    let rank = cloud_slice_label(&src.rank);
    let time = cloud_slice_label(&src.time);
    match src.archetype_name.as_deref().filter(|n| !n.is_empty()) {
        Some(archetype) if !src.aggregate => {
            let matched = src.matched_cards.unwrap_or(0);
            UiText::plural(
                "meta.cloudSourceArchetype",
                matched,
                [
                    ("source", source),
                    ("archetype", UiText::raw(archetype)),
                    ("matched", num(matched)),
                    ("slice", slice),
                    ("format", format),
                    ("rank", rank),
                    ("time", time),
                    ("updated", updated),
                    ("fetched", fetched),
                ],
            )
        }
        _ => UiText::with_vars(
            "meta.cloudSource",
            [
                ("source", source),
                ("slice", slice),
                ("format", format),
                ("rank", rank),
                ("time", time),
                ("updated", updated),
                ("fetched", fetched),
            ],
        ),
    }
}

/// TS `constructedSliceSuffix`：实际用上的先后手 / 对阵职业切片，各段以 ` · ` 起头连接；没有切片时空串。
fn constructed_slice_suffix(src: &CloudConstructedVM) -> UiText {
    let mut bits = vec![UiText::raw("")];
    match src.coin_play {
        Some(CoinPlay::Play) => bits.push(UiText::key("meta.cloudSlicePlay")),
        Some(CoinPlay::Coin) => bits.push(UiText::key("meta.cloudSliceCoin")),
        None => {}
    }
    if let Some(class) = src.opponent_class.as_deref().filter(|c| !c.is_empty()) {
        let klass: String = class
            .chars()
            .filter(char::is_ascii_alphabetic)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        bits.push(UiText::with_vars(
            "meta.cloudSliceVs",
            [("class", UiText::key(format!("class.{klass}")))],
        ));
    }
    if bits.len() == 1 {
        return UiText::raw("");
    }
    // 首段空串：连接后即「 · 先手 · vs 法师」
    UiText::join(bits, " · ")
}

/// TS `cloudFormatLabel`：构筑格式 slug → 与主窗同一组 `ft.*`；表外原样，空值空串。
fn cloud_format_label(value: &str) -> UiText {
    let key = match value {
        "" => return UiText::raw(""),
        "standard" => "ft.FT_STANDARD",
        "wild" => "ft.FT_WILD",
        "classic" => "ft.FT_CLASSIC",
        "twist" => "ft.FT_TWIST",
        other => return UiText::raw(other),
    };
    UiText::key(key).or_missing(UiText::raw(value))
}

/// TS `cloudSliceLabel`（`CLOUD_SLICE_I18N`，IR-G1c-03）：段位 / 时间窗 / 战棋分段切片 → 文案键；表外原样，空值空串。
fn cloud_slice_label(value: &str) -> UiText {
    let key = match value {
        "" => return UiText::raw(""),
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

/* ───────────────────────── 牌库已知牌 / 手牌 ───────────────────────── */

/// 牌库已知牌的两段文案（TS `deckKnownSourceText` / `deckKnownPositionText`）：来源恒给，位置可知时给。
fn decorate_known(card: &mut DeckKnownCardVM) {
    let source = match card.source {
        DeckKnownSource::Reveal => "overlay.deckKnown.reveal",
        DeckKnownSource::Joust => "overlay.deckKnown.joust",
        DeckKnownSource::Copied => "overlay.deckKnown.copied",
        DeckKnownSource::ShuffledByMe => "overlay.deckKnown.shuffledByMe",
        DeckKnownSource::Dredge => "overlay.deckKnown.dredge",
    };
    card.source_text = Some(UiText::key(source));
    card.position_text = card.position.map(|position| match position {
        DeckPosition::Named(DeckPositionNamed::Top) => UiText::key("overlay.deckPosTop"),
        DeckPosition::Named(DeckPositionNamed::Bottom) => UiText::key("overlay.deckPosBottom"),
        DeckPosition::Index(n) => UiText::with_vars("overlay.deckPosNth", [("n", num(n))]),
    });
}

/// 我方手牌一张的来源档 / 费用档 / 入手回合文案（TS `ownHandSource` / `ownHandCostDelta` / `ownHandTurnLabel`）。
fn decorate_hand(card: &mut OwnHandCardVM) {
    card.source_kind = Some(own_hand_source(card));
    card.cost_delta = cost_delta(card.cost, card.base_cost);
    card.turn_label = card.turn.map(|turn| {
        if turn <= 0 {
            UiText::key("overlay.oppHandStart")
        } else {
            UiText::with_vars("overlay.turn", [("n", num(game_round(turn)))])
        }
    });
}

/// 「从对手那儿偷来的」比「是谁生成的」更强；`gained` 是两者都不成立时的兜底档。
fn own_hand_source(card: &OwnHandCardVM) -> OwnHandSourceKind {
    let filled = |s: Option<&str>| s.is_some_and(|v| !v.is_empty());
    if card.stolen == Some(true) {
        OwnHandSourceKind::Stolen
    } else if filled(card.creator_card_id.as_deref()) || filled(card.creator_name.as_deref()) {
        OwnHandSourceKind::Created
    } else if card.gained == Some(true) {
        OwnHandSourceKind::Gained
    } else {
        OwnHandSourceKind::Drawn
    }
}

/// 没给卡库费用或与当前费用相同 → 无档。
fn cost_delta(cost: i64, base_cost: Option<i64>) -> Option<HandCostDelta> {
    match cost.cmp(&base_cost?) {
        Ordering::Less => Some(HandCostDelta::Down),
        Ordering::Greater => Some(HandCostDelta::Up),
        Ordering::Equal => None,
    }
}

/// TS `gameRound`：日志 TURN 是双方各计一步，界面的「回合 N」是双方各走一次，除 2 上取整。
fn game_round(turn: i64) -> i64 {
    (turn + 1).div_euclid(2)
}

/* ───────────────────────── 告警行 / 底栏 ───────────────────────── */

/// 卡组面板告警行（TS `buildDeckAlerts`）：不支持的模式 → 整局视图三条（本地玩家未解析 / 追赶丢事件 / 日志摄入异常，
/// `ingestAlertKeys` 同序）→ 打出序列截断 → 牌库模型污染；再按紧要程度稳定排序（TS `renderAlertLine` 的 `ALERT_RANK`）。
fn deck_alerts(game: &GameVM, hs: &HsVM, deck: Option<&DeckVM>) -> Vec<PanelAlertVM> {
    let alert = |tone: StatusTone, key: &str| PanelAlertVM {
        tone,
        text: UiText::key(key),
    };
    let mut alerts = Vec::new();
    if let Some(mode) = game.unsupported_mode {
        let key = match mode {
            UnsupportedMode::Mercenaries => "overlay.unsupported.mercenaries",
        };
        alerts.push(alert(StatusTone::Unknown, key));
    }
    if game.local_unresolved == Some(true) {
        alerts.push(alert(StatusTone::Err, "overlay.localUnresolved"));
    }
    if game.in_game && game.pending_overflow == Some(true) {
        alerts.push(alert(StatusTone::Warn, "overlay.pendingOverflow"));
    }
    if hs
        .log_ingest_error
        .as_deref()
        .is_some_and(|e| !e.is_empty())
    {
        alerts.push(alert(StatusTone::Err, "overlay.logIngest"));
    }
    if game.in_game && game.play_timeline_truncated == Some(true) {
        alerts.push(alert(StatusTone::Unknown, "overlay.playTimelineTruncated"));
    }
    if deck.and_then(|d| d.model_tainted) == Some(true) {
        alerts.push(alert(StatusTone::Unknown, "overlay.deckModelTainted"));
    }
    alerts.sort_by_key(|a| std::cmp::Reverse(alert_rank(a.tone)));
    alerts
}

/// TS `ui.ts` 的 `ALERT_RANK`（数字越大越紧要；`sample` 档状态色里没有，卡组面板也不出）。
fn alert_rank(tone: StatusTone) -> u8 {
    match tone {
        StatusTone::Err => 6,
        StatusTone::Warn => 5,
        StatusTone::Unknown => 4,
        StatusTone::Info => 2,
        StatusTone::Ok => 1,
    }
}

/// 底栏「今日」胶囊：面文案 + 悬停键值表。
fn session_pill(session: &SessionRecapVM, game_type: Option<&str>) -> SessionPillVM {
    SessionPillVM {
        face: session_face(session, game_type),
        rows: session_rows(session, game_type),
    }
}

/// TS `sessionPillFace` + `sessionPillText`：今日有非战棋局（或一局没打）写 W-L；当天只打了战棋写该桶的场均名次 +
/// 前四率（Duo 前二率），缺数写「—」。
fn session_face(s: &SessionRecapVM, game_type: Option<&str>) -> UiText {
    let decided = s.wins + s.losses + s.tied;
    let bucket = if decided > 0 {
        None
    } else {
        session_bg_bucket(Some(s), game_type)
    };
    let Some(bucket) = bucket else {
        return UiText::with_vars("session.today", [("w", num(s.wins)), ("l", num(s.losses))]);
    };
    let duo = bucket == SessionBgBucket::Duo;
    let (games, top, avg) = if duo {
        (
            s.bg_duo_games.unwrap_or(0),
            s.bg_duo_top2,
            s.bg_duo_avg_place,
        )
    } else {
        (s.bg_games, s.bg_top4, s.bg_avg_place)
    };
    let avg = avg.map_or_else(|| "—".to_string(), js_fixed1);
    let rate = top.filter(|_| games > 0).map_or_else(
        || "—".to_string(),
        |top| format!("{}%", rate_pct(top, games)),
    );
    UiText::with_vars(
        if duo {
            "session.todayDuo"
        } else {
            "session.todayBg"
        },
        [("avg", UiText::raw(avg)), ("rate", UiText::raw(rate))],
    )
}

/// 一个战棋桶在键值表里的五个键（场均 / 第一 / 前四或前二 / 前四率或前二率 / 段位差）。
#[derive(Debug, Clone, Copy)]
struct BucketKeys {
    avg: &'static str,
    top1: &'static str,
    top_n: &'static str,
    rate: &'static str,
    rating: &'static str,
}

const SOLO_KEYS: BucketKeys = BucketKeys {
    avg: "session.bgAvg",
    top1: "session.bgTop1",
    top_n: "session.bgTop4",
    rate: "session.metric.bgTop4",
    rating: "session.bgRating",
};

const DUO_KEYS: BucketKeys = BucketKeys {
    avg: "session.duoAvg",
    top1: "session.duoTop1",
    top_n: "session.duoTop2",
    rate: "session.metric.duoTop2",
    rating: "session.duoRating",
};

/// TS `sessionFootPill` 的键值表：按 `bgSessionBucket` 选单人 / Duo 桶，场均 / 第一 / 前四（前二）各一行，有局数时补
/// 前四率（前二率）与样本局数，段位差带正号。
fn session_rows(s: &SessionRecapVM, game_type: Option<&str>) -> Vec<SessionPillRowVM> {
    let duo = session_bg_bucket(Some(s), game_type) == Some(SessionBgBucket::Duo);
    let (keys, games, avg, top1, top_n, rating) = if duo {
        (
            DUO_KEYS,
            s.bg_duo_games.unwrap_or(0),
            s.bg_duo_avg_place,
            s.bg_duo_top1,
            s.bg_duo_top2,
            s.bg_duo_rating_delta,
        )
    } else {
        (
            SOLO_KEYS,
            s.bg_games,
            s.bg_avg_place,
            s.bg_top1,
            s.bg_top4,
            s.bg_rating_delta,
        )
    };
    let row = |label_key: &str, template: bool, value: String| SessionPillRowVM {
        label_key: label_key.to_string(),
        label_template: template.then_some(true),
        value,
    };
    let mut rows = Vec::new();
    if let Some(avg) = avg {
        rows.push(row(keys.avg, true, avg.to_string()));
    }
    if let Some(top1) = top1 {
        rows.push(row(keys.top1, true, top1.to_string()));
    }
    if let Some(top_n) = top_n {
        rows.push(row(keys.top_n, true, top_n.to_string()));
        if games > 0 {
            rows.push(row(
                keys.rate,
                false,
                format!("{}%", rate_pct(top_n, games)),
            ));
        }
    }
    if let Some(delta) = rating {
        let sign = if delta > 0 { "+" } else { "" };
        rows.push(row(keys.rating, true, format!("{sign}{delta}")));
    }
    if games > 0 {
        rows.push(row("matches.bgGames", false, games.to_string()));
    }
    rows
}

/// `Math.round(n / games * 100)`（非负，四舍五入与 JS 一致）。
fn rate_pct(n: i64, games: i64) -> i64 {
    ((n as f64 / games as f64) * 100.0).round() as i64
}

/// 底栏思考时间（TS `thinkLineText`）：开了计时、有对局或结算、且不是「局外双 0」。
fn think_text(game: &GameVM, show_timer: bool) -> Option<UiText> {
    if !show_timer {
        return None;
    }
    let has_result = game.result.as_deref().is_some_and(|r| !r.is_empty());
    if !game.in_game && !has_result {
        return None;
    }
    if game.my_think_sec == 0.0 && game.opp_think_sec == 0.0 && !game.in_game {
        return None;
    }
    Some(UiText::with_vars(
        "counter.think",
        [
            ("my", UiText::raw(format_mm_ss(game.my_think_sec))),
            ("opp", UiText::raw(format_mm_ss(game.opp_think_sec))),
        ],
    ))
}

/// TS `formatMmSs`：`m:ss`，满小时 `h:mm:ss`；负数按 0。
fn format_mm_ss(total_sec: f64) -> String {
    let sec = total_sec.floor().max(0.0) as i64;
    let (h, m, s) = (sec / 3600, (sec % 3600) / 60, sec % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// 计数变量（宿主已定稿的整数，原样插值）。
fn num(n: i64) -> UiText {
    UiText::raw(n.to_string())
}
