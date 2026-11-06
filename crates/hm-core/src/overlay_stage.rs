//! 悬浮层贴屏部件的内容（WASM 批 4，台账 `ir2/raw/C.md` §1.1）：O-04 留牌贴牌舞台的逐格评分、O-07d 对手手牌
//! 标记层的逐张胶囊、O-07g 主播遮罩主贴片的 20 s 窗口。
//!
//! 契约形状在 `hm_contract::overlay_stage`（舞台 / 胶囊）与 `GameVM.streamer_mask_until`（遮罩），这里全量重导出
//! 前者并给出三个入口：
//!
//! | 入口 | 谁调 | 产出 |
//! | --- | --- | --- |
//! | [`mulligan_stage_vm`] | hm-app 帧装配（`panels.mulliganStage` 为真时；要读 `metaStats` 分片） | `OverlayVM.mulligan` |
//! | `opp_hand_markers_vm` | [`crate::overlay_vm::overlay_vm`]（`panels.oppHandMarkers` 为真时） | `OverlayVM.handMarkers` |
//! | [`StreamerMaskClock`] | hm-app 引擎（设置下发时记沿、出快照时算窗口） | `GameVM.streamerMaskUntil` |
//!
//! 显隐门（留牌舞台 / 标记层出不出）是 w4-host-overlay 的 `OverlayPanelsVM`，这里不重判；几何（舞台矩形、扇形
//! 偏移、拥挤错排、胶囊字号）留给 `hm-ui::geometry`。
//!
//! # TS → Rust 逐分支对照
//!
//! | TS | Rust |
//! | --- | --- |
//! | `panel.ts` `mulliganOfferCards` | `mulligan_offer_cards`（卡名比较用 [`crate::collate::compare_card_name`]，TS 是 `localeCompare`） |
//! | `overlayMath.ts` `metaOf` / `metaSourceOf(id, 'mullKeep')`（`cardIdLookupKeys` 多键回查） | `meta_entry` / `keep_source_of` |
//! | `panel.ts` `mullKeepTone` / `mullKeepAdviceTrusted` | 复用 [`crate::tracker::mulligan::mulligan_advice_of_keep`] / [`crate::tracker::mulligan::mull_keep_advice_trusted`]（战绩调度建议同一份） |
//! | `mulligan.ts` `mulliganAdvice`（徽章文案 / 可信 / 低样本 / 数值 / 样本量） | `stage_card` |
//! | `mulligan.ts` 182 的格提示 + `mulliganAdvice` 的 `keepTitle`（r14；`overlayMath.ts` `metaSourceOf` / `metaSampleSuffix`） | `cell_tip` / `keep_source_of` / `keep_title`（来源注记复用 `crate::deck_panel`） |
//! | `mulligan.ts` `renderMulliganOnCards` 的 `withHead` | [`mulligan_stage_vm`] 的 `with_head` |
//! | `panel.ts` `overlayMetaNum`、`format.ts` `compactCount` | `meta_num` / `compact_count` |
//! | `oppHandMarkers.ts` `sourceIcon` / `buildMarkerChip` 的各格显隐 | `marker_badge` / `marker_chip` |
//! | `panel.ts` `oppHandMarkerTurn` / `oppHandMarkerName` / `oppHandKnown` / `oppHandAged` | `marker_turn` / `marker_round`（r14） / `marker_name` / `marker_chip` |
//! | `geometry.ts` `oppHandMarkerCompact` | `opp_hand_markers_vm` 的 `compact` |
//! | `streamer.ts` `streamerMaskGameStartAction` + `overlayHud.ts` `noteStreamerGameFlow` | [`StreamerMaskClock`] |
//!
//! # 主播遮罩：组帧不读时钟
//!
//! TS 在渲染层按 `inGame` / `streamerMode` 的沿记 `Date.now()`，再挂定时器到点重绘。宿主侧把两个起点都改成
//! **事件发生时**记下的墙钟：本局开始取引擎在 `CREATE_GAME` 那一刻记的 `Tracker::game_start_wall`，「对局中途打开
//! 主播模式」取引擎收到设置下发那一刻（[`StreamerMaskClock::observe`]）。出快照时只做比较与加法
//! （[`StreamerMaskClock::mask_until`]），同内容的两帧仍然相等、热帧去重照常；到点收起由渲染层按本机时钟比较
//! `streamerMaskUntil` 并自己挂定时器（TS `streamerMaskTimerDelay` 的口径）。

pub use hm_contract::overlay_stage::*;

use serde::Deserialize;
use serde_json::Value;

use crate::card_id::{card_id_lookup_keys, is_the_coin};
use crate::collate::compare_card_name;
use crate::deck_panel::{cloud_source_text, constructed_of, note_kind, MetaNoteKind};
use crate::game_turn::game_round;
use crate::jsfmt::js_to_fixed;
use crate::tracker::mulligan::{mull_keep_advice_trusted, mulligan_advice_of_keep};
use crate::types::{
    CardLiteVM, CloudConstructedVM, MetaStatEntry, MetaStatSource, MetaStatSourceEntry,
    MulliganAdvice, OppHandCardVM, OppHandOrigin, UiText,
};

/* ═════════════════════════ O-04 留牌贴牌舞台 ═════════════════════════ */

/// 舞台格子里没有数值时写的占位（TS 字面量 `'—'`）。
const EMPTY_CELL: &str = "—";

/// [`mulligan_stage_vm`] 的输入：本帧调度手牌 + 与 TS 渲染层读的同一组帧字段。
#[derive(Debug, Clone, Copy)]
pub struct MulliganStageInput<'a> {
    /// `deck.mulliganHand`（含幸运币，宿主按费用、卡名排过；这里再按 ZONE_POSITION 重排）
    pub hand: &'a [CardLiteVM],
    /// `AppState.metaStats` 分片（cardId → `MetaStatEntry`；无数据时 `null`）
    pub meta: &'a Value,
    /// `AppState.metaStatsSources` 分片（cardId → `MetaStatSourceEntry`；无数据时 `null`）
    pub sources: &'a Value,
    /// `AppState.metaStatsSample`：整份 meta 是内置演示样本
    pub sample: bool,
    /// `cloud.constructed.aggregate`：云端构筑是跨原型聚合（没匹配到原型）
    pub cloud_aggregate: bool,
    /// `AppState.cloud` 分片原值（无数据时 `null` / `None`）：「留牌一句」的云统计来源句读其中的 `constructed`（r14）
    pub cloud: Option<&'a Value>,
}

/// 留牌贴牌舞台的逐格内容（TS `renderMulliganOnCards` + `mulliganAdvice`）。候选不足 3 张时 `None`
/// （与 `panels.mulliganStage` 的门同口径；门由调用方先看）。
#[must_use]
pub fn mulligan_stage_vm(i: &MulliganStageInput<'_>) -> Option<MulliganStageVM> {
    let offer = mulligan_offer_cards(i.hand);
    if offer.is_empty() {
        return None;
    }
    // 云统计构筑摘要整帧只解一次（只有来源是云端的格子用得到）
    let constructed = i.cloud.and_then(constructed_of);
    let cards: Vec<MulliganStageCardVM> = offer
        .into_iter()
        .map(|c| stage_card(c, i, constructed.as_ref()))
        .collect();
    // 样本量写进格子（D1-13）：有一格有就都出头行
    let with_head = cards.iter().any(|c| c.sample.is_some());
    let miss = miss_reason(&cards, constructed.is_some());
    Some(MulliganStageVM {
        cards,
        with_head,
        miss,
    })
}

