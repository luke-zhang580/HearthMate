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
//! | `overlayConstructed/opp.ts` 导入卡组行的 `drawOddsFor(remaining, deckCount)` / `depleted`（`deckModelReliable`）、推测行的 `formatDrawPct(g.prob)`（`inferred && !seen`） | `decorate_opp`（`CardVM.drawOdds` / `.depleted`、`OppGuessCardVM.probPct`） |
//! | `shared/overlay/panel.ts` `remainingDeckLinkKeys` | `remaining_deck_link_keys`（`DeckVM.linkKeys`） |
//! | `shared/overlay/panel.ts` `oppCreatedLinkKeys(Set)` / `cardLinkedToOpp(Set)` | `opp_created_link_keys` / `linked_to` |
//! | `overlayMath.ts` `metaOf` / `metaSourceOf`（`cardIdLookupKeys` 多键回查）、`overlayMetaNum` | `lookup_entry` / `card_meta` / `meta_num` |
//! | `overlayMath.ts` `metaSampleSuffix` / `constructedSliceSuffix` / `cloudSliceLabel` / `cloudFormatLabel` | `note_kind` / `cloud_source_text` / `constructed_slice_suffix` / `cloud_slice_label` / `cloud_format_label` |
//! | `shared/overlay/panel.ts` `DECK_KNOWN_SOURCE_I18N` / `deckKnownPositionLabel`、`deckKnown.ts` 的两个文案函数 | `decorate_known` |
//! | `shared/overlay/panel.ts` `ownHandSource` / `ownHandCostDelta` / `ownHandTurnLabel` / `gameRound` | `decorate_hand` |
//! | `overlayConstructed/deck.ts` `buildDeckAlerts` + `panel.ts` `ingestAlertKeys` / `pendingOverflowShouldShow` + `ui.ts` `ALERT_RANK` | `deck_alerts` |
//! | `shared/overlay/bg.ts` `bgSessionBucket` / `sessionPillFace`、`overlayHud.ts` `sessionPillText` / `sessionFootPill` | [`session_bg_bucket`] / `session_pill` |
//! | `overlayHud.ts` `thinkLineText` / `panel.ts` `thinkLineShouldShow` / `shared/format.ts` `formatMmSs` | `think_text` / `format_mm_ss` |
//! | `overlayConstructed/deck.ts` `renderTurnLine` 的回合档 + `panel.ts` `turnLineMode`（r14） | `turn_no`（`DeckPanelVM.turnNo`） |
//! | `overlayConstructed/opp.ts` 导入卡组行的 `oddsOn`（r14） | `decorate_opp`（`OppVM.oddsColumn`） |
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
use crate::game_turn::game_round;
use crate::game_type::is_battlegrounds_duo;
use crate::jsfmt::js_to_fixed;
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
    if let Some(deck) = state.deck.as_mut() {
        decorate_deck(deck, settings, meta, &opp_keys);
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
        turn_no: turn_no(&state.game),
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
            c.meta = card_meta(&c.card_id, meta, constructed.is_some());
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
/// 超几何要的分母，分母取 `opp.deckCount`）；抽光的行在模型可信时灰显。推测行（未导入卡组时的原型推测）的百分比用
/// 同一份格式；牌库已知牌的标签与我方同一份。
fn decorate_opp(opp: &mut OppVM, settings: DeckPanelSettings) {
    let reliable = opp.deck_model_reliable;
    let odds_on = settings.draw_odds && reliable;
    // r14：导入卡组行的概率列开关随 VM 下发（TS `opp.ts` 316 / 667 的 `oddsOn`），渲染层不再拿设置与可信度自己合
    opp.odds_column = odds_on.then_some(true);
    let left = opp.deck_count;
    for c in &mut opp.deck {
        c.depleted = (reliable && c.remaining == 0).then_some(true);
        c.draw_odds = if odds_on {
            draw_odds_vm(c.remaining, left)
        } else {
            None
        };
    }
    // TS `opp.ts` 推测段：宿主给了逐张概率 = 这一段是推测（`inferred`），未见的牌写百分比、已见的不写
    let inferred = !opp.deck_imported && opp.guess.iter().flatten().any(|g| g.prob.is_some());
    for g in opp.guess.iter_mut().flatten() {
        g.prob_pct = if inferred && !g.seen {
            g.prob.map(format_draw_pct)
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
    let k = copies.clamp(0, n);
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

/// 概率 → 一位小数百分比（34px 的 pct 槽放得下「100.0%」）；夹在 0–100，非有限值给空串。
fn format_draw_pct(p: f64) -> String {
    if !p.is_finite() {
        return String::new();
    }
    format!("{}%", js_to_fixed(p.clamp(0.0, 1.0) * 100.0, 1))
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
    constructed_of(meta.cloud?)
}

/// 云统计分片（`AppState.cloud` 的原值）里的构筑摘要；没有构筑段或形状不对时 `None`。留牌舞台的来源注记
/// （`crate::overlay_stage`）与本模块同读这一处。
pub(crate) fn constructed_of(cloud: &Value) -> Option<CloudConstructedVM> {
    let constructed = cloud.get("constructed")?;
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

/// 一行的胜率（TS `deckRowPct` 的胜率段）：有胜率写 `meta.wr`（带来源注记与样本数，样本多少都照常写）；没有胜率不给。
fn card_meta(card_id: &str, meta: &MetaTables<'_>, cloud_present: bool) -> Option<CardMetaVM> {
    let entry: MetaStatEntry =
        serde_json::from_value(lookup_entry(meta.stats, card_id, false)?.clone()).ok()?;
    let wr = entry.wr?;
    let source = lookup_entry(meta.sources, card_id, true)
        .and_then(|v| serde_json::from_value::<MetaStatSourceEntry>(v.clone()).ok())
        .and_then(|s| s.wr);
    Some(CardMetaVM {
        line: UiText::with_vars("meta.wr", [("wr", UiText::raw(meta_num(wr)))]),
        note: note_kind(source, entry.wr_sliced, meta.sample, cloud_present),
        // TS `meta.wrN ? … : ''`：0 不写
        sample_n: entry.wr_n.filter(|n| *n != 0),
    })
}

/// TS `metaSampleSuffix` 的分支：来源标着示例（或来源缺省而整表是示例数据）→ 示例注记；来源是云统计且有构筑摘要 →
/// 云统计来源句（胜率从非切片的原型总表补回时不带切片）；其余不挂。留牌舞台的「留牌一句」（`crate::overlay_stage`）
/// 走同一份分支。
pub(crate) fn note_kind(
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
    ((n * 10.0).round() / 10.0).to_string()
}

/// 云统计来源句（TS `metaSampleSuffix` 的云统计段）：命中单一原型且不是聚合表时说原型与命中张数，否则说切片。
pub(crate) fn cloud_source_text(src: &CloudConstructedVM, sliced: bool) -> UiText {
    let updated = source_time_part("meta.sourceUpdated", src.updated_at);
    let fetched = source_time_part("meta.sourceFetched", src.fetched_at);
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

/// 来源句末尾的一段时间（` · 源更新 …` / ` · 抓取 …`）；时间缺省或为 0 时整段不写。
fn source_time_part(key: &str, ts: Option<i64>) -> UiText {
    match ts.filter(|t| *t != 0) {
        Some(ts) => UiText::join(
            vec![
                UiText::raw(""),
                UiText::with_vars(
                    key,
                    [("t", UiText::localized(UiTextFormat::LocalTime, ts as f64))],
                ),
            ],
            " · ",
        ),
        None => UiText::raw(""),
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
            UnsupportedMode::Duos => "overlay.unsupported.duos",
        };
        alerts.push(alert(StatusTone::Warn, key));
    }
    alerts.extend(IngestAlertFlags::of(game, hs).alerts());
    if game.in_game && game.play_timeline_truncated == Some(true) {
        alerts.push(alert(StatusTone::Info, "overlay.playTimelineTruncated"));
    }
    if deck.and_then(|d| d.model_tainted) == Some(true) {
        alerts.push(alert(StatusTone::Warn, "overlay.deckModelTainted"));
    }
    sort_alerts(&mut alerts);
    alerts
}

/// 「整局视图可能不可信」三条告警的判定输入（TS `shared/overlay/panel.ts` `ingestAlertKeys` 的入参）：卡组面板告警行
/// （[`deck_alerts`]）与战棋面板告警行（IR-F-07，`crate::bg::panel` 的 `BgPanelVM.alerts`）同一份口径（r13 抽出）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IngestAlertFlags {
    /// 本地玩家未解析（`game.localUnresolved`）
    pub local_unresolved: bool,
    /// 局内追赶丢了事件（TS `pendingOverflowShouldShow(game.inGame, game.pendingOverflow)`）
    pub pending_overflow: bool,
    /// 日志摄入异常（`hs.logIngestError` 非空）
    pub log_ingest: bool,
}

impl IngestAlertFlags {
    /// 从本帧叠好的 `game` / `hs` 读。
    #[must_use]
    pub fn of(game: &GameVM, hs: &HsVM) -> Self {
        Self {
            local_unresolved: game.local_unresolved == Some(true),
            pending_overflow: game.in_game && game.pending_overflow == Some(true),
            log_ingest: hs
                .log_ingest_error
                .as_deref()
                .is_some_and(|e| !e.is_empty()),
        }
    }

    /// TS `ingestAlertKeys`：本地玩家未解析（err）→ 追赶丢事件（warn）→ 日志摄入异常（err），出处顺序、未按紧要程度排。
    #[must_use]
    pub fn alerts(self) -> Vec<PanelAlertVM> {
        [
            (
                self.local_unresolved,
                StatusTone::Err,
                "overlay.localUnresolved",
            ),
            (
                self.pending_overflow,
                StatusTone::Warn,
                "overlay.pendingOverflow",
            ),
            (self.log_ingest, StatusTone::Err, "overlay.logIngest"),
        ]
        .into_iter()
        .filter(|(on, _, _)| *on)
        .map(|(_, tone, key)| PanelAlertVM {
            tone,
            text: UiText::key(key),
        })
        .collect()
    }
}

/// 告警行按紧要程度稳定排序（TS `renderAlertLine` 的 `ALERT_RANK`，同档保持出处顺序）：卡组面板与战棋面板共用。
pub(crate) fn sort_alerts(alerts: &mut [PanelAlertVM]) {
    alerts.sort_by_key(|a| std::cmp::Reverse(alert_rank(a.tone)));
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
/// 前四率（Duo 前二率），缺哪项就不写哪项。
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
    let avg = avg.map(|a| ("avg", UiText::raw(js_to_fixed(a, 1))));
    let rate = top
        .filter(|_| games > 0)
        .map(|top| ("rate", UiText::raw(format!("{}%", rate_pct(top, games)))));
    let key = match (duo, avg.is_some(), rate.is_some()) {
        (false, true, true) => "session.todayBg",
        (false, true, false) => "session.todayBgAvg",
        (false, false, true) => "session.todayBgRate",
        (false, false, false) => "session.todayBgLabel",
        (true, true, true) => "session.todayDuo",
        (true, true, false) => "session.todayDuoAvg",
        (true, false, true) => "session.todayDuoRate",
        (true, false, false) => "session.todayDuoLabel",
    };
    if avg.is_none() && rate.is_none() {
        return UiText::key(key);
    }
    UiText::with_vars(key, avg.into_iter().chain(rate))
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

/// 回合行的「回合 N」（r14；TS `deck.ts` `renderTurnLine` 325–328 + `shared/overlay/panel.ts` `turnLineMode` 381–389）：
/// 有结算结果时是结算态（渲染层画胜 / 负 / 平），否则对局中且 TURN > 0 才写回合；N 是游戏回合（[`game_round`]）。
fn turn_no(game: &GameVM) -> Option<UiText> {
    let has_result = game.result.as_deref().is_some_and(|r| !r.is_empty());
    (!has_result && game.in_game && game.turn > 0)
        .then(|| UiText::with_vars("overlay.turn", [("n", num(game_round(game.turn)))]))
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

/// 平移的 TS 断言：`overlayProb.test.ts`（四例全平移）、`overlayDeckDom.test.ts`（灰显 / 隐藏两档、概率列、污染降级、
/// 牌库顶底已知）、`overlayDeckArenaWrDom.test.ts`（竞技场样本不足）、`overlayCounters.test.ts` / `overlayFp.test.ts`
///（两向联动键、`deckKnownPositionLabel`、`formatMmSs` / `thinkLineShouldShow`、`overlayMetaNum`）、
/// `overlayHandHighlightDom.test.ts`（手牌三个纯函数）、`overlayTodayBgSplitDom.test.ts`（今日胶囊）、
/// `rendererShared.test.ts` / `overlayIngestAlertDom.test.ts`（告警行）。用例名写明出处；文案用本模块的 `render`
/// 按 `UiText` 规则渲染（字典给几条中文）。DOM 结构 / 指纹 / 原位补丁那部分断言是渲染层的事，不平移。
#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{OppHandCardVM, OppSummonedVM, PossibleCardVM, SideboardGroupVM};
    use serde_json::json;

    const ZH: &[(&str, &str)] = &[
        ("meta.wr", "胜率 {wr}%"),
        ("meta.sampleTag", "示例数据（非实时统计）"),
        (
            "meta.cloudSource",
            "{source} · {format} · {rank} · {time}{slice}{updated}{fetched}",
        ),
        (
            "meta.cloudSourceArchetype",
            "{source} · {archetype}（命中 {matched} 张）{slice} · {format} · {rank} · {time}{updated}{fetched}",
        ),
        ("meta.cloudSlicePlay", "先手"),
        ("meta.cloudSliceCoin", "后手"),
        ("meta.cloudSliceVs", "vs {class}"),
        ("meta.sourceUpdated", "源更新 {t}"),
        ("meta.sourceFetched", "抓取 {t}"),
        ("class.MAGE", "法师"),
        ("ft.FT_STANDARD", "标准"),
        ("slice.legend-diamond", "传说-钻石"),
        ("slice.past-seven", "过去 7 天"),
        ("overlay.deckKnown.dredge", "挖掘"),
        ("overlay.deckKnown.reveal", "被揭示"),
        ("overlay.deckKnown.copied", "复制"),
        ("overlay.deckPosTop", "牌库顶"),
        ("overlay.deckPosBottom", "牌库底"),
        ("overlay.deckPosNth", "第 {n} 张"),
        ("overlay.oppHandStart", "起手"),
        ("overlay.turn", "回合 {n}"),
        ("session.today", "今日 {w}-{l}"),
        ("session.todayBg", "今日战棋 {avg} · 前四 {rate}"),
        ("session.todayDuo", "今日 Duo {avg} · 前二 {rate}"),
        ("session.todayBgAvg", "今日战棋 {avg}"),
        ("session.todayBgRate", "今日战棋 · 前四 {rate}"),
        ("session.todayBgLabel", "今日战棋"),
        ("session.todayDuoAvg", "今日 Duo {avg}"),
        ("counter.think", "思考 {my} / {opp}"),
    ];

    /// 测试用渲染（`UiText` 文档的规则，中文无复数变体）：`parts` → 以 `sep` 连接；`key` → 查字典（缺键走 `fallback`、
    /// 再缺写键名）并按 `vars` 插值；`raw` 原样；本地化时间写成 `<time:N>`。
    fn render(text: &UiText) -> String {
        if let Some(parts) = &text.parts {
            let sep = text.sep.clone().unwrap_or_default();
            return parts.iter().map(render).collect::<Vec<_>>().join(&sep);
        }
        if let Some(key) = &text.key {
            let Some((_, template)) = ZH.iter().find(|(k, _)| *k == key.as_str()) else {
                return text.fallback.as_deref().map_or_else(|| key.clone(), render);
            };
            let mut out = String::from(*template);
            for (name, value) in text.vars.iter().flatten() {
                out = out.replace(&format!("{{{name}}}"), &render(value));
            }
            if let Some(n) = text.plural {
                out = out.replace("{n}", &n.to_string());
            }
            return out;
        }
        if let Some(raw) = &text.raw {
            return raw.clone();
        }
        text.num.map(|n| format!("<time:{n}>")).unwrap_or_default()
    }

    fn near(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "期望 {expected}，实际 {actual}"
        );
    }

    fn card(id: &str, remaining: i64) -> CardVM {
        CardVM {
            card_id: id.to_string(),
            name: id.to_string(),
            initial: 2,
            remaining,
            ..CardVM::default()
        }
    }

    fn deck_of(cards: Vec<CardVM>) -> DeckVM {
        let total_remaining = cards.iter().map(|c| c.remaining).sum();
        DeckVM {
            cards,
            total_remaining,
            ..DeckVM::default()
        }
    }

    /// `overlayDeckDom.test.ts` 的 `makeState`：天梯对局中、回合 3。
    fn state_with(deck: DeckVM) -> AppState {
        AppState {
            game: GameVM {
                in_game: true,
                turn: 3,
                my_turn: true,
                game_type: Some("GT_RANKED".to_string()),
                ..GameVM::default()
            },
            deck: Some(deck),
            ..AppState::default()
        }
    }

    /// 概率列开、灰显档（出厂两项）；胶囊两项关，免得面板级 VM 干扰逐行断言。
    fn odds_on() -> DeckPanelSettings {
        DeckPanelSettings {
            draw_odds: true,
            show_drawn: true,
            ..DeckPanelSettings::default()
        }
    }

    fn attached(mut state: AppState, settings: DeckPanelSettings) -> AppState {
        attach_deck_panel(&mut state, settings, &MetaTables::default());
        state
    }

    fn deck(state: &AppState) -> &DeckVM {
        state.deck.as_ref().expect("卡组")
    }

    fn pcts(odds: &DrawOddsVM) -> (String, Vec<(i64, String)>) {
        (
            odds.pct.clone(),
            odds.within
                .iter()
                .map(|w| (w.draws, w.pct.clone()))
                .collect(),
        )
    }

    /// overlayProb「nextDrawChance：k/N；牌库空或已抽光都是 0，不是 NaN」（NaN 入参在 i64 上不存在）。
    #[test]
    fn next_draw_chance_is_k_over_n_never_nan() {
        near(next_draw_chance(2, 30), 2.0 / 30.0);
        near(next_draw_chance(1, 3), 1.0 / 3.0);
        near(next_draw_chance(3, 3), 1.0);
        near(next_draw_chance(0, 30), 0.0);
        near(next_draw_chance(2, 0), 0.0);
        near(next_draw_chance(-1, 30), 0.0);
        // 份数比牌库还多（模型出偏差）夹到 1，不许给出 >100% 的概率
        near(next_draw_chance(5, 3), 1.0);
    }

    /// overlayProb「drawWithinChance：超几何 1 − C(N−k,d)/C(N,d)，逐档对手算值」。
    #[test]
    fn draw_within_chance_matches_hand_computed_values() {
        near(draw_within_chance(2, 30, 1), 2.0 / 30.0);
        near(
            draw_within_chance(2, 30, 2),
            1.0 - (28.0 / 30.0) * (27.0 / 29.0),
        );
        near(
            draw_within_chance(2, 30, 3),
            1.0 - (28.0 / 30.0) * (27.0 / 29.0) * (26.0 / 28.0),
        );
        near(draw_within_chance(1, 3, 3), 1.0);
        near(draw_within_chance(2, 3, 2), 1.0);
        near(draw_within_chance(2, 30, 0), 0.0);
        near(draw_within_chance(0, 30, 3), 0.0);
        near(draw_within_chance(2, 0, 3), 0.0);
        let mut prev = 0.0;
        for d in 1..=10 {
            let now = draw_within_chance(2, 30, d);
            assert!(now >= prev, "第 {d} 抽的累计概率反而变小了");
            prev = now;
        }
    }

    /// overlayProb「formatDrawPct：一位小数百分比，夹在 0–100 之间」。
    #[test]
    fn format_draw_pct_is_one_decimal_and_clamped() {
        assert_eq!(format_draw_pct(2.0 / 3.0), "66.7%");
        assert_eq!(format_draw_pct(1.0 / 3.0), "33.3%");
        assert_eq!(format_draw_pct(0.0), "0.0%");
        assert_eq!(format_draw_pct(1.0), "100.0%");
        assert_eq!(format_draw_pct(1.5), "100.0%");
        assert_eq!(format_draw_pct(-0.2), "0.0%");
        assert_eq!(format_draw_pct(f64::NAN), "", "NaN 不许上屏");
    }

    /// overlayProb「drawOddsFor：抽光的牌返回 null（那一格必须留空，不能写 0.0%）」。
    #[test]
    fn draw_odds_blank_when_depleted() {
        assert_eq!(draw_odds_vm(0, 30), None);
        assert_eq!(draw_odds_vm(2, 0), None);
        let odds = draw_odds_vm(2, 30).expect("还有两张");
        assert_eq!(odds.pct, format_draw_pct(2.0 / 30.0));
        assert_eq!(
            odds.within.iter().map(|w| w.draws).collect::<Vec<_>>(),
            DRAW_WITHIN_STEPS.to_vec()
        );
        assert_eq!(
            odds.within[0].pct,
            format_draw_pct(draw_within_chance(2, 30, 2))
        );
        assert_eq!(
            odds.within[1].pct,
            format_draw_pct(draw_within_chance(2, 30, 3))
        );
    }

    /// overlayDeckDom「已抽走的牌灰显留位 / 隐藏两档，以及下一抽概率列」①–⑤。
    #[test]
    fn main_list_dims_or_hides_drawn_rows_and_gives_next_draw_odds() {
        let cards = || vec![card("A", 2), card("B", 0), card("C", 1)];
        // ① 灰显档：三行都在，抽光那行 depleted
        let s = attached(state_with(deck_of(cards())), odds_on());
        let d = deck(&s);
        let dimmed: Vec<(Option<bool>, Option<bool>)> =
            d.cards.iter().map(|c| (c.hidden, c.depleted)).collect();
        assert_eq!(dimmed, vec![(None, None), (None, Some(true)), (None, None)]);
        // ③ 牌库 3 张、A 剩 2 → 66.7%；C 33.3%；抽光的不写概率
        let a = d.cards[0].draw_odds.as_ref().expect("A 有概率");
        // ④ 悬停的 2 / 3 抽内累计：非 A 只有 1 张，两抽必中
        assert_eq!(
            pcts(a),
            (
                "66.7%".to_string(),
                vec![(2, "100.0%".to_string()), (3, "100.0%".to_string())]
            )
        );
        assert_eq!(
            d.cards[2].draw_odds.as_ref().map(|o| o.pct.as_str()),
            Some("33.3%")
        );
        assert_eq!(d.cards[1].draw_odds, None);
        assert_eq!(d.odds_column, Some(true));
        // ② 隐藏档：只留牌库里还有的
        let hide = DeckPanelSettings {
            show_drawn: false,
            ..odds_on()
        };
        let s = attached(state_with(deck_of(cards())), hide);
        let shown: Vec<&str> = deck(&s)
            .cards
            .iter()
            .filter(|c| c.hidden != Some(true))
            .map(|c| c.card_id.as_str())
            .collect();
        assert_eq!(shown, vec!["A", "C"]);
        assert_eq!(deck(&s).cards[1].depleted, None, "不进列表的行不必灰显");
        // ⑤ 概率列可关：整列不造（没有概率、列开关缺省）
        let off = DeckPanelSettings {
            draw_odds: false,
            ..odds_on()
        };
        let s = attached(state_with(deck_of(cards())), off);
        assert!(deck(&s).cards.iter().all(|c| c.draw_odds.is_none()));
        assert_eq!(deck(&s).odds_column, None);
    }

    /// overlayDeckDom ⑧（B2-16）：模型已污染 → 不给概率、抽光的不压暗、出污染告警。
    #[test]
    fn tainted_deck_drops_odds_and_dimming_and_raises_alert() {
        let mut d = deck_of(vec![card("A", 2), card("B", 0), card("C", 1)]);
        d.model_tainted = Some(true);
        let s = attached(state_with(d), odds_on());
        let d = deck(&s);
        assert!(d
            .cards
            .iter()
            .all(|c| c.draw_odds.is_none() && c.depleted.is_none()));
        assert_eq!(d.odds_column, None);
        let panel = s.deck_panel.as_ref().expect("面板 VM 恒给");
        assert_eq!(
            panel.alerts,
            vec![PanelAlertVM {
                tone: StatusTone::Warn,
                text: UiText::key("overlay.deckModelTainted"),
            }]
        );
    }

    /// overlayDeckDom「备牌每组」：备牌区抽光即灰显（不看污染、没有概率）。
    #[test]
    fn sideboard_rows_dim_when_spent() {
        let mut d = deck_of(vec![card("A", 1)]);
        d.sideboards = vec![SideboardGroupVM {
            owner_card_id: "ETC_080".to_string(),
            owner_name: "乐队经理".to_string(),
            cards: vec![card("S1", 1), card("S2", 0)],
        }];
        let s = attached(state_with(d), odds_on());
        let sb = &deck(&s).sideboards[0].cards;
        assert_eq!((sb[0].depleted, sb[1].depleted), (None, Some(true)));
        assert!(sb.iter().all(|c| c.draw_odds.is_none()));
    }

    /// overlayDeckDom (2)「牌库顶 / 底已知」+ overlayCounters「deckKnownPositionLabel」：来源恒给，位置可知时给。
    #[test]
    fn deck_known_rows_carry_source_and_position_texts() {
        let known =
            |id: &str, source: DeckKnownSource, position: Option<DeckPosition>| DeckKnownCardVM {
                card_id: id.to_string(),
                source,
                position,
                ..DeckKnownCardVM::default()
            };
        let mut d = deck_of(vec![card("A", 2)]);
        d.top_known = vec![
            known(
                "T1",
                DeckKnownSource::Dredge,
                Some(DeckPosition::Named(DeckPositionNamed::Top)),
            ),
            known("T2", DeckKnownSource::Reveal, None),
        ];
        d.bottom_known = vec![known(
            "B1",
            DeckKnownSource::Dredge,
            Some(DeckPosition::Named(DeckPositionNamed::Bottom)),
        )];
        let mut state = state_with(d);
        state.opp.deck_known = vec![known(
            "O1",
            DeckKnownSource::Copied,
            Some(DeckPosition::Index(3)),
        )];
        let s = attached(state, odds_on());
        let texts = |c: &DeckKnownCardVM| {
            (
                c.source_text.as_ref().map(render),
                c.position_text.as_ref().map(render),
            )
        };
        let d = deck(&s);
        assert_eq!(
            texts(&d.top_known[0]),
            (Some("挖掘".to_string()), Some("牌库顶".to_string()))
        );
        assert_eq!(texts(&d.top_known[1]), (Some("被揭示".to_string()), None));
        assert_eq!(
            texts(&d.bottom_known[0]),
            (Some("挖掘".to_string()), Some("牌库底".to_string()))
        );
        assert_eq!(
            texts(&s.opp.deck_known[0]),
            (Some("复制".to_string()), Some("第 3 张".to_string()))
        );
    }

    /// overlayCounters「oppCreatedLinkKeys / remainingDeckLinkKeys / cardLinkedToOpp」+ overlayFp「O-14 联动键 Set」。
    #[test]
    fn link_keys_in_both_directions() {
        let opp = OppVM {
            hand: vec![
                OppHandCardVM {
                    origin: OppHandOrigin::Drawn,
                    card_id: Some("CS2_029".to_string()),
                    ..OppHandCardVM::default()
                },
                OppHandCardVM {
                    origin: OppHandOrigin::Created,
                    creator_card_id: Some("CORE_NEW1_031".to_string()),
                    possible_cards: Some(vec![PossibleCardVM {
                        card_id: "VAN_NEW1_034".to_string(),
                        ..PossibleCardVM::default()
                    }]),
                    ..OppHandCardVM::default()
                },
            ],
            summoned: vec![OppSummonedVM {
                card_id: "TOK1".to_string(),
                creator_card_id: Some("SRC1".to_string()),
                ..OppSummonedVM::default()
            }],
            ..OppVM::default()
        };
        let keys = opp_created_link_keys(&opp);
        let mut sorted: Vec<&str> = keys.iter().map(String::as_str).collect();
        sorted.sort_unstable();
        assert_eq!(sorted, vec!["NEW1_031", "NEW1_034", "SRC1", "TOK1"]);
        assert_eq!(
            remaining_deck_link_keys(&[card("CORE_NEW1_034", 1), card("X", 0)]),
            vec!["NEW1_034".to_string()]
        );
        assert!(linked_to("VAN_NEW1_034", &keys));
        assert!(!linked_to("CS2_029", &keys));

        // overlayFp：生成的手牌本体、召唤区本体与可能牌都算；起手牌不算；空 id 不联动
        let opp = OppVM {
            hand: vec![
                OppHandCardVM {
                    origin: OppHandOrigin::Created,
                    card_id: Some("CORE_A".to_string()),
                    ..OppHandCardVM::default()
                },
                OppHandCardVM {
                    origin: OppHandOrigin::Start,
                    card_id: Some("B".to_string()),
                    ..OppHandCardVM::default()
                },
            ],
            summoned: vec![OppSummonedVM {
                card_id: "VAN_C".to_string(),
                possible_cards: Some(vec![PossibleCardVM {
                    card_id: "D".to_string(),
                    ..PossibleCardVM::default()
                }]),
                ..OppSummonedVM::default()
            }],
            ..OppVM::default()
        };
        let keys = opp_created_link_keys(&opp);
        let mut sorted: Vec<&str> = keys.iter().map(String::as_str).collect();
        sorted.sort_unstable();
        assert_eq!(sorted, vec!["A", "C", "D"]);
        assert!(linked_to("CORE_A", &keys) && linked_to("D", &keys));
        assert!(!linked_to("B", &keys) && !linked_to("", &keys));

        // 帧上：我方还有剩余的行才挂联动；联动键按主列表顺序、只收还有剩余的
        let mut state = state_with(deck_of(vec![card("CORE_D", 1), card("A", 0), card("E", 1)]));
        state.opp = opp;
        let s = attached(state, odds_on());
        let d = deck(&s);
        let linked: Vec<Option<bool>> = d.cards.iter().map(|c| c.linked).collect();
        assert_eq!(linked, vec![Some(true), None, None]);
        assert_eq!(d.link_keys, Some(vec!["D".to_string(), "E".to_string()]));
        let empty = attached(state_with(deck_of(vec![card("A", 0)])), odds_on());
        assert_eq!(deck(&empty).link_keys, None, "没有剩余牌时缺省");
    }

    fn arena_meta() -> (Value, Value) {
        (
            json!({
                "CS2_029": { "wr": 58, "wrN": 5000, "wrReliable": true, "mullKeep": 40 },
                "CS2_033": { "wrN": 40, "wrReliable": false, "mullKeep": 30 },
                "EX1_277": { "wrReliable": false },
            }),
            json!({
                "CS2_029": { "wr": "local", "mullKeep": "cloud" },
                "CS2_033": { "mullKeep": "cloud" },
                "EX1_277": {},
            }),
        )
    }

    fn line_of(state: &AppState, i: usize) -> Option<(String, Option<MetaNoteKind>, Option<i64>)> {
        deck(state).cards[i]
            .meta
            .as_ref()
            .map(|m| (render(&m.line), m.note, m.sample_n))
    }

    /// 没有胜率的牌（竞技场表外 / 样本不足）不写胜率行，竞技场与构筑对局一样；外加 `metaOf` 的多键回查
    ///（`CORE_CS2_029` 命中表里的 `CS2_029`）。
    #[test]
    fn meta_rows_use_multi_key_lookup_and_skip_cards_without_wr() {
        let (stats, sources) = arena_meta();
        let meta = MetaTables {
            stats: Some(&stats),
            sources: Some(&sources),
            ..MetaTables::default()
        };
        let cards = || {
            deck_of(vec![
                card("CORE_CS2_029", 1),
                card("CS2_033", 1),
                card("EX1_277", 1),
            ])
        };
        let mut arena = state_with(cards());
        arena.game.game_type = Some("GT_ARENA".to_string());
        attach_deck_panel(&mut arena, odds_on(), &meta);
        assert_eq!(
            line_of(&arena, 0),
            Some(("胜率 58%".to_string(), None, Some(5000)))
        );
        assert_eq!(line_of(&arena, 1), None, "样本不足、没有胜率");
        assert_eq!(line_of(&arena, 2), None, "表外");
        assert_eq!(deck(&arena).meta_notes, None, "local 来源不挂注记");

        let mut ranked = state_with(cards());
        attach_deck_panel(&mut ranked, odds_on(), &meta);
        assert_eq!(line_of(&ranked, 1), None);
        assert_eq!(line_of(&ranked, 2), None);

        // 概率列关着：胜率行没有出口（悬停挂在 pct 格上），不下发
        let mut off = state_with(cards());
        let no_odds = DeckPanelSettings {
            draw_odds: false,
            ..odds_on()
        };
        attach_deck_panel(&mut off, no_odds, &meta);
        assert!(deck(&off).cards.iter().all(|c| c.meta.is_none()));
    }

    fn constructed_cloud(aggregate: bool) -> Value {
        json!({
            "constructed": {
                "source": "Firestone",
                "format": "standard",
                "rank": "legend-diamond",
                "time": "past-seven",
                "updatedAt": 1_700_000_000_000_i64,
                "aggregate": aggregate,
                "archetypeName": "Tempo Mage",
                "matchedCards": 12,
                "coinPlay": "coin",
                "opponentClass": "mage",
            }
        })
    }

    /// `metaSampleSuffix` 的四支：示例数据（来源标 sample，或来源缺省而整表是示例）、云统计带切片、云统计不带切片
    ///（`wrSliced=false`，IR-G1c-04）、云统计来源但没有构筑摘要时不挂；来源句整帧只下发一次。
    #[test]
    fn meta_notes_cover_sample_and_cloud_slices() {
        // 来源缺省 + 整表是示例数据
        let stats = json!({ "A": { "wr": 50 } });
        let sample = MetaTables {
            stats: Some(&stats),
            sample: true,
            ..MetaTables::default()
        };
        let mut s = state_with(deck_of(vec![card("A", 1)]));
        attach_deck_panel(&mut s, odds_on(), &sample);
        assert_eq!(line_of(&s, 0).and_then(|l| l.1), Some(MetaNoteKind::Sample));
        let notes = deck(&s).meta_notes.as_ref().expect("有行引用");
        assert_eq!(
            notes.sample.as_ref().map(render).as_deref(),
            Some("示例数据（非实时统计）")
        );
        assert_eq!(
            (notes.cloud.as_ref(), notes.cloud_unsliced.as_ref()),
            (None, None)
        );

        // 云统计：A 不切片、B 切片；`metaSourceOf` 跳过空值接着找下一个键
        let stats = json!({ "A": { "wr": 51.5, "wrSliced": false }, "B": { "wr": 49 } });
        let sources = json!({ "A": { "wr": "cloud" }, "CORE_B": null, "B": { "wr": "cloud" } });
        let cloud = constructed_cloud(true);
        let meta = MetaTables {
            stats: Some(&stats),
            sources: Some(&sources),
            cloud: Some(&cloud),
            ..MetaTables::default()
        };
        let mut s = state_with(deck_of(vec![card("A", 1), card("CORE_B", 1)]));
        attach_deck_panel(&mut s, odds_on(), &meta);
        assert_eq!(
            line_of(&s, 0),
            Some((
                "胜率 51.5%".to_string(),
                Some(MetaNoteKind::CloudUnsliced),
                None
            ))
        );
        assert_eq!(line_of(&s, 1).and_then(|l| l.1), Some(MetaNoteKind::Cloud));
        let notes = deck(&s).meta_notes.as_ref().expect("有行引用");
        assert_eq!(notes.sample, None);
        assert_eq!(
            notes.cloud.as_ref().map(render).as_deref(),
            Some("Firestone · 标准 · 传说-钻石 · 过去 7 天 · 后手 · vs 法师 · 源更新 <time:1700000000000>")
        );
        assert_eq!(
            notes.cloud_unsliced.as_ref().map(render).as_deref(),
            Some("Firestone · 标准 · 传说-钻石 · 过去 7 天 · 源更新 <time:1700000000000>")
        );

        // 云统计来源但云统计关着（没有构筑摘要）：不挂注记
        let no_cloud = MetaTables {
            cloud: None,
            ..meta
        };
        let mut s = state_with(deck_of(vec![card("A", 1)]));
        attach_deck_panel(&mut s, odds_on(), &no_cloud);
        assert_eq!(line_of(&s, 0).and_then(|l| l.1), None);
        assert_eq!(deck(&s).meta_notes, None);
    }

    /// 命中单一原型（非聚合表）时来源句说原型与命中张数（`fmtPlural('meta.cloudSourceArchetype', matched, …)`）；
    /// 源更新 / 抓取时间各自缺省（或为 0）时整段不写，格式 / 切片表外原样。
    #[test]
    fn cloud_source_text_names_the_archetype() {
        let src: CloudConstructedVM =
            serde_json::from_value(constructed_cloud(false)["constructed"].clone())
                .expect("构筑摘要");
        let text = cloud_source_text(&src, true);
        assert_eq!(text.key.as_deref(), Some("meta.cloudSourceArchetype"));
        assert_eq!(text.plural, Some(12));
        assert_eq!(
            render(&text),
            "Firestone · Tempo Mage（命中 12 张） · 后手 · vs 法师 · 标准 · 传说-钻石 · 过去 7 天 · 源更新 <time:1700000000000>"
        );
        let fetched = CloudConstructedVM {
            fetched_at: Some(1_700_000_600_000),
            ..src.clone()
        };
        assert!(render(&cloud_source_text(&fetched, true))
            .ends_with("过去 7 天 · 源更新 <time:1700000000000> · 抓取 <time:1700000600000>"));
        let fetched_only = CloudConstructedVM {
            updated_at: Some(0),
            ..fetched
        };
        assert!(render(&cloud_source_text(&fetched_only, true))
            .ends_with("过去 7 天 · 抓取 <time:1700000600000>"));
        let bare = CloudConstructedVM {
            format: "brawl".to_string(),
            rank: String::new(),
            time: "past-1".to_string(),
            aggregate: true,
            ..CloudConstructedVM::default()
        };
        assert_eq!(
            render(&cloud_source_text(&bare, true)),
            "Firestone · brawl ·  · past-1"
        );
    }

    /// overlayHandHighlightDom「我方手牌的三个纯函数：来源优先级、费用变化档、入手回合单位」，经帧上的 `deck.hand` 验。
    #[test]
    fn own_hand_rows_carry_source_cost_and_turn() {
        let hand_card = |f: fn(&mut OwnHandCardVM)| {
            let mut c = OwnHandCardVM {
                card_id: "X".to_string(),
                cost: 3,
                ..OwnHandCardVM::default()
            };
            f(&mut c);
            c
        };
        let mut d = deck_of(vec![card("A", 1)]);
        d.hand = Some(vec![
            hand_card(|_| {}),
            hand_card(|c| c.gained = Some(true)),
            hand_card(|c| {
                c.gained = Some(true);
                c.creator_name = Some("神秘访客".to_string());
            }),
            hand_card(|c| {
                c.gained = Some(true);
                c.creator_name = Some("神秘访客".to_string());
                c.stolen = Some(true);
            }),
        ]);
        let s = attached(state_with(d), odds_on());
        let kinds: Vec<Option<OwnHandSourceKind>> = deck(&s)
            .hand
            .iter()
            .flatten()
            .map(|c| c.source_kind)
            .collect();
        assert_eq!(
            kinds,
            vec![
                Some(OwnHandSourceKind::Drawn),
                Some(OwnHandSourceKind::Gained),
                Some(OwnHandSourceKind::Created),
                Some(OwnHandSourceKind::Stolen),
            ]
        );
        // 费用变化：没给 baseCost 或与当前费用相同都不算
        assert_eq!(cost_delta(3, None), None);
        assert_eq!(cost_delta(3, Some(3)), None);
        assert_eq!(cost_delta(3, Some(5)), Some(HandCostDelta::Down));
        assert_eq!(cost_delta(5, Some(3)), Some(HandCostDelta::Up));
        // TURN tag 是半回合：调度期入手（0）写「起手」，其余过 gameRound
        let label = |turn: Option<i64>| {
            let mut c = OwnHandCardVM {
                turn,
                ..OwnHandCardVM::default()
            };
            decorate_hand(&mut c);
            c.turn_label.as_ref().map(render)
        };
        assert_eq!(label(None), None);
        assert_eq!(label(Some(0)).as_deref(), Some("起手"));
        assert_eq!(label(Some(1)).as_deref(), Some("回合 1"));
        assert_eq!(label(Some(4)).as_deref(), Some("回合 2"));
        assert_eq!(label(Some(9)).as_deref(), Some("回合 5"));
    }

    fn bg_only() -> SessionRecapVM {
        SessionRecapVM {
            bg_games: 3,
            bg_avg_place: Some(3.3),
            bg_top1: Some(1),
            bg_top4: Some(2),
            bg_rating_delta: Some(40),
            bg_places: Some(vec![1, 0, 0, 1, 1, 0, 0, 0]),
            ..SessionRecapVM::default()
        }
    }

    fn pill_of(session: SessionRecapVM) -> SessionPillVM {
        let mut state = state_with(deck_of(vec![card("A", 1)]));
        state.session = Some(session);
        let settings = DeckPanelSettings {
            show_session: true,
            ..odds_on()
        };
        let s = attached(state, settings);
        s.deck_panel
            .and_then(|p| p.session)
            .expect("开着会话摘要且有今日会话：出胶囊")
    }

    fn rows(pill: &SessionPillVM) -> Vec<(&str, bool, &str)> {
        pill.rows
            .iter()
            .map(|r| {
                (
                    r.label_key.as_str(),
                    r.label_template == Some(true),
                    r.value.as_str(),
                )
            })
            .collect()
    }

    /// overlayTodayBgSplitDom「IR-H2-04：今日胶囊的胜负剔除战棋；只打了战棋时面上改写战棋场均 + 前四率」①–④。
    #[test]
    fn session_pill_splits_battlegrounds_from_the_wl() {
        // ① 只打了战棋：不写「今日 0-0」，写战棋场均 3.3 · 前四 67%；键值表补前四率与样本局数
        let pill = pill_of(bg_only());
        assert_eq!(render(&pill.face), "今日战棋 3.3 · 前四 67%");
        assert_eq!(
            rows(&pill),
            vec![
                ("session.bgAvg", true, "3.3"),
                ("session.bgTop1", true, "1"),
                ("session.bgTop4", true, "2"),
                ("session.metric.bgTop4", false, "67%"),
                ("session.bgRating", true, "+40"),
                ("matches.bgGames", false, "3"),
            ]
        );
        // ② 打完一局构筑：面回到 W-L，战棋项仍在键值表里
        let pill = pill_of(SessionRecapVM {
            wins: 2,
            losses: 1,
            ..bg_only()
        });
        assert_eq!(render(&pill.face), "今日 2-1");
        assert!(rows(&pill).contains(&("session.metric.bgTop4", false, "67%")));
        // ③ 只打 Duo：面上写 Duo 场均 + 前二率
        let pill = pill_of(SessionRecapVM {
            bg_duo_games: Some(2),
            bg_duo_avg_place: Some(2.5),
            bg_duo_top1: Some(0),
            bg_duo_top2: Some(1),
            bg_duo_places: Some(vec![0, 1, 1, 0]),
            ..SessionRecapVM::default()
        });
        assert_eq!(render(&pill.face), "今日 Duo 2.5 · 前二 50%");
        assert!(rows(&pill).contains(&("session.metric.duoTop2", false, "50%")));
        // 缺哪项就不写哪项
        let pill = pill_of(SessionRecapVM {
            bg_top4: None,
            ..bg_only()
        });
        assert_eq!(render(&pill.face), "今日战棋 3.3");
        let pill = pill_of(SessionRecapVM {
            bg_avg_place: None,
            ..bg_only()
        });
        assert_eq!(render(&pill.face), "今日战棋 · 前四 67%");
        let pill = pill_of(SessionRecapVM {
            bg_avg_place: None,
            bg_top4: None,
            ..bg_only()
        });
        assert_eq!(render(&pill.face), "今日战棋");
        let pill = pill_of(SessionRecapVM {
            bg_duo_games: Some(2),
            bg_duo_avg_place: Some(2.5),
            ..SessionRecapVM::default()
        });
        assert_eq!(render(&pill.face), "今日 Duo 2.5");
        // ④ 一局没打：照旧「今日 0-0」，键值表为空
        let pill = pill_of(SessionRecapVM::default());
        assert_eq!(render(&pill.face), "今日 0-0");
        assert!(pill.rows.is_empty());
        // 设置关掉：不出胶囊
        let mut state = state_with(deck_of(vec![card("A", 1)]));
        state.session = Some(bg_only());
        let s = attached(state, odds_on());
        assert_eq!(s.deck_panel.and_then(|p| p.session), None);
    }

    /// 读 `locales/<lang>.json`（扁平键 → 文案）。
    fn locale(lang: &str) -> serde_json::Map<String, Value> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../locales")
            .join(format!("{lang}.json"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("读 {} 失败：{e}", path.display()));
        serde_json::from_str(&text).expect("字典是扁平的 JSON 对象")
    }

    /// TS `overlayHud.ts` 的 `tLabel` / `overlayBg/session.ts` 的 `label`：去掉 `{n}`、去掉句尾 `×`、修剪，空串回退原文。
    fn t_label(raw: &str) -> String {
        let cut = raw.replace("{n}", "");
        let cut = cut.trim_end();
        let cut = cut.strip_suffix('×').unwrap_or(cut).trim();
        if cut.is_empty() {
            raw.to_string()
        } else {
            cut.to_string()
        }
    }

    /// NEW-r10-panels-02（r13）：「键 + 值」行的统一形状——`labelTemplate` 为 `true` 当且仅当键文案（两种语言）带 `{n}`
    /// 占位，且按 `tLabel` 裁剪后不空、不残留占位与句尾 `×`；缺省的键原样就是标签。战棋面板今日一行的同一守卫在
    /// `bg::panel_tests`，主窗状态页会话条（只用不带占位的标签键）在 `hm-app` `status_page`。
    #[test]
    fn session_row_template_flag_matches_locale_placeholder() {
        let solo = pill_of(bg_only());
        let duo = pill_of(SessionRecapVM {
            bg_duo_games: Some(2),
            bg_duo_avg_place: Some(2.5),
            bg_duo_top1: Some(0),
            bg_duo_top2: Some(1),
            bg_duo_rating_delta: Some(-15),
            ..SessionRecapVM::default()
        });
        let all: Vec<&SessionPillRowVM> = solo.rows.iter().chain(duo.rows.iter()).collect();
        assert_eq!(
            all.len(),
            12,
            "单人 / Duo 两桶各六行（场均 / 第一 / 前四或前二 / 率 / 段位 / 局数）"
        );
        for lang in ["zh-CN", "en-US"] {
            let dict = locale(lang);
            for row in &all {
                let text = dict
                    .get(&row.label_key)
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("{lang} 缺键 {}", row.label_key));
                let template = row.label_template == Some(true);
                assert_eq!(
                    template,
                    text.contains("{n}"),
                    "{lang} {}：labelTemplate 与文案是否带 {{n}} 不一致（{text}）",
                    row.label_key
                );
                if template {
                    let key = t_label(text);
                    assert!(
                        !key.contains('{') && !key.ends_with('×') && key != text,
                        "{lang} {}：裁剪后的键 {key:?}",
                        row.label_key
                    );
                }
            }
        }
    }

    /// `bgSessionBucket`（IR-B-06）：Duo 局里有 Duo 数据看 Duo，否则单人优先，只有 Duo 局看 Duo，两桶都空 → 无。
    #[test]
    fn session_bucket_prefers_duo_only_in_duo_games() {
        let both = SessionRecapVM {
            bg_games: 2,
            bg_duo_games: Some(1),
            ..SessionRecapVM::default()
        };
        assert_eq!(
            session_bg_bucket(Some(&both), Some("GT_BATTLEGROUNDS_DUO")),
            Some(SessionBgBucket::Duo)
        );
        assert_eq!(
            session_bg_bucket(Some(&both), Some("GT_RANKED")),
            Some(SessionBgBucket::Solo)
        );
        let duo_only = SessionRecapVM {
            bg_duo_games: Some(1),
            ..SessionRecapVM::default()
        };
        assert_eq!(
            session_bg_bucket(Some(&duo_only), None),
            Some(SessionBgBucket::Duo)
        );
        assert_eq!(
            session_bg_bucket(Some(&SessionRecapVM::default()), None),
            None
        );
        assert_eq!(session_bg_bucket(None, None), None);
    }

    /// overlayCounters「formatMmSs」与「thinkLineShouldShow」：开了计时、有对局或结算、且不是局外双 0。
    #[test]
    fn think_line_gate_and_mm_ss() {
        assert_eq!(format_mm_ss(0.0), "0:00");
        assert_eq!(format_mm_ss(65.0), "1:05");
        assert_eq!(format_mm_ss(-3.0), "0:00");
        assert_eq!(format_mm_ss(3600.0), "1:00:00");
        assert_eq!(format_mm_ss(3661.0), "1:01:01");
        let game = |in_game: bool, result: Option<&str>, my: f64| GameVM {
            in_game,
            result: result.map(str::to_string),
            my_think_sec: my,
            ..GameVM::default()
        };
        let think = |g: &GameVM, on: bool| think_text(g, on).as_ref().map(render);
        assert_eq!(
            think(&game(true, None, 0.0), true).as_deref(),
            Some("思考 0:00 / 0:00")
        );
        assert_eq!(think(&game(false, Some("WON"), 0.0), true), None);
        assert_eq!(think(&game(true, None, 3.0), false), None);
        assert_eq!(think(&game(false, None, 3.0), true), None);
        assert_eq!(
            think(&game(false, Some("LOST"), 30.0), true).as_deref(),
            Some("思考 0:30 / 0:00")
        );
    }

    /// rendererShared「L-23」+ overlayIngestAlertDom：告警按 err > warn > info 排（同档保持出处顺序）；追赶丢事件 /
    /// 打出序列截断只在对局中出；未置位的不出。
    #[test]
    fn alerts_rank_err_over_warn_over_info() {
        let mut d = deck_of(vec![card("A", 1)]);
        d.model_tainted = Some(true);
        let mut state = state_with(d);
        state.game.unsupported_mode = Some(UnsupportedMode::Mercenaries);
        state.game.local_unresolved = Some(true);
        state.game.pending_overflow = Some(true);
        state.game.play_timeline_truncated = Some(true);
        state.hs.log_ingest_error = Some("format drift".to_string());
        let s = attached(state, odds_on());
        let order: Vec<(StatusTone, String)> = s
            .deck_panel
            .expect("面板 VM")
            .alerts
            .into_iter()
            .map(|a| (a.tone, a.text.key.unwrap_or_default()))
            .collect();
        assert_eq!(
            order,
            vec![
                (StatusTone::Err, "overlay.localUnresolved".to_string()),
                (StatusTone::Err, "overlay.logIngest".to_string()),
                (
                    StatusTone::Warn,
                    "overlay.unsupported.mercenaries".to_string()
                ),
                (StatusTone::Warn, "overlay.pendingOverflow".to_string()),
                (StatusTone::Warn, "overlay.deckModelTainted".to_string()),
                (
                    StatusTone::Info,
                    "overlay.playTimelineTruncated".to_string()
                ),
            ]
        );
        let mut idle = state_with(deck_of(vec![card("A", 1)]));
        idle.game.in_game = false;
        idle.game.pending_overflow = Some(true);
        idle.game.play_timeline_truncated = Some(true);
        idle.game.local_unresolved = Some(false);
        let s = attached(idle, odds_on());
        assert!(s.deck_panel.expect("面板 VM").alerts.is_empty());
        // 没有卡组时告警行照样给（身份未知的对局，面板为空不是「没牌」）
        let mut no_deck = AppState::default();
        no_deck.game.local_unresolved = Some(true);
        attach_deck_panel(&mut no_deck, odds_on(), &MetaTables::default());
        assert_eq!(no_deck.deck_panel.expect("面板 VM").alerts.len(), 1);
    }

    /// overlayCounters「overlayMetaNum」与概率格的 `toFixed(1)` 取舍（恰好一半取大、按双精度精确值；`toFixed` 本身的
    /// 逐值用例在 hm-contract `jsfmt::tests`）。
    #[test]
    fn meta_num_and_fixed1_follow_js() {
        assert_eq!(meta_num(12.0), "12");
        assert_eq!(meta_num(12.34), "12.3");
        assert_eq!(meta_num(48.25), "48.3");
        assert_eq!(
            format_draw_pct(0.0625),
            "6.3%",
            "6.25 恰好一半取大（Rust `{{:.1}}` 写 6.2）"
        );
        assert_eq!(format_draw_pct(1.0), "100.0%");
        assert_eq!(format_draw_pct(1.5), "100.0%", "夹到 100");
        assert_eq!(format_draw_pct(f64::NAN), "");
    }

    /// 设置读法：四项开关按 `!!` 口径，缺键 / 类型不符为 false。
    #[test]
    fn settings_from_json_read_four_flags() {
        let s = DeckPanelSettings::from_settings_json(&json!({
            "overlayDrawOdds": true,
            "overlayShowDrawn": false,
            "showSession": true,
            "showTimer": "yes",
        }));
        assert_eq!(
            s,
            DeckPanelSettings {
                draw_odds: true,
                show_drawn: false,
                show_session: true,
                show_timer: false,
            }
        );
        assert_eq!(
            DeckPanelSettings::from_settings_json(&Value::Null),
            DeckPanelSettings::default()
        );
    }

    /// overlayConstructed/opp.ts 导入卡组行：模型可信时给概率（分母 = 对手牌库张数）并灰显抽光的行，不可信时都不给。
    #[test]
    fn opp_deck_rows_follow_model_reliability() {
        let mut state = state_with(deck_of(vec![card("A", 1)]));
        state.opp.deck = vec![card("O1", 2), card("O2", 0)];
        state.opp.deck_count = 4;
        state.opp.deck_imported = true;
        state.opp.deck_model_reliable = true;
        let s = attached(state.clone(), odds_on());
        assert_eq!(
            s.opp.deck[0].draw_odds.as_ref().map(|o| o.pct.as_str()),
            Some("50.0%")
        );
        assert_eq!(
            (s.opp.deck[1].draw_odds.as_ref(), s.opp.deck[1].depleted),
            (None, Some(true))
        );
        state.opp.deck_model_reliable = false;
        let s = attached(state, odds_on());
        assert!(s
            .opp
            .deck
            .iter()
            .all(|c| c.draw_odds.is_none() && c.depleted.is_none()));
    }

    /// r14 `OppVM.oddsColumn`：TS `opp.ts` 316 / 667 的 `oddsOn = !!s.overlayDrawOdds && opp.deckModelReliable`——
    /// 设置开着且模型可信才开列（同 `DeckVM.oddsColumn` 只写 `true`）；任一不满足缺省，列关时行上也不给概率。
    #[test]
    fn opp_odds_column_follows_setting_and_reliability() {
        let mut state = state_with(deck_of(vec![card("A", 1)]));
        state.opp.deck = vec![card("O1", 2)];
        state.opp.deck_count = 4;
        state.opp.deck_imported = true;
        state.opp.deck_model_reliable = true;
        let s = attached(state.clone(), odds_on());
        assert_eq!(s.opp.odds_column, Some(true));
        assert!(s.opp.deck[0].draw_odds.is_some(), "列开着时行上有概率");
        let no_odds = DeckPanelSettings {
            draw_odds: false,
            ..odds_on()
        };
        let s = attached(state.clone(), no_odds);
        assert_eq!(s.opp.odds_column, None, "概率设置关");
        assert!(s.opp.deck[0].draw_odds.is_none());
        state.opp.deck_model_reliable = false;
        let s = attached(state, odds_on());
        assert_eq!(s.opp.odds_column, None, "模型不可信（≤N 上界）不开列");
        // 没导入对手卡组：模型谈不上可信（tracker 的 deckModelReliable 以导入为前提），列不开
        let s = attached(state_with(deck_of(vec![card("A", 1)])), odds_on());
        assert_eq!(s.opp.odds_column, None);
    }

    /// r14 `DeckPanelVM.turnNo`：TS `deck.ts` `renderTurnLine` 325–328（`fmt('overlay.turn', { n: gameRound(turn) })`）
    /// 与 `panel.ts` `turnLineMode` 381–389（有 result → 结算态；局内且 TURN > 0 → 回合；其余空）。
    #[test]
    fn turn_no_only_in_game_without_result() {
        let turn_of = |in_game: bool, turn: i64, result: Option<&str>| {
            let mut state = state_with(deck_of(vec![card("A", 1)]));
            state.game.in_game = in_game;
            state.game.turn = turn;
            state.game.result = result.map(str::to_string);
            attached(state, odds_on())
                .deck_panel
                .expect("面板 VM 恒给")
                .turn_no
        };
        let round = |n: &str| Some(UiText::with_vars("overlay.turn", [("n", UiText::raw(n))]));
        // 日志 TURN 双方各计一步：3 → 第 2 回合、4 → 第 2 回合、1 → 第 1 回合
        assert_eq!(turn_of(true, 3, None), round("2"));
        assert_eq!(turn_of(true, 4, None), round("2"));
        assert_eq!(turn_of(true, 1, None), round("1"));
        // TURN 0（调度期）与局外不写回合
        assert_eq!(turn_of(true, 0, None), None);
        assert_eq!(turn_of(false, 5, None), None);
        // 有结算结果：结算态（局内刚出结果也一样），空串不算结果
        assert_eq!(turn_of(false, 9, Some("WON")), None);
        assert_eq!(turn_of(true, 9, Some("LOST")), None);
        assert_eq!(turn_of(true, 9, Some("")), round("5"));
    }

    /// overlayConstructed/opp.ts 推测段：宿主给了逐张概率即「推测」，未见的牌写 `formatDrawPct(prob)`，已见的不写；
    /// 导入了卡组时推测段不出百分比；一张都没给概率（原型只有核心牌）时也不写。
    #[test]
    fn opp_guess_rows_format_inferred_probabilities() {
        use crate::types::OppGuessCardVM;
        let guess = |id: &str, seen: bool, prob: Option<f64>| OppGuessCardVM {
            card_id: id.to_string(),
            seen,
            prob,
            ..OppGuessCardVM::default()
        };
        let mut state = state_with(deck_of(vec![card("A", 1)]));
        state.opp.guess = Some(vec![
            guess("G1", false, Some(2.0 / 3.0)),
            guess("G2", true, None),
            guess("G3", false, None),
        ]);
        let s = attached(state.clone(), odds_on());
        let pcts: Vec<Option<String>> = s
            .opp
            .guess
            .iter()
            .flatten()
            .map(|g| g.prob_pct.clone())
            .collect();
        assert_eq!(pcts, vec![Some("66.7%".to_string()), None, None]);
        state.opp.deck_imported = true;
        let s = attached(state, odds_on());
        assert!(s.opp.guess.iter().flatten().all(|g| g.prob_pct.is_none()));
        let mut core_only = state_with(deck_of(vec![card("A", 1)]));
        core_only.opp.guess = Some(vec![guess("C1", false, None)]);
        let s = attached(core_only, odds_on());
        assert!(s.opp.guess.iter().flatten().all(|g| g.prob_pct.is_none()));
    }

    /// 纯函数：同一帧再叠一次结果不变（帧装配的热帧去重靠它）。
    #[test]
    fn attach_twice_is_a_no_op() {
        let mut d = deck_of(vec![card("A", 2), card("B", 0)]);
        d.top_known = vec![DeckKnownCardVM {
            card_id: "T".to_string(),
            ..DeckKnownCardVM::default()
        }];
        let mut state = state_with(d);
        state.session = Some(bg_only());
        let settings = DeckPanelSettings {
            show_session: true,
            show_timer: true,
            ..odds_on()
        };
        let once = attached(state, settings);
        let twice = attached(once.clone(), settings);
        assert_eq!(once, twice);
    }

    /* ── r15-test-ledger：删悬浮层 TS 前补齐（docs/archive/rust-ts-test-ledger.md G14 ③ / G17） ── */

    /// 胜率样本标不可信（`wrReliable: false`）的牌与可信的写法一样：只写胜率，样本数照带。
    #[test]
    fn unreliable_wr_line_reads_like_any_other() {
        let stats = json!({
            "A": { "wr": 60, "wrN": 12, "wrReliable": false },
            "B": { "wr": 55.5, "wrN": 1200, "wrReliable": true },
        });
        let meta = MetaTables {
            stats: Some(&stats),
            ..MetaTables::default()
        };
        let mut s = state_with(deck_of(vec![card("A", 1), card("B", 1)]));
        attach_deck_panel(&mut s, odds_on(), &meta);
        assert_eq!(
            line_of(&s, 0),
            Some(("胜率 60%".to_string(), None, Some(12)))
        );
        assert_eq!(
            line_of(&s, 1),
            Some(("胜率 55.5%".to_string(), None, Some(1200)))
        );
    }

    /// overlayCounters「DECK_KNOWN_SOURCE_I18N：DeckKnownCardVM.source 五个取值一个不缺」（G17）：`decorate_known` 的
    /// `match` 对枚举穷尽（少一支编不过），这里再锁线上字面量全集，以及每个取值都落到 `overlay.deckKnown.<字面量>`。
    #[test]
    fn deck_known_source_covers_five_wire_literals() {
        let all = [
            DeckKnownSource::Reveal,
            DeckKnownSource::Joust,
            DeckKnownSource::Copied,
            DeckKnownSource::ShuffledByMe,
            DeckKnownSource::Dredge,
        ];
        let mut wire: Vec<String> = Vec::new();
        for source in all {
            let lit = serde_json::to_value(source)
                .expect("序列化")
                .as_str()
                .expect("字符串字面量")
                .to_string();
            let mut c = DeckKnownCardVM {
                source,
                ..DeckKnownCardVM::default()
            };
            decorate_known(&mut c);
            // 不写成 `format!` 拼键：i18n-audit 会把测试里的 `format!("前缀.{…}")` 也当成未登记的动态键族
            let key = c.source_text.and_then(|t| t.key).unwrap_or_default();
            assert_eq!(
                key.strip_prefix("overlay.deckKnown."),
                Some(lit.as_str()),
                "{lit}"
            );
            wire.push(lit);
        }
        wire.sort();
        assert_eq!(
            wire,
            ["copied", "dredge", "joust", "reveal", "shuffledByMe"]
        );
    }
}