/// 整排都没有留牌率时的原因（真机缺陷 #9：狂野自定义卡组对阵画面四格全是「无统计 + —」，读不出为什么）：
/// 云统计分片里没有构筑摘要 = 本局环境的云端构筑数据没取到（换环境 / 换卡组后作废重拉中、拉取失败或云统计关闭）；
/// 有摘要但这几张都不在表里 = 云端数据未收录。有一格有留牌率就不给（逐格徽章已能说明）。
fn miss_reason(cards: &[MulliganStageCardVM], has_constructed: bool) -> Option<UiText> {
    if cards.iter().any(|c| c.keep_pct.is_some()) {
        return None;
    }
    Some(UiText::key(if has_constructed {
        "overlay.mullMissCards"
    } else {
        "overlay.mullMissCloud"
    }))
}

/// 贴在游戏展示牌上的调度候选（TS `mulliganOfferCards`）：去掉幸运币（后手币不在换牌区），按 ZONE_POSITION
/// （缺省记 99）、费用、卡名排；3 张或 4 张即可出，多的截到 4，不足 3 张不出。
fn mulligan_offer_cards(hand: &[CardLiteVM]) -> Vec<&CardLiteVM> {
    let mut cards: Vec<&CardLiteVM> = hand.iter().filter(|c| !is_the_coin(&c.card_id)).collect();
    cards.sort_by(|a, b| {
        a.pos
            .unwrap_or(99)
            .cmp(&b.pos.unwrap_or(99))
            .then_with(|| a.cost.cmp(&b.cost))
            .then_with(|| compare_card_name(&a.name, &b.name))
    });
    match cards.len() {
        4.. => {
            cards.truncate(4);
            cards
        }
        3 => cards,
        _ => Vec::new(),
    }
}

/// 一格（TS `mulliganAdvice`）：
///
/// - 样本量（头行）只看 `mullKeepN`，与有没有留牌率无关（TS `meta?.mullKeepN || undefined`）；
/// - 无留牌率：无统计，两格写占位；
/// - 有留牌率但不可信（演示 / 非切片补回 / 未标可靠或无样本数 / 云端跨原型聚合）：写原因、挂 ○，数值照常；
/// - 可信：按 55 / 45 给色阶与建议。
///
/// 悬停提示整段（[`cell_tip`]）：卡名，有留牌率时再接「留牌一句」（[`keep_title`]）。
fn stage_card(
    c: &CardLiteVM,
    i: &MulliganStageInput<'_>,
    constructed: Option<&CloudConstructedVM>,
) -> MulliganStageCardVM {
    let meta = meta_entry(i.meta, &c.card_id).unwrap_or_default();
    let sample_n = meta.mull_keep_n.filter(|&n| n != 0);
    let mut card = MulliganStageCardVM {
        card_id: c.card_id.clone(),
        name: c.name.clone(),
        pos: c.pos,
        advice: UiText::key("overlay.mullNoData"),
        keep_text: UiText::raw(EMPTY_CELL),
        wr_text: UiText::raw(EMPTY_CELL),
        sample: sample_n
            .map(|n| UiText::with_vars("meta.sampleN", [("n", UiText::raw(compact_count(n)))])),
        tip: cell_tip(c, None),
        ..MulliganStageCardVM::default()
    };
    let Some(keep) = meta.mull_keep else {
        return card;
    };
    card.keep_pct = Some(keep);
    card.keep_text = pct_text(keep);
    // 留牌胜率只在有留牌率时上屏（TS 在同一个分支里取）
    if let Some(wr) = meta.mull_wr {
        card.keep_wr = Some(wr);
        card.wr_text = pct_text(wr);
    }
    let keep_source = keep_source_of(i.sources, &c.card_id);
    card.tip = cell_tip(
        c,
        Some(keep_title(keep, &meta, keep_source, i.sample, constructed)),
    );
    // 跨原型聚合只对云端数据有意义（TS `keepSource === 'cloud' && aggregate`）
    let cloud_aggregate = i.cloud_aggregate && keep_source == Some(MetaStatSource::Cloud);
    let trusted = mull_keep_advice_trusted(
        i.sample,
        cloud_aggregate,
        meta.mull_keep_reliable,
        meta.mull_keep_n.map(|n| n as f64),
        meta.mull_keep_sliced,
    );
    if trusted {
        let tone = mulligan_advice_of_keep(keep);
        card.trusted = true;
        card.tone = Some(tone);
        card.advice = UiText::key(match tone {
            MulliganAdvice::Keep => "overlay.mullAdvKeep",
            MulliganAdvice::Swap => "overlay.mullAdvSwap",
            MulliganAdvice::Mid => "overlay.mullAdvMid",
        });
    } else {
        card.low_sample = true;
        card.advice = UiText::key(untrusted_reason_key(i.sample, &meta));
    }
    // 留牌建议由留牌率决定；胜率样本不足单独在同格标记，具体指标写入提示。
    card.low_sample |= mulligan_wr_low_sample(&meta);
    card
}

fn mulligan_wr_low_sample(meta: &MetaStatEntry) -> bool {
    meta.mull_wr.is_some() && (meta.mull_wr_reliable == Some(false) || meta.mull_wr_n == Some(0))
}

/// 不可信时徽章写的原因（TS `mulliganAdvice` 的 `advKey` 三元链；最后一支兜住云端跨原型聚合）。
fn untrusted_reason_key(sample: bool, meta: &MetaStatEntry) -> &'static str {
    if sample {
        "overlay.mullSample"
    } else if meta.mull_keep_sliced == Some(false) {
        "overlay.mullAggregate"
    } else if meta.mull_keep_reliable != Some(true) || meta.mull_keep_n.is_none_or(|n| n == 0) {
        "overlay.mullLowSample"
    } else {
        "overlay.mullAggregate"
    }
}

/// `metaStats` 里这张牌的那一条（TS `metaOf`：按 `cardIdLookupKeys` 依次找第一个**存在**的键）。
fn meta_entry(meta: &Value, card_id: &str) -> Option<MetaStatEntry> {
    let map = meta.as_object()?;
    let hit = card_id_lookup_keys(card_id)
        .into_iter()
        .find_map(|key| map.get(key.as_str()))?;
    MetaStatEntry::deserialize(hit).ok()
}

/// 这张牌留牌率的来源（TS `metaSourceOf(id, 'mullKeep')`：依次找第一个有值的来源条目，取其 `mullKeep`）。
fn keep_source_of(sources: &Value, card_id: &str) -> Option<MetaStatSource> {
    let map = sources.as_object()?;
    card_id_lookup_keys(card_id)
        .into_iter()
        .find_map(|key| map.get(key.as_str()).filter(|v| v.is_object()))
        .and_then(|v| MetaStatSourceEntry::deserialize(v).ok())
        .and_then(|s| s.mull_keep)
}

/// 格的整段悬停提示（TS `mulligan.ts` 182：`setTip(widget, [c.name || c.cardId, advice.keepTitle].filter(Boolean)
/// .join(' · '))`）：卡名（空时用 cardId），有「留牌一句」时以 ` · ` 相接；两样都没有时 `None`。
fn cell_tip(c: &CardLiteVM, keep_line: Option<UiText>) -> Option<UiText> {
    let label = if c.name.is_empty() {
        c.card_id.as_str()
    } else {
        c.name.as_str()
    };
    let label = (!label.is_empty()).then(|| UiText::raw(label));
    match (label, keep_line) {
        (Some(label), Some(keep)) => Some(UiText::join(vec![label, keep], " · ")),
        (label, keep) => label.or(keep),
    }
}

/// 悬停提示的「留牌一句」（TS `mulligan.ts` `mulliganAdvice` 99–112 的 `keepTitle`）：
///
/// - 正文 `meta.keep`：`{mullKeep}` 留牌率、`{mullWr}` 留牌胜率（缺省写「—」），数值走 `overlayMetaNum`；
/// - 来源注记（`metaSampleSuffix(keepSource, { sliced })`）：换行接示例数据或云统计来源句；这一行同时写留牌率与留牌
///   胜率，两项有一项是从非切片总表补回的就不按切片标（IR-G1c-04），分支与卡组面板胜率行同一份
///   （[`crate::deck_panel::note_kind`] / [`crate::deck_panel::cloud_source_text`]）；
/// - 有样本数（非 0）时再接 ` · ` + `meta.sampleN`（原值，不压缩——格子头行那一份才压缩）。
fn keep_title(
    keep: f64,
    meta: &MetaStatEntry,
    source: Option<MetaStatSource>,
    sample: bool,
    constructed: Option<&CloudConstructedVM>,
) -> UiText {
    let mull_wr = meta.mull_wr.map_or_else(|| EMPTY_CELL.to_owned(), meta_num);
    let line = UiText::with_vars(
        "meta.keep",
        [
            ("mullKeep", UiText::raw(meta_num(keep))),
            ("mullWr", UiText::raw(mull_wr)),
        ],
    );
    let unsliced = meta.mull_keep_sliced == Some(false)
        || (meta.mull_wr.is_some() && meta.mull_wr_sliced == Some(false));
    let note = note_kind(
        source,
        unsliced.then_some(false),
        sample,
        constructed.is_some(),
    )
    .and_then(|kind| match kind {
        MetaNoteKind::Sample => Some(UiText::key("meta.sampleTag")),
        MetaNoteKind::Cloud => constructed.map(|src| cloud_source_text(src, true)),
        MetaNoteKind::CloudUnsliced => constructed.map(|src| cloud_source_text(src, false)),
    });
    let sample_n = meta.mull_keep_n.filter(|&n| n != 0);
    let wr_sample_n = meta.mull_wr.and(meta.mull_wr_n);
    let wr_low_sample = mulligan_wr_low_sample(meta);
    if note.is_none() && sample_n.is_none() && wr_sample_n.is_none() && !wr_low_sample {
        return line;
    }
    let mut parts = vec![line];
    if let Some(note) = note {
        parts.push(UiText::raw("\n"));
        parts.push(note);
    }
    if let Some(n) = sample_n {
        parts.push(UiText::raw(" · "));
        parts.push(UiText::with_vars(
            "meta.sampleN",
            [("n", UiText::raw(n.to_string()))],
        ));
    }
    if wr_sample_n.is_some() || wr_low_sample {
        parts.push(UiText::raw("\n"));
        parts.push(UiText::key("overlay.mullWrLabel"));
        if let Some(n) = wr_sample_n {
            parts.push(UiText::raw(" · "));
            parts.push(UiText::with_vars(
                "meta.sampleN",
                [("n", UiText::raw(n.to_string()))],
            ));
        }
        if wr_low_sample {
            parts.push(UiText::raw(" · "));
            parts.push(UiText::key("overlay.mullLowSample"));
        }
    }
    UiText::join(parts, "")
}

/// 百分数格（TS `` `${metaNum(v)}%` ``）。
fn pct_text(v: f64) -> UiText {
    UiText::raw(format!("{}%", meta_num(v)))
}

/// 数值展示（TS `overlayMetaNum`）：整数原样，否则四舍五入到一位小数。
fn meta_num(n: f64) -> String {
    if n.fract() == 0.0 {
        js_num(n)
    } else {
        js_num(js_round(n * 10.0) / 10.0)
    }
}

/// 大样本压缩成 1.2k / 3.4M（TS `compactCount`；样本量是整数，`Math.round` 不改值）。
fn compact_count(n: i64) -> String {
    let abs = n.unsigned_abs();
    let short = |v: f64, unit: &str| {
        let text = js_to_fixed(v, 1);
        format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
    };
    if abs >= 1_000_000 {
        short(n as f64 / 1_000_000.0, "M")
    } else if abs >= 1000 {
        short(n as f64 / 1000.0, "k")
    } else {
        n.to_string()
    }
}

/// JS `String(n)`：整数不带 `.0`、小数取最短往返表示（Rust `f64` 的 `Display` 同口径）；`-0` 写 `0`。
fn js_num(x: f64) -> String {
    if x == 0.0 {
        return "0".to_owned();
    }
    if x.is_nan() {
        return "NaN".to_owned();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    format!("{x}")
}

/// JS `Math.round`：恰好一半时朝 +∞（Rust `round` 是远离 0）。
fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let floor = x.floor();
    if x - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/* ═════════════════════════ O-07d 对手手牌标记层 ═════════════════════════ */

/// 拥挤口径（TS `oppHandMarkerCompact`）：≥7 张时相邻两张牌只隔约 4vh，带卡名或角标的胶囊会把邻居整枚盖住。
const MARKER_COMPACT_AT: usize = 7;

/// 久持阈值（TS `OPP_HAND_AGED_TURNS`，单位游戏回合）。
const OPP_HAND_AGED_TURNS: i64 = 4;

/// 卡名宽度预算，单位半字（TS `oppHandMarkerName` 的 `budget = 4`：全宽字记 1、其余记 0.5）。
const MARKER_NAME_BUDGET_HALVES: u32 = 8;

/// 对手手牌标记层的胶囊内容（TS `renderOppHandMarkers` 里与几何无关的部分）。显隐门由调用方先看。
pub(crate) fn opp_hand_markers_vm(hand: &[OppHandCardVM]) -> OppHandMarkersVM {
    let compact = hand.len() >= MARKER_COMPACT_AT;
    OppHandMarkersVM {
        compact,
        chips: hand.iter().map(|c| marker_chip(c, compact)).collect(),
    }
}

/// 一枚胶囊（TS `buildMarkerChip`）。拥挤态：已知牌只留回合与宝石，未知牌只留回合与来源；
/// 卡名、预备、增益与已知牌的来源角标都进悬停提示（D2-07 / IR2-F-02）。
fn marker_chip(c: &OppHandCardVM, compact: bool) -> OppHandMarkerChipVM {
    // 身份已知：cardId 与卡名都有才算（TS `oppHandKnown`，按 JS 真值，空串不算）
    let known_name = c
        .card_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .and(c.name.as_deref())
        .filter(|name| !name.is_empty());
    let known = known_name.is_some();
    OppHandMarkerChipVM {
        turn: marker_turn(c),
        badge: marker_badge(c).filter(|_| !(compact && known)),
        prepared: (c.prepared == Some(true) && !compact).then_some(true),
        cost: known.then_some(c.cost.unwrap_or(0)),
        name: known_name.filter(|_| !compact).map(marker_name),
        buffs: c
            .buffs
            .as_ref()
            .filter(|b| !b.is_empty() && !compact)
            .map(|b| i64::try_from(b.len()).unwrap_or(i64::MAX)),
        // TS `oppHandAged`：缺省（刚入手 / 无 tag）按 0 计
        aged: (c.turns_in_hand.unwrap_or(0) >= OPP_HAND_AGED_TURNS).then_some(true),
        round: marker_round(c),
    }
}

/// 入手的游戏回合（r14；TS `oppHandMarkerTurn` 的 `{ kind: 'turn', round }`，键值表「入手回合」行用它，
/// `oppHandMarkers.ts` `chipTipRows` 72–75）：与 [`marker_turn`] 同一判定，调度期缺省。
fn marker_round(c: &OppHandCardVM) -> Option<i64> {
    (c.origin != OppHandOrigin::Start && c.opening_coin != Some(true) && c.turn > 0)
        .then(|| game_round(c.turn))
}

/// 来源角标（TS `sourceIcon`）：偷取优先于锻造、礼品与生成。
fn marker_badge(c: &OppHandCardVM) -> Option<OppHandMarkerBadge> {
    if c.stolen == Some(true) {
        Some(OppHandMarkerBadge::Stolen)
    } else if c.forged == Some(true) {
        Some(OppHandMarkerBadge::Forged)
    } else if c.gift == Some(true) {
        Some(OppHandMarkerBadge::Gift)
    } else if c.origin == OppHandOrigin::Created && c.opening_coin != Some(true) {
        Some(OppHandMarkerBadge::Created)
    } else {
        None
    }
}

/// 左端入手回合（TS `oppHandMarkerTurn`）：起手与回合标签还没落的牌（`turn <= 0`）归调度期，写「回合 0」是假精度；
/// 其余写游戏回合（TURN 是半回合，过 [`game_round`]）。后手幸运币不写回合（空文案）：胶囊只留卡名，来源在悬停提示里。
fn marker_turn(c: &OppHandCardVM) -> UiText {
    if c.opening_coin == Some(true) {
        return UiText::default();
    }
    match marker_round(c) {
        None => UiText::key("overlay.oppHandMarkMull"),
        Some(round) => UiText::with_vars(
            "overlay.oppHandMarkTurn",
            [("n", UiText::raw(round.to_string()))],
        ),
    }
}

/// 胶囊上的卡名缩写（TS `oppHandMarkerName`）：按全宽字记 1、其余记 0.5 的宽度预算裁剪（中文四字、英文八字符
/// 各自正好用满），裁过补省略号；至少留一个字。
fn marker_name(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut used = 0_u32;
    let mut cut = 0_usize;
    for &ch in &chars {
        let w = if marker_wide(ch) { 2 } else { 1 };
        if used + w > MARKER_NAME_BUDGET_HALVES {
            break;
        }
        used += w;
        cut += 1;
    }
    if cut >= chars.len() {
        return name.to_owned();
    }
    let mut out: String = chars[..cut.max(1)].iter().collect();
    out.push('…');
    out
}

/// 全宽区间（TS 同一张字符类：谚文字母 / CJK 统一表意文字与假名 / 谚文音节 / 兼容表意文字 / 竖排与全角标点）。
/// BMP 外的字符（代理对）不在任何区间里，按半宽算——与 TS 不带 `u` 标志的正则逐码元比对同口径。
fn marker_wide(ch: char) -> bool {
    matches!(
        ch,
        '\u{1100}'..='\u{115F}'
            | '\u{2E80}'..='\u{A4CF}'
            | '\u{AC00}'..='\u{D7A3}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FE30}'..='\u{FE4F}'
            | '\u{FF00}'..='\u{FF60}'
            | '\u{FFE0}'..='\u{FFE6}'
    )
}

/* ═════════════════════════ O-07g 主播遮罩窗口 ═════════════════════════ */

/// 默认档遮罩显示时长（TS `STREAMER_MASK_SHOW_MS`）：对局开始起约 20 秒，覆盖 VS 加载画面。
const STREAMER_MASK_SHOW_MS: i64 = 20_000;

/// 主播遮罩主贴片的窗口起点（TS `noteStreamerGameFlow` 的帧间状态，宿主版）。
///
/// TS 的四个动作在这里的对应：
///
/// - `set`（对局开始）：起点取本局开始的墙钟，由引擎在 `CREATE_GAME` 时记（`Tracker::game_start_wall`），不在这里存；
/// - `reset`（对局中途把主播模式由关切开）：[`Self::observe`] 在设置下发时记下那一刻；
/// - `clear`（离局）：[`Self::mask_until`] 局外恒 `None`；
/// - `keep`：其余情形不动。首次下发不算「中途打开」（TS `lastStreamerModeOn === null`），关掉开关也不清起点。
///
/// 两个起点取较晚的那个：中途打开早于本局开始（上一局或局外打开的）时自然让位给本局开始。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StreamerMaskClock {
    /// 上次下发的开关值；`None` = 还没下发过
    last_on: Option<bool>,
    /// 最近一次由关切开的时刻（epoch ms）
    switched_on_at: Option<i64>,
}

impl StreamerMaskClock {
    /// 设置下发时调（引擎的 `apply_settings`）：开关由关切开才读一次时钟。
    pub fn observe(&mut self, streamer_mode: bool, now: impl FnOnce() -> i64) {
        if streamer_mode && self.last_on == Some(false) {
            self.switched_on_at = Some(now());
        }
        self.last_on = Some(streamer_mode);
    }

    /// `GameVM.streamerMaskUntil`：主播模式开着且对局中才给；起点取本局开始（`game_start_wall`，0 = 未知）与
    /// 最近一次中途打开两者较晚的那个，加 20 秒。纯比较，不读时钟。
    #[must_use]
    pub fn mask_until(
        &self,
        in_game: bool,
        streamer_mode: bool,
        game_start_wall: i64,
    ) -> Option<i64> {
        if !in_game || !streamer_mode {
            return None;
        }
        let game_start = (game_start_wall > 0).then_some(game_start_wall);
        let start = game_start.into_iter().chain(self.switched_on_at).max()?;
        Some(start.saturating_add(STREAMER_MASK_SHOW_MS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{CardBuffVM, PossibleCardVM};
    use serde_json::json;

    /* ───────── O-04：候选排序与截断（平移 `overlayCounters.test.ts` 的 mulliganOfferCards 三条） ───────── */

    fn lite(card_id: &str, name: &str, cost: i64, pos: Option<i64>) -> CardLiteVM {
        CardLiteVM {
            card_id: card_id.to_string(),
            name: name.to_string(),
            cost,
            pos,
            ..CardLiteVM::default()
        }
    }

    fn ids(cards: &[&CardLiteVM]) -> Vec<String> {
        cards.iter().map(|c| c.card_id.clone()).collect()
    }

    #[test]
    fn offer_drops_coin_sorts_by_pos_and_clamps_to_four() {
        let hand = [
            lite("GAME_005", "幸运币", 0, None),
            lite("A1", "甲", 1, Some(2)),
            lite("B2", "乙", 2, Some(1)),
            lite("C3", "丙", 3, Some(3)),
        ];
        assert_eq!(ids(&mulligan_offer_cards(&hand)), ["B2", "A1", "C3"]);
        // 没有 pos 时按费用排
        let by_cost = [
            lite("C3", "丙", 3, None),
            lite("A1", "甲", 1, None),
            lite("B2", "乙", 2, None),
        ];
        assert_eq!(ids(&mulligan_offer_cards(&by_cost)), ["A1", "B2", "C3"]);
        // 4 张原样、5 张截到 4、去币后不足 3 张不出
        let four = [
            lite("A1", "甲", 1, None),
            lite("B2", "乙", 2, None),
            lite("C3", "丙", 3, None),
            lite("D4", "丁", 4, None),
        ];
        assert_eq!(mulligan_offer_cards(&four).len(), 4);
        let mut five = four.to_vec();
        five.push(lite("E5", "戊", 0, Some(1)));
        assert_eq!(ids(&mulligan_offer_cards(&five)), ["E5", "A1", "B2", "C3"]);
        let short = [
            lite("GAME_005", "幸运币", 0, None),
            lite("A1", "甲", 1, None),
            lite("B2", "乙", 2, None),
        ];
        assert!(mulligan_offer_cards(&short).is_empty());
    }

    /* ───────── O-04：逐格评分（`mulliganAdvice` 的各分支） ───────── */

    fn three() -> Vec<CardLiteVM> {
        vec![
            lite("A1", "甲", 1, Some(1)),
            lite("B2", "乙", 2, Some(2)),
            lite("C3", "丙", 3, Some(3)),
        ]
    }

    fn stage(meta: &Value, sources: &Value, sample: bool, aggregate: bool) -> MulliganStageVM {
        mulligan_stage_vm(&MulliganStageInput {
            hand: &three(),
            meta,
            sources,
            sample,
            cloud_aggregate: aggregate,
            cloud: None,
        })
        .expect("三张候选应出舞台")
    }

    fn reliable(keep: f64) -> Value {
        json!({ "mullKeep": keep, "mullKeepN": 80, "mullKeepReliable": true })
    }

    /// `overlayCounters`：mullKeepTone 55 → high、45 → low、50 → mid；可信时徽章给建议、keep 的格子带推荐色阶。
    #[test]
    fn trusted_cells_follow_the_55_45_tone() {
        let meta = json!({ "A1": reliable(55.0), "B2": reliable(45.0), "C3": reliable(50.0) });
        let vm = stage(&meta, &Value::Null, false, false);
        let tones: Vec<Option<MulliganAdvice>> = vm.cards.iter().map(|c| c.tone).collect();
        assert_eq!(
            tones,
            [
                Some(MulliganAdvice::Keep),
                Some(MulliganAdvice::Swap),
                Some(MulliganAdvice::Mid)
            ]
        );
        let advice: Vec<Option<&str>> = vm.cards.iter().map(|c| c.advice.key.as_deref()).collect();
        assert_eq!(
            advice,
            [
                Some("overlay.mullAdvKeep"),
                Some("overlay.mullAdvSwap"),
                Some("overlay.mullAdvMid")
            ]
        );
        assert!(vm.cards.iter().all(|c| c.trusted && !c.low_sample));
        assert_eq!(vm.cards[0].keep_text, UiText::raw("55%"));
        assert_eq!(vm.cards[0].keep_pct, Some(55.0));
        // 没有留牌胜率：格子写占位
        assert_eq!(vm.cards[0].wr_text, UiText::raw("—"));
        assert_eq!(vm.cards[0].keep_wr, None);
    }

    /// `mullKeepAdviceTrusted` 的四条否决与 `advKey` 三元链：演示 → 示例；非切片补回 → 聚合数据；
    /// 未标可靠 / 无样本数 → 样本不足；云端跨原型聚合 → 聚合数据。不可信时数值照常、挂 ○、不给色阶。
    #[test]
    fn untrusted_cells_name_the_reason() {
        let one = |entry: Value, sources: Value, sample: bool, aggregate: bool| {
            let meta = json!({ "A1": entry });
            stage(&meta, &sources, sample, aggregate).cards[0].clone()
        };
        let c = one(reliable(60.0), Value::Null, true, false);
        assert_eq!(c.advice, UiText::key("overlay.mullSample"));
        assert!(!c.trusted && c.low_sample && c.tone.is_none());
        assert_eq!(c.keep_text, UiText::raw("60%"), "不可信时数值照常显示");

        let mut sliced = reliable(60.0);
        sliced["mullKeepSliced"] = json!(false);
        let c = one(sliced, Value::Null, false, false);
        assert_eq!(c.advice, UiText::key("overlay.mullAggregate"));

        let mut unreliable = reliable(60.0);
        unreliable["mullKeepReliable"] = json!(false);
        assert_eq!(
            one(unreliable, Value::Null, false, false).advice,
            UiText::key("overlay.mullLowSample")
        );
        let no_n = json!({ "mullKeep": 60.0, "mullKeepReliable": true });
        assert_eq!(
            one(no_n, Value::Null, false, false).advice,
            UiText::key("overlay.mullLowSample")
        );

        // 跨原型聚合只否决云端来源的留牌率；本地来源照样可信
        let cloud = json!({ "A1": { "mullKeep": "cloud" } });
        let c = one(reliable(60.0), cloud, false, true);
        assert_eq!(c.advice, UiText::key("overlay.mullAggregate"));
        assert!(!c.trusted);
        let local = json!({ "A1": { "mullKeep": "local" } });
        let c = one(reliable(60.0), local, false, true);
        assert!(c.trusted, "{c:?}");
        assert_eq!(c.tone, Some(MulliganAdvice::Keep));
    }

    /// 无留牌数据：无统计、两格占位、不挂 ○；样本量头行只看 mullKeepN（有一格有就都出头行）。
    #[test]
    fn cells_without_keep_data_and_the_sample_head() {
        let meta = json!({
            "A1": { "mullKeepN": 12_345, "mullWr": 50.0 },
            "B2": { "mullKeep": 52.25, "mullWr": 61.04, "mullKeepN": 0, "mullKeepReliable": true },
        });
        let vm = stage(&meta, &Value::Null, false, false);
        assert!(vm.with_head);
        let a = &vm.cards[0];
        assert_eq!(a.advice, UiText::key("overlay.mullNoData"));
        assert!(!a.trusted && !a.low_sample);
        assert_eq!(
            (a.keep_pct, a.keep_wr),
            (None, None),
            "没有留牌率时胜率也不上屏"
        );
        assert_eq!(a.keep_text, UiText::raw("—"));
        assert_eq!(
            a.sample,
            Some(UiText::with_vars(
                "meta.sampleN",
                [("n", UiText::raw("12.3k"))]
            ))
        );
        // 样本数 0 不算有样本量；数值一位小数
        let b = &vm.cards[1];
        assert_eq!(b.sample, None);
        assert_eq!(b.keep_text, UiText::raw("52.3%"));
        assert_eq!(b.wr_text, UiText::raw("61%"));
        assert_eq!(b.advice, UiText::key("overlay.mullLowSample"));
        // 第三格无任何数据
        assert_eq!(vm.cards[2].sample, None);
        // 整份没有样本量：不出头行
        let bare = stage(
            &json!({ "A1": { "mullKeep": 60.0 } }),
            &Value::Null,
            false,
            false,
        );
        assert!(!bare.with_head);
    }

    /// 真机缺陷 #9：整排没有留牌率时写明原因——没有构筑摘要 = 云端数据未取得；有摘要 = 未收录这几张；
    /// 有一格有留牌率就不给（逐格徽章已能说明）。四格本身照旧按「无统计」给，收起与否归渲染层。
    #[test]
    fn wp18_whole_row_without_keep_names_the_reason() {
        let empty = stage(&Value::Null, &Value::Null, false, false);
        assert_eq!(empty.miss, Some(UiText::key("overlay.mullMissCloud")));
        assert!(empty
            .cards
            .iter()
            .all(|c| c.keep_pct.is_none() && c.advice == UiText::key("overlay.mullNoData")));
        let cloud = json!({ "constructed": {
            "source": "Firestone", "format": "wild", "rank": "legend", "time": "last-patch",
            "aggregate": true,
        }});
        let hand = three();
        let uncovered = mulligan_stage_vm(&MulliganStageInput {
            hand: &hand,
            meta: &json!({ "ZZZ_999": { "mullKeep": 50.0 } }),
            sources: &Value::Null,
            sample: false,
            cloud_aggregate: true,
            cloud: Some(&cloud),
        })
        .expect("三张候选应出舞台");
        assert_eq!(uncovered.miss, Some(UiText::key("overlay.mullMissCards")));
        let one = stage(
            &json!({ "B2": { "mullKeep": 52.0 } }),
            &Value::Null,
            false,
            false,
        );
        assert_eq!(one.miss, None, "有一格有留牌率就不给整排原因");
        // 序列化：缺省时不出键（热帧与旧夹具不变）
        let v = serde_json::to_value(&one).expect("序列化");
        assert!(v.get("miss").is_none(), "{v}");
    }

    /// `metaOf` / `metaSourceOf` 的多键回查：CORE_ / 去前缀的键都能命中；来源取第一个有值的条目。
    #[test]
    fn meta_lookup_uses_card_id_lookup_keys() {
        let meta = json!({ "CORE_A1": reliable(58.0) });
        assert_eq!(
            meta_entry(&meta, "A1").and_then(|m| m.mull_keep),
            Some(58.0)
        );
        let meta = json!({ "A1": reliable(42.0) });
        assert_eq!(
            meta_entry(&meta, "CORE_A1").and_then(|m| m.mull_keep),
            Some(42.0)
        );
        assert_eq!(meta_entry(&Value::Null, "A1"), None);
        let sources = json!({ "CORE_A1": null, "A1": { "mullKeep": "cloud" } });
        assert_eq!(
            keep_source_of(&sources, "CORE_A1"),
            Some(MetaStatSource::Cloud)
        );
        assert_eq!(
            keep_source_of(&json!({ "A1": { "wr": "cloud" } }), "A1"),
            None
        );
        assert_eq!(keep_source_of(&Value::Null, "A1"), None);
    }

    /// `overlayMetaNum` / `compactCount` / `toFixed(1)` 的口径（JS 平局朝绝对值大的一侧）。
    #[test]
    fn number_formats_match_ts() {
        assert_eq!(meta_num(55.0), "55");
        assert_eq!(meta_num(52.25), "52.3");
        assert_eq!(meta_num(61.04), "61");
        assert_eq!(meta_num(0.05), "0.1");
        assert_eq!(compact_count(999), "999");
        assert_eq!(compact_count(1000), "1k");
        assert_eq!(compact_count(1250), "1.3k");
        assert_eq!(compact_count(12_345), "12.3k");
        assert_eq!(compact_count(1_500_000), "1.5M");
        assert_eq!(compact_count(2_000_000), "2M");
        // `toFixed(1)` 恰好一半取大（逐值用例在 hm-contract `jsfmt::tests`）：2250 → 2.25 → 2.3k（Rust `{:.1}` 会写 2.2k）
        assert_eq!(compact_count(2_250), "2.3k");
    }

    /* ───────── O-07d：胶囊（平移 `overlayOppHandMarkersDom` / `overlayOppHandDenseDom` / `overlayCounters`） ───────── */

    fn opp_card(turn: i64, origin: OppHandOrigin) -> OppHandCardVM {
        OppHandCardVM {
            turn,
            origin,
            ..OppHandCardVM::default()
        }
    }

    fn known(mut c: OppHandCardVM, id: &str, name: &str, cost: i64) -> OppHandCardVM {
        c.card_id = Some(id.to_string());
        c.name = Some(name.to_string());
        c.cost = Some(cost);
        c
    }

    fn turn_text(n: &str) -> UiText {
        UiText::with_vars("overlay.oppHandMarkTurn", [("n", UiText::raw(n))])
    }

    /// 「oppHandMarkerTurn / oppHandMarkerName：调度期口径与卡名宽度预算」逐条平移。
    #[test]
    fn marker_turn_and_name_budget() {
        let mull = UiText::key("overlay.oppHandMarkMull");
        assert_eq!(marker_turn(&opp_card(0, OppHandOrigin::Start)), mull);
        assert_eq!(marker_turn(&opp_card(0, OppHandOrigin::Created)), mull);
        // 起手牌即使 turn 落了也不写回合
        assert_eq!(marker_turn(&opp_card(4, OppHandOrigin::Start)), mull);
        // TURN tag 是半回合：5 → 第 3 回合
        assert_eq!(
            marker_turn(&opp_card(5, OppHandOrigin::Drawn)),
            turn_text("3")
        );

        assert_eq!(marker_name("火球术"), "火球术");
        assert_eq!(marker_name("炉石传说"), "炉石传说");
        assert_eq!(marker_name("Fireball"), "Fireball");
        assert_eq!(marker_name("暴风城勇士"), "暴风城勇…");
        assert_eq!(marker_name("Twisting Nether"), "Twisting…");
        // 混排：两个汉字（2）+ 四个字母（2）正好用满
        assert_eq!(marker_name("火球Bolt"), "火球Bolt");
        assert_eq!(marker_name("火球Bolts"), "火球Bolt…");
    }

    /// 后手幸运币的胶囊：不出回合标签（空文案）、不出入手回合与「生成」角标，身份已知照常给宝石与卡名。
    #[test]
    fn opening_coin_chip_has_no_turn_label() {
        let mut coin = known(opp_card(3, OppHandOrigin::Created), "GAME_005", "幸运币", 0);
        coin.opening_coin = Some(true);
        assert_eq!(marker_turn(&coin), UiText::default());
        let vm = opp_hand_markers_vm(&[coin.clone(), opp_card(5, OppHandOrigin::Drawn)]);
        let chip = &vm.chips[0];
        assert_eq!(chip.turn, UiText::default());
        assert_eq!(
            serde_json::to_value(&chip.turn).expect("胶囊文案"),
            serde_json::json!({}),
            "线上是空对象，界面渲染成空串"
        );
        assert_eq!((chip.round, chip.badge), (None, None));
        assert_eq!((chip.cost, chip.name.as_deref()), (Some(0), Some("幸运币")));
        assert_eq!(vm.chips[1].turn, turn_text("3"), "其余胶囊照常写回合");
        // 同一张币在调度期（回合标签未落）也一样
        coin.turn = 0;
        assert_eq!(marker_turn(&coin), UiText::default());
    }

    /// r14 `OppHandMarkerChipVM.round`：TS `oppHandMarkers.ts` `chipTipRows` 72–75（`turn.kind === 'turn'` 才出「入手
    /// 回合」行，值 `fmt('overlay.turn', { n: turn.round })`）——与胶囊左端 `oppHandMarkerTurn` 同一个数、同一判定。
    #[test]
    fn marker_round_matches_the_chip_turn() {
        assert_eq!(marker_round(&opp_card(0, OppHandOrigin::Created)), None);
        assert_eq!(marker_round(&opp_card(4, OppHandOrigin::Start)), None);
        assert_eq!(marker_round(&opp_card(5, OppHandOrigin::Drawn)), Some(3));
        assert_eq!(marker_round(&opp_card(2, OppHandOrigin::Created)), Some(1));
        let vm = opp_hand_markers_vm(&[
            opp_card(0, OppHandOrigin::Start),
            opp_card(5, OppHandOrigin::Drawn),
        ]);
        let rounds: Vec<Option<i64>> = vm.chips.iter().map(|c| c.round).collect();
        assert_eq!(rounds, [None, Some(3)]);
        assert_eq!(
            vm.chips[1].turn,
            turn_text("3"),
            "胶囊文字与 round 同一个数"
        );
    }

    /// r14 `MulliganStageCardVM.tip`：TS `mulligan.ts` 182 的 `[c.name || c.cardId, keepTitle].join(' · ')`，其中
    /// keepTitle 照 `mulliganAdvice` 99–112——`fmt('meta.keep', { mullKeep, mullWr })` +
    /// `metaSampleSuffix(keepSource, { sliced })` + ` · ` 样本 N。
    #[test]
    fn tip_carries_name_keep_line_source_note_and_sample() {
        let keep_line = |keep: &str, wr: &str| {
            UiText::with_vars(
                "meta.keep",
                [("mullKeep", UiText::raw(keep)), ("mullWr", UiText::raw(wr))],
            )
        };
        let sample_n = |n: &str| UiText::with_vars("meta.sampleN", [("n", UiText::raw(n))]);
        let one = |entry: Value, sources: Value, sample: bool, cloud: Option<&Value>| {
            let meta = json!({ "A1": entry });
            mulligan_stage_vm(&MulliganStageInput {
                hand: &three(),
                meta: &meta,
                sources: &sources,
                sample,
                cloud_aggregate: false,
                cloud,
            })
            .expect("三张候选应出舞台")
            .cards[0]
                .tip
                .clone()
        };
        // 第一格是「甲」：卡名在前，` · ` 接留牌一句
        let named = |keep: UiText| Some(UiText::join(vec![UiText::raw("甲"), keep], " · "));

        // 本地来源、无样本数：只有正文；没有留牌胜率写「—」
        assert_eq!(
            one(
                json!({ "mullKeep": 61.5 }),
                json!({ "A1": { "mullKeep": "local" } }),
                false,
                None
            ),
            named(keep_line("61.5", "—"))
        );
        // 演示数据（来源缺省 + 整表示例）：换行接示例注记，再接样本 N（原值 12345，不压缩成 12.3k）
        assert_eq!(
            one(
                json!({ "mullKeep": 52.25, "mullWr": 61.04, "mullKeepN": 12_345 }),
                Value::Null,
                true,
                None
            ),
            named(UiText::join(
                vec![
                    keep_line("52.3", "61"),
                    UiText::raw("\n"),
                    UiText::key("meta.sampleTag"),
                    UiText::raw(" · "),
                    sample_n("12345"),
                ],
                ""
            ))
        );
        // 样本数 0 不写样本段
        assert_eq!(
            one(
                json!({ "mullKeep": 55.0, "mullKeepN": 0 }),
                Value::Null,
                false,
                None
            ),
            named(keep_line("55", "—"))
        );

        // 留牌率与留牌胜率的样本数独立；可靠的留牌建议仍需揭示胜率样本不足。
        assert_eq!(
            one(
                json!({ "mullKeep": 55.0, "mullWr": 60.0, "mullWrN": 9, "mullWrReliable": false }),
                Value::Null,
                false,
                None
            ),
            named(UiText::join(
                vec![
                    keep_line("55", "60"),
                    UiText::raw("\n"),
                    UiText::key("overlay.mullWrLabel"),
                    UiText::raw(" · "),
                    sample_n("9"),
                    UiText::raw(" · "),
                    UiText::key("overlay.mullLowSample"),
                ],
                ""
            ))
        );

        // 云端来源：来源句与卡组面板胜率行同一份（`cloud_source_text`），按切片标记决定带不带切片
        let cloud = json!({ "constructed": {
            "source": "Firestone", "format": "standard", "rank": "legend", "time": "last-patch",
            "aggregate": false, "coinPlay": "coin",
        }});
        let src: CloudConstructedVM =
            serde_json::from_value(cloud["constructed"].clone()).expect("构筑摘要");
        let cloud_src = json!({ "A1": { "mullKeep": "cloud" } });
        let titled = |sliced_note: UiText| {
            named(UiText::join(
                vec![keep_line("58", "51"), UiText::raw("\n"), sliced_note],
                "",
            ))
        };
        assert_eq!(
            one(
                json!({ "mullKeep": 58.0, "mullWr": 51.0 }),
                cloud_src.clone(),
                false,
                Some(&cloud)
            ),
            titled(cloud_source_text(&src, true))
        );
        // 留牌胜率从非切片总表补回（mullWrSliced: false）：整行不带切片（IR-G1c-04）
        assert_eq!(
            one(
                json!({ "mullKeep": 58.0, "mullWr": 51.0, "mullWrSliced": false }),
                cloud_src.clone(),
                false,
                Some(&cloud)
            ),
            titled(cloud_source_text(&src, false))
        );
        // 没有留牌胜率时 mullWrSliced 不算数
        assert_eq!(
            one(
                json!({ "mullKeep": 58.0, "mullWrSliced": false }),
                cloud_src.clone(),
                false,
                Some(&cloud)
            ),
            named(UiText::join(
                vec![
                    keep_line("58", "—"),
                    UiText::raw("\n"),
                    cloud_source_text(&src, true),
                ],
                ""
            ))
        );
        // 云端来源但没有构筑摘要（云统计关着）：不挂来源句
        assert_eq!(
            one(json!({ "mullKeep": 58.0 }), cloud_src, false, None),
            named(keep_line("58", "—"))
        );
        // 没有留牌率：只有卡名（TS 的 keepTitle 只在 `mullKeep != null` 的分支里赋值，`filter(Boolean)` 滤掉）
        assert_eq!(
            one(json!({ "mullKeepN": 80 }), Value::Null, false, None),
            Some(UiText::raw("甲"))
        );
        // 卡名空时用 cardId；两样都空且没有留牌一句时不给
        let nameless = lite("X9", "", 1, None);
        assert_eq!(cell_tip(&nameless, None), Some(UiText::raw("X9")));
        assert_eq!(
            cell_tip(&nameless, Some(keep_line("50", "—"))),
            Some(UiText::join(
                vec![UiText::raw("X9"), keep_line("50", "—")],
                " · "
            ))
        );
        let blank = lite("", "", 1, None);
        assert_eq!(cell_tip(&blank, None), None);
        assert_eq!(
            cell_tip(&blank, Some(keep_line("50", "—"))),
            Some(keep_line("50", "—"))
        );
    }

    /// `overlayOppHandMarkersDom`「逐张胶囊……」③ 的胶囊内容：5 张（起手已知 / 抽到已知 / 生成带候选池 /
    /// 偷走的 / 无 pos 且久持带增益），非拥挤态。
    #[test]
    fn chips_match_the_dom_contract() {
        let mut created = opp_card(7, OppHandOrigin::Created);
        created.pos = Some(3);
        created.creator_card_id = Some("CRE".to_string());
        created.possible_cards = Some(vec![PossibleCardVM {
            card_id: "P1".to_string(),
            name: "导弹".to_string(),
            cost: 5,
        }]);
        let mut stolen = known(opp_card(9, OppHandOrigin::Drawn), "D", "奥术飞弹", 1);
        stolen.stolen = Some(true);
        let mut aged = opp_card(3, OppHandOrigin::Drawn);
        aged.turns_in_hand = Some(6);
        aged.buffs = Some(vec![CardBuffVM {
            card_id: "BF".to_string(),
            name: "强化".to_string(),
        }]);
        let hand = [
            known(opp_card(0, OppHandOrigin::Start), "A", "火球术", 4),
            known(opp_card(5, OppHandOrigin::Drawn), "B", "暴风城勇士", 7),
            created,
            stolen,
            aged,
        ];
        let vm = opp_hand_markers_vm(&hand);
        assert!(!vm.compact);
        assert_eq!(vm.chips.len(), 5);
        let [start, drawn, created, stolen, aged] = &vm.chips[..] else {
            panic!("5 枚胶囊");
        };
        assert_eq!(start.turn, UiText::key("overlay.oppHandMarkMull"));
        assert_eq!(
            (start.cost, start.name.as_deref(), start.badge),
            (Some(4), Some("火球术"), None)
        );
        assert_eq!(drawn.turn, turn_text("3"));
        assert_eq!(
            (drawn.cost, drawn.name.as_deref()),
            (Some(7), Some("暴风城勇…"))
        );
        assert_eq!(created.turn, turn_text("4"));
        assert_eq!(
            (created.cost, created.name.as_deref()),
            (None, None),
            "未知生成牌不得标成已知"
        );
        assert_eq!(created.badge, Some(OppHandMarkerBadge::Created));
        assert_eq!(stolen.badge, Some(OppHandMarkerBadge::Stolen));
        assert_eq!(stolen.name.as_deref(), Some("奥术飞弹"));
        assert_eq!((aged.buffs, aged.aged), (Some(1), Some(true)));
        assert_eq!((aged.cost, aged.badge), (None, None));
        assert!(vm.chips[..4].iter().all(|c| c.aged.is_none()));
    }

    /// `overlayOppHandDenseDom`：≥7 张进拥挤态——已知牌只留回合 + 宝石，未知生成牌只留回合 + 来源；
    /// 6 张时照常带卡名、预备与增益角标。
    #[test]
    fn compact_hand_keeps_turn_and_gem_or_source() {
        let mut rich = known(opp_card(5, OppHandOrigin::Drawn), "K", "血法师萨尔诺斯", 2);
        rich.forged = Some(true);
        rich.prepared = Some(true);
        rich.buffs = Some(vec![CardBuffVM::default()]);
        let mut gift = opp_card(6, OppHandOrigin::Created);
        gift.gift = Some(true);
        let filler = || opp_card(2, OppHandOrigin::Drawn);
        let hand_of = |n: usize| {
            let mut hand = vec![rich.clone(), gift.clone()];
            hand.resize_with(n, filler);
            hand
        };

        let six = opp_hand_markers_vm(&hand_of(6));
        assert!(!six.compact);
        let k = &six.chips[0];
        assert_eq!(k.name.as_deref(), Some("血法师萨…"));
        assert_eq!(
            (k.badge, k.prepared, k.buffs),
            (Some(OppHandMarkerBadge::Forged), Some(true), Some(1))
        );

        for n in [7, 9, 12] {
            let vm = opp_hand_markers_vm(&hand_of(n));
            assert!(vm.compact, "{n} 张应进拥挤态");
            let k = &vm.chips[0];
            assert_eq!(k.cost, Some(2), "拥挤态已知牌留宝石");
            assert_eq!(
                (k.name.as_deref(), k.badge, k.prepared, k.buffs),
                (None, None, None, None),
                "拥挤态已知牌只留回合 + 宝石：{k:?}"
            );
            let g = &vm.chips[1];
            assert_eq!(
                g.badge,
                Some(OppHandMarkerBadge::Gift),
                "未知牌的来源是它唯一的信息"
            );
            assert_eq!(g.cost, None);
        }
    }

    /// `oppHandAged`：满 4 回合才算久持，缺 turnsInHand 按 0 计；`oppHandKnown`：cardId 与卡名齐全才算已知。
    #[test]
    fn aged_and_known_thresholds() {
        let aged_of = |t: Option<i64>| {
            let mut c = opp_card(3, OppHandOrigin::Drawn);
            c.turns_in_hand = t;
            marker_chip(&c, false).aged
        };
        assert_eq!(aged_of(None), None);
        assert_eq!(aged_of(Some(0)), None);
        assert_eq!(aged_of(Some(3)), None);
        assert_eq!(aged_of(Some(4)), Some(true));
        assert_eq!(aged_of(Some(9)), Some(true));

        let mut id_only = opp_card(3, OppHandOrigin::Drawn);
        id_only.card_id = Some("EX1_277".to_string());
        id_only.cost = Some(1);
        assert_eq!(
            marker_chip(&id_only, false).cost,
            None,
            "只有 cardId 没卡名算未知"
        );
        let mut name_only = opp_card(3, OppHandOrigin::Drawn);
        name_only.name = Some("奥术飞弹".to_string());
        assert_eq!(marker_chip(&name_only, false).name, None);
        let empty = known(opp_card(3, OppHandOrigin::Drawn), "", "奥术飞弹", 1);
        assert_eq!(
            marker_chip(&empty, false).cost,
            None,
            "空串 cardId 按 JS 真值不算"
        );
        // 已知但没有费用：宝石写 0（TS `c.cost ?? 0`）
        let mut no_cost = known(opp_card(3, OppHandOrigin::Drawn), "X", "某牌", 0);
        no_cost.cost = None;
        assert_eq!(marker_chip(&no_cost, false).cost, Some(0));
    }

    /* ───────── O-07g：主播遮罩（平移 `sharedModules`「IR-G3-02」的起点动作 / 窗口期） ───────── */

    #[test]
    fn streamer_mask_start_reset_clear_keep() {
        let mut clock = StreamerMaskClock::default();
        // 首次下发不算「中途打开」（TS lastStreamerModeOn === null → keep / set）
        clock.observe(true, || panic!("首次下发不该读时钟"));
        // set：起点 = 本局开始；右开区间由渲染层按 now < until 判
        assert_eq!(clock.mask_until(true, true, 1_000), Some(21_000));
        // clear：离局恒无；主播模式关着也无
        assert_eq!(clock.mask_until(false, true, 1_000), None);
        assert_eq!(clock.mask_until(true, false, 1_000), None);
        // reset：对局中途由关切开，即使已过 20 秒也立即重新计时
        clock.observe(false, || panic!("关掉开关不读时钟"));
        clock.observe(true, || 50_000);
        assert_eq!(clock.mask_until(true, true, 1_000), Some(70_000));
        // keep：开着再下发一次不动
        clock.observe(true, || panic!("没有沿不读时钟"));
        assert_eq!(clock.mask_until(true, true, 1_000), Some(70_000));
        // 关掉开关不重置起点（只是暂时不给）
        clock.observe(false, || panic!("关掉开关不读时钟"));
        assert_eq!(clock.mask_until(true, false, 1_000), None);
        // 局外再打开、随后开下一局：本局开始晚于这次打开，起点让位给本局开始
        clock.observe(true, || 90_000);
        assert_eq!(clock.mask_until(false, true, 0), None);
        assert_eq!(clock.mask_until(true, true, 100_000), Some(120_000));
        // 同一局里又一次中途打开：晚于本局开始，重新计时
        clock.observe(false, || panic!("关掉开关不读时钟"));
        clock.observe(true, || 130_000);
        assert_eq!(clock.mask_until(true, true, 100_000), Some(150_000));
        // 本局开始未知、也没中途打开过：没有窗口（只剩常驻档）
        assert_eq!(StreamerMaskClock::default().mask_until(true, true, 0), None);
    }
}
