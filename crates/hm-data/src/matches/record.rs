//! 单条战绩的清洗、身份键与纯汇总（TS：`archive/electron-ts:src/main/stats.ts` 的 `sanitizeMatchRecord` /
//! `matchRecordKey` / `matchIdentityPayload` 一组，外加 `src/shared/matches.ts` 的纯函数）。
//!
//! # 身份键有三套，互不替代
//!
//! | 键 | 形状 | 谁用 |
//! | --- | --- | --- |
//! | `sourceKey` | 日志会话目录 + CREATE_GAME 时刻 | 冷启动 catchup 幂等；由 tracker 生成 |
//! | [`match_record_key`] | `source:<sourceKey>` 或 `legacy:<sha256(身份载荷)>` | WAL 的 note / sidecar / trim 行、归档去重 |
//! | `matchUiRecordKey` | `source:<sourceKey>` 或 `ts:<ts>` | 渲染层行键（**不是**上面那个，两者不要合并） |
//!
//! `legacy:` 的 sha256 会写进 WAL 并被 TS 版读回，因此
//! [`match_identity_payload`] 必须与 TS 的 `JSON.stringify([...])` **逐字节相同**：
//! 字段顺序、`undefined → null`、整数不带小数点，一处都不能改。
//!
//! # 字符串截断口径
//!
//! TS 用 `String.prototype.slice(0, n)`，n 是 **UTF-16 码元数**。这里的
//! [`clip_utf16`] 按码元计数但只在字符边界切断：正好切开一个代理对时 Rust 少留一个
//! 字符（JS 会留下一个孤立代理）。除了「恰好在上限处劈开一个星际平面字符」这一种情况，
//! 两边结果完全一致。
//!
//! # TS → Rust 对应表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `sanitizeMatchRecord` | [`sanitize_match_record`] |
//! | `sanitizeMatchRank` | [`sanitize_match_rank`] |
//! | `matchRecordKey` | [`match_record_key`] |
//! | `recordMatchesKey` | [`record_matches_key`] |
//! | `matchIdentityPayload` | [`match_identity_payload`] |
//! | `sameMatchFingerprint` | [`same_match_fingerprint`] |
//! | `sameStableSourceMatch` | [`same_stable_source_match`] |
//! | `likelySameLegacyMatch` | [`likely_same_legacy_match`] |
//! | `collisionFamilyPrefix` / `collisionSourceKey` | [`collision_family_prefix`] / [`collision_source_key`] |
//! | `stableStringify` / `recordsSnapshotHash` | [`stable_stringify`] / [`records_snapshot_hash`] |
//! | `matchMonthKey` / `matchDurationBucket` | [`match_month_key`] / [`match_duration_bucket`] |
//! | `matchOppNameHits` / `matchNoteHits` | [`match_opp_name_hits`] / [`match_note_hits`] |
//! | `matchRateFromWl` / `matchWlOf` | [`match_rate_from_wl`] / [`match_wl_of`] |
//! | `arenaOfferWrTone`（渲染层 `wrTone`） | [`wr_tone`]（WASM 批 1：随 VM 下发） |
//! | `matchStreakFrom` / `todayRecordFrom` | 连胜由 `hm-core` 的 `tracker::match_`（带「战棋不计连胜」过滤，IR-H2-04）与 [`streak_of_newest_first`] 计算；此处原有的 `match_streak_from` 不带战棋过滤、生产零调用，IR2-B-09 删除 / [`today_record_from`] |
//! | `rankMedalParts` / `matchRankScore` | [`rank_label`] / [`match_rank_score`]（WASM 批 2：段位折线随战绩摘要下发，IR2-C-01） |

use hm_core::match_views::PlaceTone;
use hm_core::types::{
    BgOfferKind, CoinPlay, MatchBgCombat, MatchBgCombatMinion, MatchBgOfferPick, MatchMulligan,
    MatchMulliganCard, MatchOppArchetype, MatchPlayedCard, MatchRecord, MatchSide,
    MatchTimelinePlay, MulliganAdvice, RankLabelVM, RankMedal, RankTier, StreakResult, StreakVM,
    WrTone,
};
use serde_json::{json, Map, Value};

use crate::clock::{civil_from_ms, local_day_start_ms, LocalTz};

/// 战绩活动集上限（TS `MATCH_ACTIVE_RECORDS_MAX` / `MAX_RECORDS`，规格 D-01）。
pub const MATCH_ACTIVE_RECORDS_MAX: usize = 2000;
/// 分页 IPC 单页缺省条数（TS `MATCH_PAGE_DEFAULT_LIMIT`）。
pub const MATCH_PAGE_DEFAULT_LIMIT: usize = 500;
/// 分页 IPC 单页上限（TS `MATCH_PAGE_MAX_LIMIT`）。
pub const MATCH_PAGE_MAX_LIMIT: usize = 1000;

/// 按 UTF-16 码元数截断，只在字符边界切（见模块文档）。
#[must_use]
pub fn clip_utf16(text: &str, max_units: usize) -> String {
    let mut units = 0usize;
    let mut end = 0usize;
    for (idx, ch) in text.char_indices() {
        let w = ch.len_utf16();
        if units + w > max_units {
            end = idx;
            return text[..end].to_string();
        }
        units += w;
        end = idx + ch.len_utf8();
    }
    text[..end].to_string()
}

/// `cleanString(value, max)`：非字符串 → `None`；字符串按 UTF-16 截断。
fn clean_string(value: Option<&Value>, max: usize) -> Option<String> {
    Some(clip_utf16(value?.as_str()?, max))
}

/// `finite(value, fallback)`：非有限数 → fallback。
fn finite(value: Option<&Value>, fallback: f64) -> f64 {
    value
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .unwrap_or(fallback)
}

/// 有限数则取，否则 `None`（TS 的 `typeof x === 'number' && Number.isFinite(x)`）。
fn finite_opt(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|n| n.is_finite())
}

/// `Math.max(0, Math.floor(n))` → i64。
fn floor_at_least_zero(n: f64) -> i64 {
    let v = n.floor();
    if v <= 0.0 {
        0
    } else {
        v as i64
    }
}

/// `Math.min(max, Math.max(min, Math.floor(n)))`。
fn clamp_floor(n: f64, min: i64, max: i64) -> i64 {
    let v = n.floor();
    // f64 → i64 前先夹到范围内，避免 NaN/超界转换（NaN 已被 finite 过滤）
    if v <= min as f64 {
        min
    } else if v >= max as f64 {
        max
    } else {
        v as i64
    }
}

/// `MatchRecord.myPlayed` / `oppPlayed` 的清洗（TS 里的内联 `played()`）。
fn sanitize_played(value: Option<&Value>) -> Option<Vec<MatchPlayedCard>> {
    let arr = value?.as_array()?;
    let out: Vec<MatchPlayedCard> = arr
        .iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let card_id = obj.get("cardId")?.as_str()?;
            let name = obj.get("name")?.as_str()?;
            let count = finite_opt(obj.get("count"))?;
            Some((card_id, name, count))
        })
        .take(500)
        .map(|(card_id, name, count)| MatchPlayedCard {
            card_id: clip_utf16(card_id, 200),
            name: clip_utf16(name, 500),
            count: floor_at_least_zero(count),
        })
        .collect();
    Some(out)
}

/// `MatchRecord.timeline` 的清洗。
fn sanitize_timeline(value: Option<&Value>) -> Option<Vec<MatchTimelinePlay>> {
    let arr = value?.as_array()?;
    let out: Vec<MatchTimelinePlay> = arr
        .iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let side = match obj.get("side")?.as_str()? {
                "me" => MatchSide::Me,
                "opp" => MatchSide::Opp,
                _ => return None,
            };
            let turn = finite_opt(obj.get("turn"))?;
            let card_id = obj.get("cardId")?.as_str()?;
            let name = obj.get("name")?.as_str()?;
            Some((turn, side, card_id, name))
        })
        .take(400)
        .map(|(turn, side, card_id, name)| MatchTimelinePlay {
            turn: floor_at_least_zero(turn),
            side,
            card_id: clip_utf16(card_id, 200),
            name: clip_utf16(name, 500),
        })
        .collect();
    Some(out)
}

/// StarLevel 的上界：1 = 青铜 10 … 50 = 钻石 1（IR2-C-01）。也是 [`RankMedal::star_scale`] 唯一认的值。
pub const RANK_STAR_LEVEL_MAX: i64 = 50;

/// 段位徽章清洗（TS `sanitizeMatchRank`）：`league` / `stars` / `legend` 三项全缺即 `None`。
///
/// 口径（IR2-C-01，字段语义见 [`RankMedal`]）：
/// - `stars` 是 `StarLevel`，保留 0–50。旧口径夹到 0–10，把白银及以上全压成 10（段位折线一条
///   「青铜 1」直线）。大于 50 不是段位（传说另看 `legend`），直接丢弃，不夹成 50——夹了会把
///   「传说但没读到名次」编成钻石 1；
/// - `league` 是 `LeagueId`，只存不解读，0–10 沿用旧夹取挡脏值；
/// - `legend` 1–20000；
/// - `starScale` 只认 50（本版起写入的量程标记），其余一律当缺省。旧记录没有它，读回原样（R2）。
#[must_use]
pub fn sanitize_match_rank(raw: Option<&Value>) -> Option<RankMedal> {
    let obj = raw?.as_object()?;
    let league = finite_opt(obj.get("league")).map(|n| clamp_floor(n, 0, 10));
    let stars = finite_opt(obj.get("stars"))
        .filter(|n| n.floor() <= RANK_STAR_LEVEL_MAX as f64)
        .map(|n| clamp_floor(n, 0, RANK_STAR_LEVEL_MAX));
    let legend = finite_opt(obj.get("legend")).map(|n| clamp_floor(n, 1, 20_000));
    if league.is_none() && stars.is_none() && legend.is_none() {
        return None;
    }
    let star_scale = finite_opt(obj.get("starScale"))
        .map(|n| clamp_floor(n, 0, 2 * RANK_STAR_LEVEL_MAX))
        .filter(|v| *v == RANK_STAR_LEVEL_MAX);
    Some(RankMedal {
        league,
        stars,
        legend,
        star_scale,
    })
}

/// 传说名次的上限（与 [`sanitize_match_rank`] 的 `legend` 夹取同源；TS `MATCH_RANK_LEGEND_MAX`）。
pub const MATCH_RANK_LEGEND_MAX: i64 = 20_000;
/// 段位折线的传说分基数（TS `MATCH_RANK_LEGEND_BASE`，P2-31）：传说分 = 基数 − 名次，恒 ≥ 51，
/// 严格高于任何非传说分（StarLevel 1–50）。
pub const MATCH_RANK_LEGEND_BASE: i64 = MATCH_RANK_LEGEND_MAX + RANK_STAR_LEVEL_MAX + 1;

/// 段位徽章是否不可靠（TS `rankMedalUnreliable`，IR2-C-01 的 R2 只读兼容）：旧版本落库把 `stars` 夹到
/// 0–10，本版起写入时带量程标记 `starScale = 50`。没有传说名次、`stars == 10` 且没有量程标记——分不清
/// 真青铜 1 与被夹过的更高段位，不按它编段位。旧记录的 1–9 没被夹过，照常可信。
fn rank_medal_unreliable(rank: &RankMedal) -> bool {
    if rank.legend.is_some_and(|legend| legend > 0) {
        return false;
    }
    rank.stars == Some(10) && rank.star_scale != Some(RANK_STAR_LEVEL_MAX)
}

/// 段位徽章 → 可读段位（TS `src/shared/matches.ts` 的 `rankMedalParts`，D1-20 / D2-10；WASM 批 2 起
/// 由宿主算好随战绩摘要下发）：传说名次优先；StarLevel 1 = 青铜 10 … 50 = 钻石 1。缺值 / 越界（含
/// 「传说但没名次」的 51）/ 不可靠的旧记录返回 `None`，不凭空编段位。
#[must_use]
pub fn rank_label(rank: &RankMedal) -> Option<RankLabelVM> {
    if let Some(legend) = rank.legend.filter(|legend| *legend > 0) {
        return Some(RankLabelVM {
            legend: Some(legend),
            tier: None,
            n: None,
        });
    }
    if rank_medal_unreliable(rank) {
        return None;
    }
    let level = rank
        .stars
        .filter(|level| (1..=RANK_STAR_LEVEL_MAX).contains(level))?;
    let tier = match (level - 1) / 10 {
        0 => RankTier::Bronze,
        1 => RankTier::Silver,
        2 => RankTier::Gold,
        3 => RankTier::Platinum,
        _ => RankTier::Diamond,
    };
    Some(RankLabelVM {
        legend: None,
        tier: Some(tier),
        n: Some(10 - (level - 1) % 10),
    })
}

/// 段位折线的打分（TS `matchRankScore`，IR2-C-01 / P2-31）：传说 = [`MATCH_RANK_LEGEND_BASE`] − 名次
/// （名次越小越高；超出上限的脏值先夹到上限，不掉出传说域）；非传说按 StarLevel 单调（越高越好）。
/// `league` 是联赛 id、不参与（旧实现的 `league×10−stars` 在青铜段方向是反的）。读不出段位
/// （[`rank_label`] 为 `None`）时不进折线。
#[must_use]
pub fn match_rank_score(rank: &RankMedal) -> Option<i64> {
    if let Some(legend) = rank.legend.filter(|legend| *legend > 0) {
        return Some(MATCH_RANK_LEGEND_BASE - legend.min(MATCH_RANK_LEGEND_MAX));
    }
    rank_label(rank).and(rank.stars)
}

/// 战棋「上次战斗」阵容的清洗。
///
/// **与 TS 的已知差异**：TS 走 `parseBgBoardExport` → `bgSimSanitize.sanitizeSimBoard`，
/// 而 `bgSimSanitize` 属于用户已定案**不移植**的战斗模拟一族（规格 §0.1 第 1 条）。
/// 这里只做与存储相关的结构校验（双方阵容、英雄、等级、有效生命、异常、部落），
/// 语义等价、不做模拟器专用的深度校验（战斗模拟不移植，差异是定案）。
fn sanitize_bg_last_combat(raw: Option<&Value>) -> Option<MatchBgCombat> {
    let raw = raw?;
    // TS 也接受「文本形式」的盘面导出；先尝试按 JSON 文本解析。
    let owned;
    let obj = match raw {
        Value::String(text) => {
            owned = serde_json::from_str::<Value>(text).ok()?;
            owned.as_object()?
        }
        Value::Object(map) => map,
        _ => return None,
    };
    let board = |key: &str| -> Vec<MatchBgCombatMinion> {
        obj.get(key)
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(sanitize_bg_minion)
                    .take(14)
                    .collect()
            })
            .unwrap_or_default()
    };
    let mine = board("mine");
    let opp = board("opp");
    if mine.is_empty() && opp.is_empty() {
        return None; // TS: reason 'no-minions'
    }
    let hero = |key: &str| clean_string(obj.get(key), 200).filter(|s| !s.is_empty());
    let tier = |key: &str| finite_opt(obj.get(key)).map(|n| clamp_floor(n, 1, 7));
    let health = |key: &str| {
        finite_opt(obj.get(key))
            .map(|n| n.floor() as i64)
            .filter(|n| *n > 0)
    };
    let mut available_races: Option<Vec<String>> = obj
        .get("availableRaces")
        .and_then(Value::as_array)
        .map(|rows| {
            let mut races: Vec<String> = rows
                .iter()
                .filter_map(|r| r.as_str().map(|s| clip_utf16(s, 100)))
                .filter(|s| !s.is_empty())
                .collect();
            races.sort();
            races.dedup();
            races
        });
    if available_races.as_ref().is_some_and(Vec::is_empty) {
        available_races = None;
    }
    Some(MatchBgCombat {
        mine,
        opp,
        my_hero: hero("myHero"),
        opp_hero: hero("oppHero"),
        my_tier: tier("myTier"),
        opp_tier: tier("oppTier"),
        my_health: health("myHealth"),
        opp_health: health("oppHealth"),
        anomaly: clean_string(obj.get("anomaly"), 200).filter(|s| !s.is_empty()),
        available_races,
    })
}

fn sanitize_bg_minion(raw: &Value) -> Option<MatchBgCombatMinion> {
    let obj = raw.as_object()?;
    let card_id = clip_utf16(obj.get("cardId")?.as_str()?, 200);
    if card_id.is_empty() {
        return None;
    }
    let flag = |key: &str| obj.get(key).and_then(Value::as_bool).filter(|b| *b);
    let int = |key: &str| finite_opt(obj.get(key)).map(|n| n.floor() as i64);
    let ids = |key: &str| -> Option<Vec<String>> {
        let rows = obj.get(key)?.as_array()?;
        let out: Vec<String> = rows
            .iter()
            .filter_map(|r| r.as_str().map(|s| clip_utf16(s, 200)))
            .collect();
        (!out.is_empty()).then_some(out)
    };
    let nums = |key: &str| -> Option<Vec<i64>> {
        let rows = obj.get(key)?.as_array()?;
        let out: Vec<i64> = rows
            .iter()
            .map(|r| r.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0).floor() as i64)
            .collect();
        (!out.is_empty()).then_some(out)
    };
    Some(MatchBgCombatMinion {
        cost: int("cost"),
        taunt: flag("taunt"),
        divine_shield: flag("divineShield"),
        poisonous: flag("poisonous"),
        venomous: flag("venomous"),
        windfury: flag("windfury"),
        reborn: flag("reborn"),
        tech_level: int("techLevel"),
        cleave: flag("cleave"),
        mega_windfury: flag("megaWindfury"),
        enchant_script_nums: nums("enchantScriptNums"),
        enchant_script_nums2: nums("enchantScriptNums2"),
        card_id,
        name: clean_string(obj.get("name"), 500).filter(|s| !s.is_empty()),
        atk: floor_at_least_zero(finite(obj.get("atk"), 0.0)),
        health: floor_at_least_zero(finite(obj.get("health"), 0.0)),
        enchant_card_ids: ids("enchantCardIds"),
    })
}

/// [`MatchRecord`] 具名字段的驼峰键（[`unknown_match_fields`] 的快路径；漏登记的由探针兜底）。
const MATCH_RECORD_KEYS: &[&str] = &[
    "ts",
    "sourceKey",
    "gameType",
    "formatType",
    "scenarioId",
    "myClass",
    "oppClass",
    "myName",
    "oppName",
    "result",
    "turns",
    "deckName",
    "deckCode",
    "durationSec",
    "myPlayed",
    "oppPlayed",
    "timeline",
    "note",
    "bgPlace",
    "bgHeroCardId",
    "bgHeroName",
    "bgRating",
    "bgLastCombat",
    "rank",
    "coinPlay",
    "oppArchetype",
    "mulligan",
    "bgOfferPicks",
];

/// 能反序列化成 [`MatchRecord`] 的最小对象（探针底座：必填字段都给值）。
fn match_probe_base() -> Map<String, Value> {
    let mut base = Map::new();
    base.insert("ts".into(), json!(0));
    base.insert("result".into(), json!("WON"));
    base.insert("turns".into(), json!(0));
    base.insert("durationSec".into(), json!(0));
    base
}

fn match_extra(record: &MatchRecord) -> &Map<String, Value> {
    &record.extra
}

/// 本构建不认识的字段原样收下（IR-C-04，见 `crate::unknown_fields`）。
fn unknown_match_fields(raw: &Map<String, Value>) -> Map<String, Value> {
    crate::unknown_fields::unknown_fields::<MatchRecord>(
        raw,
        MATCH_RECORD_KEYS,
        match_probe_base,
        match_extra,
    )
}

/// 调度记录里每张列表的上限（起手最多 4 张 + 特殊规则，留足余量；防脏数据撑爆一条记录）。
const MULLIGAN_CARDS_MAX: usize = 16;

/// `MatchRecord.mulligan` 的清洗（WP-4B，F1-02）。
///
/// 旧记录没有这个键 → `None`（R2：旧战绩照读）。不是对象、或 `initial` 清洗后为空 → 整体丢弃；
/// 逐张要求 `cardId` 是非空字符串，`name` 缺省回落 cardId；`advice` 只在 `initial` 里认三个字面量。
fn sanitize_mulligan(raw: Option<&Value>) -> Option<MatchMulligan> {
    let obj = raw?.as_object()?;
    let cards = |key: &str, with_advice: bool| -> Vec<MatchMulliganCard> {
        obj.get(key)
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| sanitize_mulligan_card(row, with_advice))
                    .take(MULLIGAN_CARDS_MAX)
                    .collect()
            })
            .unwrap_or_default()
    };
    let initial = cards("initial", true);
    if initial.is_empty() {
        return None;
    }
    Some(MatchMulligan {
        initial,
        replaced: cards("replaced", false),
        final_hand: cards("final", false),
        coin: obj.get("coin").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn sanitize_mulligan_card(raw: &Value, with_advice: bool) -> Option<MatchMulliganCard> {
    let obj = raw.as_object()?;
    let card_id = clip_utf16(obj.get("cardId")?.as_str()?, 200);
    if card_id.is_empty() {
        return None;
    }
    let name = clean_string(obj.get("name"), 500)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| card_id.clone());
    let advice = if with_advice {
        match obj.get("advice").and_then(Value::as_str) {
            Some("keep") => Some(MulliganAdvice::Keep),
            Some("swap") => Some(MulliganAdvice::Swap),
            Some("mid") => Some(MulliganAdvice::Mid),
            _ => None,
        }
    } else {
        None
    };
    Some(MatchMulliganCard {
        card_id,
        name,
        advice,
    })
}

/// 单局最多保留的选择次数（饰品两次 + 黑暗赠礼三次，留足余量）。
const MAX_BG_OFFER_PICKS: usize = 16;
/// 单次选择最多保留的候选数（饰品四选一、黑暗赠礼三选一）。
const MAX_BG_OFFER_CANDIDATES: usize = 8;

/// 战棋饰品 / 黑暗赠礼选择记录的清洗（WP-4C，F1-07）。
///
/// `kind` 必须认识、`chosen` 非空，否则这一条丢弃；整段没有可用条目 → 缺省。
/// 旧记录本来就没有这个键（R2），读进来就是 `None`。
fn sanitize_bg_offer_picks(raw: Option<&Value>) -> Option<Vec<MatchBgOfferPick>> {
    let rows = raw?.as_array()?;
    let out: Vec<MatchBgOfferPick> = rows
        .iter()
        .filter_map(|row| {
            let o = row.as_object()?;
            let kind = match o.get("kind")?.as_str()? {
                "trinket" => BgOfferKind::Trinket,
                "darkGift" => BgOfferKind::DarkGift,
                _ => return None,
            };
            let chosen = clip_utf16(o.get("chosen")?.as_str()?, 200);
            if chosen.is_empty() {
                return None;
            }
            let offered = o
                .get("offered")
                .and_then(Value::as_array)
                .map(|ids| {
                    ids.iter()
                        .filter_map(|id| id.as_str().map(|s| clip_utf16(s, 200)))
                        .filter(|s| !s.is_empty())
                        .take(MAX_BG_OFFER_CANDIDATES)
                        .collect()
                })
                .unwrap_or_default();
            Some(MatchBgOfferPick {
                kind,
                offered,
                chosen,
            })
        })
        .take(MAX_BG_OFFER_PICKS)
        .collect();
    (!out.is_empty()).then_some(out)
}

/// 一条战绩的清洗（TS `sanitizeMatchRecord`）。返回 `None` = 该条整体丢弃。
///
/// 硬性必填只有两项：有限数 `ts` 与 `result ∈ {WON, LOST, TIED}`。
///
/// 本构建不认识的字段原样收进 `extra`（IR-C-04）：快照压缩 / WAL / 归档回写时照写，
/// 新构建写的字段在旧构建下不再被剥掉。
#[must_use]
pub fn sanitize_match_record(raw: &Value) -> Option<MatchRecord> {
    let v = raw.as_object()?;
    let ts = finite_opt(v.get("ts"))? as i64;
    // result 必须先是字符串（TS 的早退），再落到三个字面量之一
    let result = match v.get("result")?.as_str()? {
        r @ ("WON" | "LOST" | "TIED") => r.to_string(),
        _ => return None,
    };
    Some(MatchRecord {
        ts,
        source_key: clean_string(v.get("sourceKey"), 128),
        game_type: clean_string(v.get("gameType"), 100),
        format_type: clean_string(v.get("formatType"), 100),
        scenario_id: finite_opt(v.get("scenarioId")).map(|n| n as i64),
        my_class: clean_string(v.get("myClass"), 100),
        opp_class: clean_string(v.get("oppClass"), 100),
        my_name: clean_string(v.get("myName"), 500),
        opp_name: clean_string(v.get("oppName"), 500),
        result,
        turns: floor_at_least_zero(finite(v.get("turns"), 0.0)),
        deck_name: clean_string(v.get("deckName"), 500),
        deck_code: clean_string(v.get("deckCode"), 20_000),
        duration_sec: floor_at_least_zero(finite(v.get("durationSec"), 0.0)),
        my_played: sanitize_played(v.get("myPlayed")),
        opp_played: sanitize_played(v.get("oppPlayed")),
        timeline: sanitize_timeline(v.get("timeline")),
        note: clean_string(v.get("note"), 100_000),
        bg_place: finite_opt(v.get("bgPlace")).map(|n| clamp_floor(n, 1, 8)),
        bg_hero_card_id: clean_string(v.get("bgHeroCardId"), 200),
        bg_hero_name: clean_string(v.get("bgHeroName"), 500),
        bg_rating: finite_opt(v.get("bgRating")).map(|n| clamp_floor(n, 0, 30_000)),
        bg_last_combat: sanitize_bg_last_combat(v.get("bgLastCombat")),
        rank: sanitize_match_rank(v.get("rank")),
        coin_play: match v.get("coinPlay").and_then(Value::as_str) {
            Some("coin") => Some(CoinPlay::Coin),
            Some("play") => Some(CoinPlay::Play),
            _ => None,
        },
        opp_archetype: sanitize_opp_archetype(v.get("oppArchetype")),
        mulligan: sanitize_mulligan(v.get("mulligan")),
        bg_offer_picks: sanitize_bg_offer_picks(v.get("bgOfferPicks")),
        extra: unknown_match_fields(v),
    })
}

/// `MatchRecord.oppArchetype` 的清洗（WP-4A / F1-03）：形状不对只丢这一项，**不丢整条战绩**。
///
/// 必须有非空 `id`；`confidence` 夹进 `[0, 1]`；`cloudId` 只收整值数字；两个布尔标记只认 `true`。
#[must_use]
pub fn sanitize_opp_archetype(value: Option<&Value>) -> Option<MatchOppArchetype> {
    let v = value?.as_object()?;
    let id = clean_string(v.get("id"), 128).filter(|s| !s.trim().is_empty())?;
    Some(MatchOppArchetype {
        id,
        cloud_id: v
            .get("cloudId")
            .and_then(crate::archetypes::db::cloud_id_of),
        confidence: finite_opt(v.get("confidence")).map(|c| c.clamp(0.0, 1.0)),
        ambiguous: (v.get("ambiguous").and_then(Value::as_bool) == Some(true)).then_some(true),
        backfilled: (v.get("backfilled").and_then(Value::as_bool) == Some(true)).then_some(true),
    })
}

fn opt_str(value: &Option<String>) -> Value {
    value.as_ref().map_or(Value::Null, |s| json!(s))
}

fn opt_num(value: Option<i64>) -> Value {
    value.map_or(Value::Null, |n| json!(n))
}

/// 对局身份载荷（TS `matchIdentityPayload`）：与 TS 的 `JSON.stringify([...])` 逐字节相同。
///
/// 数组里的 `undefined` 会被 `JSON.stringify` 写成 `null`——这里用 [`Value::Null`] 表达同一件事。
#[must_use]
pub fn match_identity_payload(record: &MatchRecord) -> String {
    let played = |rows: &Option<Vec<MatchPlayedCard>>| -> Value {
        rows.as_ref().map_or(Value::Null, |v| {
            serde_json::to_value(v).unwrap_or(Value::Null)
        })
    };
    let payload = Value::Array(vec![
        json!(record.ts),
        json!(record.result),
        json!(record.turns),
        json!(record.duration_sec),
        opt_str(&record.game_type),
        opt_str(&record.format_type),
        opt_num(record.scenario_id),
        opt_str(&record.my_class),
        opt_str(&record.opp_class),
        opt_str(&record.my_name),
        opt_str(&record.opp_name),
        opt_str(&record.deck_name),
        opt_str(&record.deck_code),
        played(&record.my_played),
        played(&record.opp_played),
        opt_num(record.bg_place),
        opt_str(&record.bg_hero_card_id),
        opt_str(&record.bg_hero_name),
    ]);
    payload.to_string()
}

fn sha256_hex(input: &str) -> String {
    hm_core::util::sha256_hex(input.as_bytes())
}

/// WAL / 归档去重用的稳定键（TS `matchRecordKey`）。
#[must_use]
pub fn match_record_key(record: &MatchRecord) -> String {
    match &record.source_key {
        Some(key) if !key.is_empty() => format!("source:{key}"),
        _ => format!("legacy:{}", sha256_hex(&match_identity_payload(record))),
    }
}

/// 记录是否命中某个键（TS `recordMatchesKey`）：旧记录额外接受 `ts:<ts>`。
#[must_use]
pub fn record_matches_key(record: &MatchRecord, key: &str) -> bool {
    if match_record_key(record) == key {
        return true;
    }
    record.source_key.as_ref().is_none_or(String::is_empty) && key == format!("ts:{}", record.ts)
}

/// 指纹相同（TS `sameMatchFingerprint`）：身份载荷相同且 timeline 逐字段相同。
#[must_use]
pub fn same_match_fingerprint(left: &MatchRecord, right: &MatchRecord) -> bool {
    match_identity_payload(left) == match_identity_payload(right) && left.timeline == right.timeline
}

/// `a == null || b == null || a === b`（TS 里三处 `compatible` 的共同口径）。
///
/// **缺失字段是「未知」而不是通配授权**——这条注释在 TS 里写在 `appendUnique` 上，
/// 正因为如此，多个候选同时兼容时调用方必须放弃合并而不是随便挑一条。
fn compatible<T: PartialEq>(left: Option<&T>, right: Option<&T>) -> bool {
    match (left, right) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

/// 同一局判定的时刻容差（TS `sameStableSourceMatch` 的 30 s）。
const SAME_MATCH_TS_TOLERANCE_MS: i64 = 30_000;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// 两条记录的 `ts` 是否可视为同一局。
///
/// 常规口径 ±30 s。A1-01 ③ 兜底：`sourceKey` **完全相同**（不是碰撞族的分流键）时再容忍
/// 24 h 整数倍的偏差（±30 s）——sourceKey 含会话键与 100 ns 精度的行时刻，跨日撞键实际
/// 不可能；而冷启动追赶的日期游标一旦推错日（会话跨多日、窗口从中途起放），同一局就会
/// 差整日，按 30 s 判就每次重启复制一条。
fn same_match_ts(left: &MatchRecord, right: &MatchRecord) -> bool {
    let diff = (left.ts - right.ts).abs();
    if diff <= SAME_MATCH_TS_TOLERANCE_MS {
        return true;
    }
    let same_key = matches!(
        (left.source_key.as_deref(), right.source_key.as_deref()),
        (Some(a), Some(b)) if !a.is_empty() && a == b
    );
    if !same_key {
        return false;
    }
    let rem = diff % DAY_MS;
    rem <= SAME_MATCH_TS_TOLERANCE_MS || DAY_MS - rem <= SAME_MATCH_TS_TOLERANCE_MS
}

/// 同一局的稳定来源判定（TS `sameStableSourceMatch`；ts 容差另见 [`same_match_ts`]）。
#[must_use]
pub fn same_stable_source_match(left: &MatchRecord, right: &MatchRecord) -> bool {
    same_match_ts(left, right)
        && left.result == right.result
        && left.turns == right.turns
        && compatible(left.game_type.as_ref(), right.game_type.as_ref())
        && compatible(left.format_type.as_ref(), right.format_type.as_ref())
        && compatible(
            left.bg_hero_card_id.as_ref(),
            right.bg_hero_card_id.as_ref(),
        )
        && compatible(left.my_class.as_ref(), right.my_class.as_ref())
        && compatible(left.opp_class.as_ref(), right.opp_class.as_ref())
        && compatible(left.opp_name.as_ref(), right.opp_name.as_ref())
        && compatible(left.deck_code.as_ref(), right.deck_code.as_ref())
}

/// 无 sourceKey 的旧记录与新记录是否同一局（TS `likelySameLegacyMatch`）。
#[must_use]
pub fn likely_same_legacy_match(legacy: &MatchRecord, incoming: &MatchRecord) -> bool {
    legacy.source_key.as_ref().is_none_or(String::is_empty)
        && incoming.source_key.as_ref().is_some_and(|k| !k.is_empty())
        && (legacy.ts - incoming.ts).abs() <= 30_000
        && legacy.result == incoming.result
        && legacy.turns == incoming.turns
        && compatible(legacy.game_type.as_ref(), incoming.game_type.as_ref())
        && compatible(legacy.format_type.as_ref(), incoming.format_type.as_ref())
        && compatible(legacy.deck_code.as_ref(), incoming.deck_code.as_ref())
        && compatible(legacy.opp_name.as_ref(), incoming.opp_name.as_ref())
        && compatible(legacy.my_class.as_ref(), incoming.my_class.as_ref())
        && compatible(legacy.opp_class.as_ref(), incoming.opp_class.as_ref())
}

/// 碰撞族前缀（TS `collisionFamilyPrefix`）：`collision:v2:<sha256(sourceKey)[0..16]>:`。
#[must_use]
pub fn collision_family_prefix(source_key: &str) -> String {
    let root_hash = &sha256_hex(source_key)[..16];
    format!("collision:v2:{root_hash}:")
}

/// 碰撞分流键（TS `collisionSourceKey`）：族前缀 + `sha256(rootKey \0 身份载荷)`。
#[must_use]
pub fn collision_source_key(record: &MatchRecord, root_source_key: &str) -> String {
    let payload = format!("{root_source_key}\u{0}{}", match_identity_payload(record));
    format!(
        "{}{}",
        collision_family_prefix(root_source_key),
        sha256_hex(&payload)
    )
}

/// 键序无关的 JSON 序列化（TS `stableStringify`，规格 D-26）。
///
/// 语义对齐 `JSON.stringify`：`undefined` / 函数属性跳过，数组里的 `undefined` 写成 `null`。
/// Rust 侧没有 `undefined`，[`Value::Null`] 在对象里保留、在数组里也是 `null`——
/// 两边对本 crate 会产生的值（`serde_json::to_value(MatchRecord)`，可选字段已被
/// `skip_serializing_if` 省掉）结果相同。
#[must_use]
pub fn stable_stringify(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .into_iter()
                .map(|k| format!("{}:{}", Value::String(k.clone()), stable_stringify(&map[k])))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(stable_stringify).collect();
            format!("[{}]", parts.join(","))
        }
        other => other.to_string(),
    }
}

/// v1 检查点的全量快照哈希（TS `recordsSnapshotHash`）。只在读到旧 WAL 时才付这个代价。
#[must_use]
pub fn records_snapshot_hash(records: &[MatchRecord]) -> String {
    let value = serde_json::to_value(records).unwrap_or(Value::Null);
    sha256_hex(&stable_stringify(&value))
}

/* ───────────────────────── src/shared/matches.ts 的纯函数 ───────────────────────── */

/// `ts → YYYY-MM`（**本地**时区；TS `matchMonthKey`）。
#[must_use]
pub fn match_month_key(ts: i64, tz: LocalTz) -> String {
    let civil = civil_from_ms(ts, tz.offset_minutes(ts));
    format!("{}-{:02}", civil.year, civil.month)
}

/// 战绩时长桶（TS `matchDurationBucket`）：<5 分钟 / 5–15 分钟 / >15 分钟。
#[must_use]
pub fn match_duration_bucket(sec: i64) -> &'static str {
    if sec < 300 {
        "short"
    } else if sec <= 900 {
        "mid"
    } else {
        "long"
    }
}

/// 对手名筛选（TS `matchOppNameHits`）：大小写不敏感子串；`Foo` 能打上 `Foo#1234`。
#[must_use]
pub fn match_opp_name_hits(opp_name: Option<&str>, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let Some(name) = opp_name else { return false };
    let full = name.to_lowercase();
    if full.contains(&q) {
        return true;
    }
    full.split('#').next().unwrap_or("").contains(&q)
}

/// 笔记筛选（TS `matchNoteHits`）：空查询恒真；缺笔记按空串比。
#[must_use]
pub fn match_note_hits(note: Option<&str>, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    note.unwrap_or("").to_lowercase().contains(&q)
}

/// 已汇总 W/L 的胜率（TS `matchRateFromWl`）：平局不进分母。
#[must_use]
pub fn match_rate_from_wl(w: i64, l: i64) -> i64 {
    let decided = w + l;
    if decided == 0 {
        return 0;
    }
    ((w as f64 / decided as f64) * 100.0).round() as i64
}

/// 胜率色阶的「高」下限（含）：≥56 高（TS `arenaOfferWrTone`）。
pub const WR_TONE_HIGH_MIN: f64 = 56.0;
/// 胜率色阶的「中」下限（含）：≥45 中，其余低。
pub const WR_TONE_MID_MIN: f64 = 45.0;

/// 胜率（0–100）→ 色阶（TS `src/shared/arena.ts` 的 `arenaOfferWrTone`，渲染层 `wrTone`，WASM 批 1）。
///
/// 竞技场选牌 / 参考榜 / 职业梯队、卡组战绩胶囊、战绩分桶条、分享图胜率条共用这一处阈值；
/// 渲染层按 [`WrTone`] 的字面量直接挂类名，不再自己比 56 / 45。`NaN` 与 TS 一样落到「低」
/// （两次比较都不成立）。
#[must_use]
pub fn wr_tone(wr: f64) -> WrTone {
    if wr >= WR_TONE_HIGH_MIN {
        WrTone::High
    } else if wr >= WR_TONE_MID_MIN {
        WrTone::Mid
    } else {
        WrTone::Low
    }
}

/// 战棋场均名次色档的「好」上限（含）：≤3.5（TS `appMatches/ui.ts` 的 `placeShape`，§3.6）。
pub const PLACE_TONE_GOOD_MAX: f64 = 3.5;
/// 战棋场均名次色档的「差」下限（含）：≥5，其余中。
pub const PLACE_TONE_BAD_MIN: f64 = 5.0;

/// 战棋场均名次 → 色档（TS `appMatches/ui.ts` 的 `placeShape`，r10 补缺）：≤3.5 好 / ≥5 差 / 其余中。
///
/// 战绩页指标卡④（`BgPlaceHeadlineVM.avgTone`）与只有战棋局时的战棋四格（`MatchBgOnlyMetricsVM.avgTone`）
/// 共用；渲染层按 [`PlaceTone`] 的字面量挂形状类，不再自己比 3.5 / 5。`NaN` 与 TS 一样落到「中」。
#[must_use]
pub fn place_tone(avg: f64) -> PlaceTone {
    if avg <= PLACE_TONE_GOOD_MAX {
        PlaceTone::Good
    } else if avg >= PLACE_TONE_BAD_MIN {
        PlaceTone::Bad
    } else {
        PlaceTone::Neutral
    }
}

/// 一组记录的战绩汇总（TS `matchWlOf`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MatchWl {
    /// 胜。
    pub w: i64,
    /// 负。
    pub l: i64,
    /// 平。
    pub tied: i64,
    /// 分出胜负的场次（w + l）。
    pub decided: i64,
    /// 总场次。
    pub total: i64,
    /// 胜率（百分比整数）。
    pub rate: i64,
}

/// TS `matchWlOf`。
#[must_use]
pub fn match_wl_of(results: &[&str]) -> MatchWl {
    let mut wl = MatchWl {
        total: results.len() as i64,
        ..MatchWl::default()
    };
    for r in results {
        match *r {
            "WON" => wl.w += 1,
            "LOST" => wl.l += 1,
            "TIED" => wl.tied += 1,
            _ => {}
        }
    }
    wl.decided = wl.w + wl.l;
    wl.rate = match_rate_from_wl(wl.w, wl.l);
    wl
}

/// 已按 ts **降序**的记录求连胜 / 连败（TS `streakOfNewestFirst`）。平局打断。
#[must_use]
pub fn streak_of_newest_first(newest: &[&str]) -> Option<StreakVM> {
    let first = *newest.first()?;
    let result = match first {
        "WON" => StreakResult::Won,
        "LOST" => StreakResult::Lost,
        _ => return None,
    };
    let count = newest.iter().take_while(|r| **r == first).count() as i64;
    (count > 0).then_some(StreakVM { result, count })
}

/// 今日战棋一个模式的名次累计（[`today_record_from`]；Twitch `!wr` 的战棋段）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TodayBgRecord {
    /// 有名次的局数（与今日会话 `SessionRecapVM.bgGames` 同口径：没名次的局不计）
    pub games: i64,
    /// 名次之和（均名次 = `place_sum / games`）
    pub place_sum: i64,
    /// 进前四（单人）/ 前二（Duo）的局数
    pub top: i64,
}

impl TodayBgRecord {
    fn add(&mut self, place: i64, top_cut: i64) {
        self.games += 1;
        self.place_sum += place;
        if place <= top_cut {
            self.top += 1;
        }
    }

    /// 均名次的文本，一位小数、四舍五入（与 `SessionRecapVM.bgAvgPlace` 同口径），如 `3.3` / `4.0`；
    /// 没有局数时 `None`。整数运算，不经浮点（`{:.1}` 对 `x.x5` 是银行家舍入）。
    #[must_use]
    pub fn avg_place_text(&self) -> Option<String> {
        (self.games > 0).then(|| {
            let tenths = (20 * self.place_sum + self.games) / (2 * self.games);
            format!("{}.{}", tenths / 10, tenths % 10)
        })
    }

    /// 前四率（单人）/ 前二率（Duo），百分比整数、四舍五入（渲染层 `Math.round(top / games * 100)`）；
    /// 没有局数时 `None`。
    #[must_use]
    pub fn top_rate(&self) -> Option<i64> {
        (self.games > 0).then(|| (200 * self.top + self.games) / (2 * self.games))
    }
}

/// 今日战绩（[`today_record_from`]）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TodayRecord {
    /// 非战棋胜场
    pub w: i64,
    /// 非战棋负场
    pub l: i64,
    /// 非战棋局数（任意结果，含平局）：与两个战棋桶一起区分「一局没打」与「只打了战棋」
    pub games: i64,
    /// 战棋单人（名次 1–8，前四）
    pub bg: TodayBgRecord,
    /// 战棋 Duo（名次 1–4，前二；B3-11 分桶）
    pub bg_duo: TodayBgRecord,
}

/// 今日战绩（TS `todayRecordFrom`）：按**本地**日历日（now 所在日 00:00）过滤。
///
/// IR-H2-04：与战绩页 / 今日会话 / 悬浮层「今日 W-L」同口径，胜负只数非战棋局（战棋「前四记 WON」
/// 不算胜）；战棋按名次单独累计（单人前四、Duo 前二），Twitch `!wr` 据此在只打战棋 / 混打时
/// 回名次指标（用户拍板 2026-09-24）。
#[must_use]
pub fn today_record_from(records: &[MatchRecord], now_ms: i64, tz: LocalTz) -> TodayRecord {
    let start = local_day_start_ms(now_ms, tz);
    let mut out = TodayRecord::default();
    for m in records {
        if m.ts < start {
            continue;
        }
        let game_type = m.game_type.as_deref();
        if is_battlegrounds_type(game_type) {
            let Some(place) = m.bg_place.filter(|p| *p > 0) else {
                continue;
            };
            if hm_core::game_type::is_battlegrounds_duo(game_type) {
                out.bg_duo.add(place, 2);
            } else {
                out.bg.add(place, 4);
            }
            continue;
        }
        out.games += 1;
        match m.result.as_str() {
            "WON" => out.w += 1,
            "LOST" => out.l += 1,
            _ => {}
        }
    }
    out
}

/// 是否战棋类对局（TS `isBattlegroundsType`；单源在 `hm_core::game_type`，AR-13）。
pub use hm_core::game_type::is_battlegrounds_type;

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(ts: i64) -> MatchRecord {
        MatchRecord {
            ts,
            source_key: Some(format!("m-{ts}")),
            result: "LOST".to_string(),
            turns: 8,
            duration_sec: 300,
            my_class: Some("MAGE".to_string()),
            opp_class: Some("ROGUE".to_string()),
            game_type: Some("GT_RANKED".to_string()),
            format_type: Some("FT_STANDARD".to_string()),
            ..MatchRecord::default()
        }
    }

    /// IR-H2-04：今日战绩（Twitch `!wr`）只数非战棋局——战棋前四记 WON 不再算进「今日 xW-yL」，
    /// 与悬浮层「今日 W-L」同口径；昨天的局照旧不计。
    #[test]
    fn today_record_excludes_battlegrounds() {
        let now = 1_789_819_200_000; // 2026-09-19T12:00:00Z
        let mut won = rec(now - 1_000);
        won.result = "WON".to_string();
        let lost = rec(now - 2_000);
        let mut bg = rec(now - 3_000);
        bg.result = "WON".to_string();
        bg.game_type = Some("GT_BATTLEGROUNDS".to_string());
        bg.bg_place = Some(3);
        let mut duo = rec(now - 4_000);
        duo.result = "WON".to_string();
        duo.game_type = Some("GT_BATTLEGROUNDS_DUO".to_string());
        duo.bg_place = Some(1);
        let mut yesterday = rec(now - 24 * 60 * 60 * 1000);
        yesterday.result = "WON".to_string();
        let records = [won, lost, bg, duo, yesterday];
        let today = today_record_from(&records, now, LocalTz::Fixed(0));
        assert_eq!(
            (today.w, today.l),
            (1, 1),
            "两局战棋前四不算胜（旧实现 3-1）"
        );
        assert_eq!(today.games, 2, "非战棋局数不含战棋");
    }

    /// IR-H2-04（用户拍板 2026-09-24：Twitch `!wr` 回战棋名次指标）：战棋按名次单独累计——单人数
    /// 前四、Duo 数前二，均名次 / 前 N 率四舍五入；没名次的战棋局与昨天的局不计；只打了战棋的一天
    /// 胜负与非战棋局数全 0（`!wr` 据此走「今日战棋 n 局 · 均名次 x · 前四 y%」）。
    #[test]
    fn today_record_tallies_battlegrounds_places_by_bucket() {
        let now = 1_789_819_200_000; // 2026-09-19T12:00:00Z
        let bg = |ts: i64, game_type: &str, place: Option<i64>| {
            let mut r = rec(ts);
            r.game_type = Some(game_type.to_string());
            // 存的 result 原样（前四记 WON），不算胜
            r.result = "WON".to_string();
            r.bg_place = place;
            r
        };
        let yesterday = bg(now - 24 * 60 * 60 * 1000, "GT_BATTLEGROUNDS", Some(1));
        // 只打了战棋：单人 3 / 5 / 2，Duo 1 / 4，另有一局没名次
        let only_bg = [
            bg(now - 1_000, "GT_BATTLEGROUNDS", Some(3)),
            bg(now - 2_000, "GT_BATTLEGROUNDS", Some(5)),
            bg(now - 3_000, "GT_BATTLEGROUNDS_FRIENDLY", Some(2)),
            bg(now - 4_000, "GT_BATTLEGROUNDS_DUO", Some(1)),
            bg(now - 5_000, "GT_BATTLEGROUNDS_DUO", Some(4)),
            bg(now - 6_000, "GT_BATTLEGROUNDS", None),
            yesterday,
        ];
        let today = today_record_from(&only_bg, now, LocalTz::Fixed(0));
        assert_eq!((today.w, today.l, today.games), (0, 0, 0), "只打了战棋");
        assert_eq!(
            today.bg,
            TodayBgRecord {
                games: 3,
                place_sum: 10,
                top: 2
            }
        );
        assert_eq!(today.bg.avg_place_text().as_deref(), Some("3.3"));
        assert_eq!(today.bg.top_rate(), Some(67));
        assert_eq!(
            today.bg_duo,
            TodayBgRecord {
                games: 2,
                place_sum: 5,
                top: 1
            },
            "Duo 第 4 名进不了前二"
        );
        assert_eq!(today.bg_duo.avg_place_text().as_deref(), Some("2.5"));
        assert_eq!(today.bg_duo.top_rate(), Some(50));

        // 舍入：13 / 4 = 3.25 → 3.3（不是银行家舍入的 3.2）；1 / 8 = 12.5% → 13%
        let r = TodayBgRecord {
            games: 4,
            place_sum: 13,
            top: 0,
        };
        assert_eq!(r.avg_place_text().as_deref(), Some("3.3"));
        let r = TodayBgRecord {
            games: 8,
            place_sum: 36,
            top: 1,
        };
        assert_eq!(r.avg_place_text().as_deref(), Some("4.5"));
        assert_eq!(r.top_rate(), Some(13));
        assert_eq!(TodayBgRecord::default().avg_place_text(), None);
        assert_eq!(TodayBgRecord::default().top_rate(), None);

        // 一局没打：全 0
        assert_eq!(
            today_record_from(&[], now, LocalTz::Fixed(0)),
            TodayRecord::default()
        );

        // 混打：胜负只算非战棋（平局也算打过），战棋照样按名次累计
        let mut won = rec(now - 7_000);
        won.result = "WON".to_string();
        let mut tied = rec(now - 8_000);
        tied.result = "TIED".to_string();
        let mixed = [
            won,
            rec(now - 9_000),
            tied,
            bg(now - 1_000, "GT_BATTLEGROUNDS", Some(4)),
        ];
        let today = today_record_from(&mixed, now, LocalTz::Fixed(0));
        assert_eq!((today.w, today.l, today.games), (1, 1, 3));
        assert_eq!(
            today.bg,
            TodayBgRecord {
                games: 1,
                place_sum: 4,
                top: 1
            }
        );
        assert_eq!(today.bg_duo, TodayBgRecord::default());
    }

    /// 每个具名字段都给值的一条战绩（IR-C-04 的登记表核对用）。
    fn saturated_record_json() -> Value {
        json!({
            "ts": 1, "sourceKey": "s", "gameType": "GT_RANKED", "formatType": "FT_STANDARD",
            "scenarioId": 2, "myClass": "MAGE", "oppClass": "ROGUE", "myName": "me", "oppName": "you",
            "result": "WON", "turns": 8, "deckName": "d", "deckCode": "AAEB", "durationSec": 300,
            "myPlayed": [{ "cardId": "A", "name": "a", "count": 1 }],
            "oppPlayed": [{ "cardId": "B", "name": "b", "count": 2 }],
            "timeline": [{ "turn": 1, "side": "me", "cardId": "A", "name": "a" }],
            "note": "n", "bgPlace": 3, "bgHeroCardId": "H", "bgHeroName": "h", "bgRating": 6000,
            "bgLastCombat": { "mine": [{ "cardId": "M", "atk": 1, "health": 1 }], "opp": [] },
            "rank": { "league": 5, "stars": 3 }, "coinPlay": "coin",
            "oppArchetype": { "id": "aggro", "cloudId": 7, "confidence": 0.5 },
            "mulligan": {
                "initial": [{ "cardId": "A", "name": "a", "advice": "keep" }],
                "replaced": [], "final": [{ "cardId": "A", "name": "a" }], "coin": true,
            },
            "bgOfferPicks": [{ "kind": "trinket", "offered": ["T1", "T2"], "chosen": "T1" }],
        })
    }

    /// IR-C-04：登记表与类型的具名字段一致——表里每个键都是具名字段（不会把具名字段收进 `extra`），
    /// 饱和记录写出来的每个键都在表里（快路径覆盖全部具名字段）。
    #[test]
    fn match_record_key_table_matches_the_type() {
        for key in MATCH_RECORD_KEYS {
            assert!(
                crate::unknown_fields::is_named_field::<MatchRecord>(
                    key,
                    match_probe_base,
                    match_extra
                ),
                "{key} 不是 MatchRecord 的具名字段"
            );
        }
        let rec = sanitize_match_record(&saturated_record_json()).expect("清洗");
        assert!(rec.extra.is_empty(), "{:?}", rec.extra);
        let out = serde_json::to_value(&rec).expect("序列化");
        let keys: Vec<&String> = out.as_object().expect("对象").keys().collect();
        assert_eq!(keys.len(), MATCH_RECORD_KEYS.len(), "{keys:?}");
        for key in keys {
            assert!(MATCH_RECORD_KEYS.contains(&key.as_str()), "{key} 未登记");
        }
    }

    /// IR-C-04：本构建不认识的字段原样收下、原样写出；探针也认得表外的具名字段（兜底）。
    #[test]
    fn sanitize_keeps_unknown_fields_verbatim() {
        let mut raw = saturated_record_json();
        raw["futureField"] = json!(1);
        raw["oppArchetypeV9"] = json!({ "id": 7, "name": "快攻", "list": [1, 2.5, null] });
        let rec = sanitize_match_record(&raw).expect("清洗");
        assert_eq!(rec.extra.len(), 2);
        assert_eq!(rec.extra["futureField"], json!(1));
        let out = serde_json::to_value(&rec).expect("序列化");
        assert_eq!(out["futureField"], json!(1));
        assert_eq!(out["oppArchetypeV9"], raw["oppArchetypeV9"]);
        assert_eq!(out["result"], json!("WON"), "具名字段不受影响");
        // 登记表是快路径：表外的具名字段由探针认出，不进 extra
        let named = crate::unknown_fields::unknown_fields::<MatchRecord>(
            raw.as_object().expect("对象"),
            &[],
            match_probe_base,
            match_extra,
        );
        let keys: Vec<&String> = named.keys().collect();
        assert_eq!(keys, vec!["futureField", "oppArchetypeV9"]);
        // 反序列化（spill 里的记录走 serde）同样收下
        let back: MatchRecord = serde_json::from_value(out).expect("反序列化");
        assert_eq!(back, rec);
    }

    /// R2：没有未知字段的旧记录写出来与以前逐字节相同（`extra` 空时不占键）。
    #[test]
    fn records_without_unknown_fields_serialize_unchanged() {
        let rec = sanitize_match_record(&json!({ "ts": 5, "result": "LOST" })).expect("清洗");
        assert!(rec.extra.is_empty());
        assert_eq!(
            serde_json::to_string(&rec).expect("序列化"),
            r#"{"ts":5,"result":"LOST","turns":0,"durationSec":0}"#
        );
    }

    #[test]
    fn identity_payload_matches_js_json_stringify() {
        // node -e 'console.log(JSON.stringify([1,"LOST",8,300,"GT_RANKED","FT_STANDARD",
        //   null,"MAGE","ROGUE",null,null,null,null,null,null,null,null,null]))'
        let payload = match_identity_payload(&rec(1));
        assert_eq!(
            payload,
            r#"[1,"LOST",8,300,"GT_RANKED","FT_STANDARD",null,"MAGE","ROGUE",null,null,null,null,null,null,null,null,null]"#
        );
    }

    #[test]
    fn record_key_prefers_source_key() {
        assert_eq!(match_record_key(&rec(7)), "source:m-7");
        let legacy = MatchRecord {
            source_key: None,
            ..rec(7)
        };
        let key = match_record_key(&legacy);
        assert!(key.starts_with("legacy:"));
        assert_eq!(key.len(), "legacy:".len() + 64);
        assert!(record_matches_key(&legacy, "ts:7"), "旧记录可用 ts: 回退键");
        assert!(
            !record_matches_key(&rec(7), "ts:7"),
            "有 sourceKey 时不接受 ts:"
        );
    }

    #[test]
    fn collision_family_is_stable() {
        let prefix = collision_family_prefix("m-1");
        assert!(prefix.starts_with("collision:v2:"));
        assert_eq!(prefix.len(), "collision:v2:".len() + 16 + 1);
        let key = collision_source_key(&rec(1), "m-1");
        assert!(key.starts_with(&prefix));
        assert_eq!(key.len(), prefix.len() + 64);
    }

    #[test]
    fn sanitize_rejects_bad_shape_and_clamps() {
        assert!(sanitize_match_record(&json!(null)).is_none());
        assert!(sanitize_match_record(&json!([1, 2])).is_none());
        assert!(sanitize_match_record(&json!({ "ts": "x", "result": "WON" })).is_none());
        assert!(sanitize_match_record(&json!({ "ts": 1, "result": "NOPE" })).is_none());
        let clean = sanitize_match_record(&json!({
            "ts": 1, "result": "WON", "turns": -3.9, "durationSec": 12.7,
            "bgPlace": 99, "bgRating": -5, "coinPlay": "nope",
            "rank": { "league": 99, "stars": -1, "legend": 0 },
        }))
        .expect("应通过");
        assert_eq!(clean.turns, 0, "Math.max(0, Math.floor(-3.9))");
        assert_eq!(clean.duration_sec, 12);
        assert_eq!(clean.bg_place, Some(8));
        assert_eq!(clean.bg_rating, Some(0));
        assert_eq!(clean.coin_play, None);
        assert_eq!(
            clean.rank,
            Some(RankMedal {
                league: Some(10),
                stars: Some(0),
                legend: Some(1),
                star_scale: None,
            })
        );
    }

    /// IR2-C-01：`stars` 是 StarLevel（1 = 青铜 10 … 50 = 钻石 1），落库保留 1–50；旧口径夹到 0–10，
    /// 白银及以上全被压成 10。量程标记 `starScale` 只认 50；旧记录（无标记）原样读回。
    #[test]
    fn sanitize_keeps_star_level_up_to_diamond_one() {
        let medal = |raw: Value| sanitize_match_rank(Some(&raw));
        // StarLevel 25 = 黄金 6、45 = 钻石 6：旧实现都读成 10
        assert_eq!(
            medal(json!({ "league": 5, "stars": 25, "starScale": 50 })),
            Some(RankMedal {
                league: Some(5),
                stars: Some(25),
                legend: None,
                star_scale: Some(50),
            })
        );
        assert_eq!(
            medal(json!({ "league": 5, "stars": 45, "starScale": 50 })).and_then(|m| m.stars),
            Some(45)
        );
        assert_eq!(
            medal(json!({ "stars": 50 })).and_then(|m| m.stars),
            Some(50)
        );
        // 大于 50 不是段位：丢掉 stars，传说名次照留；只剩一个越界 stars 时整枚徽章缺省
        assert_eq!(
            medal(json!({ "league": 5, "stars": 51, "legend": 1234, "starScale": 50 })),
            Some(RankMedal {
                league: Some(5),
                stars: None,
                legend: Some(1234),
                star_scale: Some(50),
            })
        );
        assert_eq!(medal(json!({ "stars": 99 })), None, "不把越界值夹成钻石 1");
        // 旧记录：没有量程标记，读回原样（渲染层对 stars == 10 判「不可靠」）
        assert_eq!(
            medal(json!({ "league": 5, "stars": 10 })),
            Some(RankMedal {
                league: Some(5),
                stars: Some(10),
                legend: None,
                star_scale: None,
            })
        );
        // 量程标记只认 50
        for bad in [json!(10), json!("50"), json!(null), json!(51)] {
            assert_eq!(
                medal(json!({ "stars": 3, "starScale": bad })).and_then(|m| m.star_scale),
                None,
                "{bad}"
            );
        }
    }

    fn medal(league: Option<i64>, stars: Option<i64>, legend: Option<i64>) -> RankMedal {
        RankMedal {
            league,
            stars,
            legend,
            star_scale: None,
        }
    }

    fn scaled_medal(league: i64, stars: i64) -> RankMedal {
        RankMedal {
            star_scale: Some(RANK_STAR_LEVEL_MAX),
            ..medal(Some(league), Some(stars), None)
        }
    }

    fn tier(tier: RankTier, n: i64) -> Option<RankLabelVM> {
        Some(RankLabelVM {
            legend: None,
            tier: Some(tier),
            n: Some(n),
        })
    }

    fn legend_label(n: i64) -> Option<RankLabelVM> {
        Some(RankLabelVM {
            legend: Some(n),
            tier: None,
            n: None,
        })
    }

    /// `rendererShared.test.ts`「rankMedalParts：StarLevel 1–50 → 青铜 10 … 钻石 1，传说名次优先；缺值 / 越界
    /// 不编段位（D1-20 / D2-10）」逐条平移。
    #[test]
    fn rank_label_matches_ts_rank_medal_parts() {
        assert_eq!(
            rank_label(&medal(None, Some(1), None)),
            tier(RankTier::Bronze, 10)
        );
        assert_eq!(
            rank_label(&medal(Some(5), Some(3), None)),
            tier(RankTier::Bronze, 8)
        );
        assert_eq!(rank_label(&scaled_medal(5, 10)), tier(RankTier::Bronze, 1));
        assert_eq!(
            rank_label(&medal(None, Some(11), None)),
            tier(RankTier::Silver, 10)
        );
        assert_eq!(
            rank_label(&medal(None, Some(46), None)),
            tier(RankTier::Diamond, 5)
        );
        assert_eq!(
            rank_label(&medal(None, Some(50), None)),
            tier(RankTier::Diamond, 1)
        );
        assert_eq!(
            rank_label(&medal(None, Some(51), Some(1234))),
            legend_label(1234)
        );
        assert_eq!(
            rank_label(&medal(None, Some(51), None)),
            None,
            "传说却没有名次：不编"
        );
        assert_eq!(rank_label(&medal(None, Some(0), None)), None);
        assert_eq!(rank_label(&medal(Some(5), None, None)), None);
        assert_eq!(
            rank_label(&medal(None, Some(31), None)),
            tier(RankTier::Platinum, 10)
        );
        assert_eq!(
            rank_label(&medal(None, Some(30), None)),
            tier(RankTier::Gold, 1)
        );
        // 线上形状与 TS 返回值相同：`{ tier, n }` / `{ legend }`
        assert_eq!(
            serde_json::to_value(rank_label(&medal(None, Some(46), None))).expect("序列化"),
            json!({ "tier": "diamond", "n": 5 })
        );
        assert_eq!(
            serde_json::to_value(rank_label(&medal(None, None, Some(7)))).expect("序列化"),
            json!({ "legend": 7 })
        );
    }

    /// `rendererShared.test.ts`「IR2-C-01：段位按 StarLevel 1–50 显示与打分；league 是联赛 id 不参与；旧记录 stars==10
    /// 无量程标记不可靠」+ `sharedTypes.test.ts`「E-08」「P2-31」逐条平移。
    #[test]
    fn match_rank_score_matches_ts_star_level_scoring() {
        assert_eq!(rank_label(&scaled_medal(5, 25)), tier(RankTier::Gold, 6));
        assert_eq!(rank_label(&scaled_medal(5, 45)), tier(RankTier::Diamond, 6));
        let score = |m: RankMedal| match_rank_score(&m);
        let s25 = score(scaled_medal(5, 25)).expect("黄金 6");
        let s45 = score(scaled_medal(5, 45)).expect("钻石 6");
        assert!(s45 > s25, "钻石 6（{s45}）应高于黄金 6（{s25}）");
        assert!(score(medal(Some(5), Some(2), None)) > score(medal(Some(5), Some(1), None)));
        assert_eq!(
            score(medal(Some(1), Some(25), None)),
            score(medal(Some(9), Some(25), None)),
            "league 不参与"
        );
        assert_eq!(score(medal(None, Some(25), None)), Some(25));
        assert!(score(medal(None, None, Some(20_000))) > score(medal(None, Some(50), None)));
        assert_eq!(
            score(medal(None, Some(51), None)),
            None,
            "传说却没有名次：不进折线"
        );
        assert_eq!(
            score(medal(Some(5), None, None)),
            None,
            "只有联赛 id：读不出段位"
        );

        // 旧记录（落库夹到 0–10、无量程标记）：stars == 10 分不清青铜 1 与被夹过的更高段位
        let legacy_clamped = medal(Some(5), Some(10), None);
        assert!(rank_medal_unreliable(&legacy_clamped));
        assert_eq!(rank_label(&legacy_clamped), None);
        assert_eq!(score(legacy_clamped), None);
        assert!(!rank_medal_unreliable(&scaled_medal(5, 10)));
        assert_eq!(score(scaled_medal(5, 10)), Some(10));
        assert!(!rank_medal_unreliable(&medal(Some(5), Some(9), None)));
        assert_eq!(
            rank_label(&medal(Some(5), Some(9), None)),
            tier(RankTier::Bronze, 2)
        );
        let legend_with_ten = medal(Some(5), Some(10), Some(321));
        assert!(!rank_medal_unreliable(&legend_with_ten));
        assert_eq!(rank_label(&legend_with_ten), legend_label(321));

        // E-08：非传说按 StarLevel；传说 = 基数 − 名次
        assert_eq!(score(medal(Some(5), Some(3), None)), Some(3));
        assert_eq!(
            score(medal(None, None, Some(120))),
            Some(MATCH_RANK_LEGEND_BASE - 120)
        );
        // P2-31：最差的传说也高于最高的非传说；名次越小分越高；超出上限的脏值不掉出传说域
        let top_star = score(medal(Some(5), Some(50), None)).expect("钻石 1");
        let low_star = score(medal(Some(5), Some(1), None)).expect("青铜 10");
        let worst = score(medal(None, None, Some(20_000))).expect("传说");
        let bad = score(medal(None, None, Some(12_000))).expect("传说");
        let mid = score(medal(None, None, Some(9961))).expect("传说");
        let best = score(medal(None, None, Some(1))).expect("传说");
        assert!(worst > top_star && worst > low_star);
        assert!(best > mid && mid > bad && bad > worst);
        assert!(score(medal(None, None, Some(99_999))).is_some_and(|s| s > top_star));
        assert_eq!(worst, 51, "传说分域下界 = 非传说上界 + 1");
    }

    /// WP-4C（R2）：旧记录没有 `bgOfferPicks` → 缺省；新记录原样读回；非法条目逐条丢弃。
    #[test]
    fn bg_offer_picks_are_optional_and_sanitized() {
        let old = sanitize_match_record(&json!({ "ts": 1, "result": "WON", "bgPlace": 3 }))
            .expect("旧记录照读");
        assert!(old.bg_offer_picks.is_none(), "旧记录不凭空长出选择记录");

        let raw = json!({
            "ts": 2, "result": "LOST", "gameType": "GT_BATTLEGROUNDS", "bgPlace": 5,
            "bgOfferPicks": [
                { "kind": "trinket", "offered": ["BG30_MagicItem_803", "", 7, "BG30_MagicItem_426"],
                  "chosen": "BG30_MagicItem_426" },
                { "kind": "darkGift", "offered": ["BG36_MidGameEffect_000t13"],
                  "chosen": "BG36_MidGameEffect_000t13" },
                { "kind": "anomaly", "offered": [], "chosen": "X" },
                { "kind": "trinket", "offered": ["A"], "chosen": "" },
                "junk"
            ]
        });
        let clean = sanitize_match_record(&raw).expect("应通过");
        let picks = clean.bg_offer_picks.as_ref().expect("有两条合法选择");
        assert_eq!(picks.len(), 2);
        assert_eq!(picks[0].kind, BgOfferKind::Trinket);
        assert_eq!(
            picks[0].offered,
            vec![
                "BG30_MagicItem_803".to_string(),
                "BG30_MagicItem_426".to_string()
            ],
            "空串与非字符串候选丢弃"
        );
        assert_eq!(picks[0].chosen, "BG30_MagicItem_426");
        assert_eq!(picks[1].kind, BgOfferKind::DarkGift);

        // 写回再读：键名与形状稳定（落盘即 serde 序列化）
        let text = serde_json::to_value(&clean).expect("序列化");
        assert_eq!(text["bgOfferPicks"][0]["kind"], json!("trinket"));
        assert_eq!(text["bgOfferPicks"][1]["kind"], json!("darkGift"));
        let again = sanitize_match_record(&text).expect("再读");
        assert_eq!(again.bg_offer_picks, clean.bg_offer_picks);

        // 全部非法 → 缺省，不留空数组
        let none = sanitize_match_record(&json!({
            "ts": 3, "result": "WON", "bgOfferPicks": [{ "kind": "?", "chosen": "x" }]
        }))
        .expect("应通过");
        assert!(none.bg_offer_picks.is_none());
        // 无选择记录的战绩序列化后不出现这个键
        let plain = serde_json::to_value(&old).expect("序列化");
        assert!(plain.get("bgOfferPicks").is_none());
    }

    #[test]
    fn played_and_timeline_are_filtered_then_capped() {
        let mut played = Vec::new();
        for i in 0..600 {
            played.push(json!({ "cardId": format!("C{i}"), "name": "x", "count": 1 }));
        }
        played.push(json!({ "cardId": 1 })); // 非法元素
        let clean = sanitize_match_record(&json!({
            "ts": 1, "result": "WON",
            "myPlayed": played,
            "timeline": [
                { "turn": 1, "side": "me", "cardId": "A", "name": "a" },
                { "turn": 1, "side": "x", "cardId": "B", "name": "b" },
            ],
        }))
        .expect("应通过");
        assert_eq!(clean.my_played.as_ref().map(Vec::len), Some(500));
        assert_eq!(clean.timeline.as_ref().map(Vec::len), Some(1));
    }

    #[test]
    fn clip_counts_utf16_units() {
        assert_eq!(clip_utf16("abcdef", 3), "abc");
        assert_eq!(clip_utf16("中文字符", 2), "中文");
        // 星际平面字符占 2 个码元：上限 1 时一个都放不下
        assert_eq!(clip_utf16("\u{1F600}a", 1), "");
        assert_eq!(clip_utf16("\u{1F600}a", 2), "\u{1F600}");
    }

    #[test]
    fn month_key_follows_timezone() {
        // 2026-01-31T23:00Z 在 UTC 是 1 月，在 UTC+8 已是 2 月
        let ts = 1_769_900_400_000;
        assert_eq!(match_month_key(ts, LocalTz::Fixed(0)), "2026-01");
        assert_eq!(match_month_key(ts, LocalTz::Fixed(480)), "2026-02");
    }

    #[test]
    fn duration_buckets_match_ts_thresholds() {
        assert_eq!(match_duration_bucket(299), "short");
        assert_eq!(match_duration_bucket(300), "mid");
        assert_eq!(match_duration_bucket(900), "mid");
        assert_eq!(match_duration_bucket(901), "long");
    }

    #[test]
    fn opp_name_hits_nickname_before_hash() {
        assert!(match_opp_name_hits(Some("Foo#1234"), "foo"));
        assert!(match_opp_name_hits(Some("Foo#1234"), "#12"));
        assert!(!match_opp_name_hits(None, "foo"));
        assert!(match_opp_name_hits(None, "  "), "空查询恒真");
    }

    #[test]
    fn stable_stringify_sorts_keys() {
        assert_eq!(
            stable_stringify(&json!({ "b": 1, "a": [2, { "d": 3, "c": 4 }] })),
            r#"{"a":[2,{"c":4,"d":3}],"b":1}"#
        );
    }

    /// WP-4A（R2）：旧记录没有 `oppArchetype` 照读；新字段原样往返；形状不对只丢这一项。
    #[test]
    fn opp_archetype_is_optional_and_sanitized() {
        let base = json!({ "ts": 1, "result": "WON", "turns": 5, "durationSec": 60 });
        let old = sanitize_match_record(&base).expect("旧记录照读");
        assert_eq!(old.opp_archetype, None);
        assert!(
            !serde_json::to_string(&old)
                .expect("序列化")
                .contains("oppArchetype"),
            "缺省时不写出（旧版本读回的字节形状不变）"
        );

        let mut with = base.clone();
        with["oppArchetype"] = json!({
            "id": "druid-attack-2609",
            "cloudId": 42204,
            "confidence": 0.812,
            "ambiguous": true,
            "backfilled": true
        });
        let rec = sanitize_match_record(&with).expect("新记录");
        let arch = rec.opp_archetype.clone().expect("字段保留");
        assert_eq!(arch.id, "druid-attack-2609");
        assert_eq!(arch.cloud_id, Some(42204));
        assert_eq!(arch.confidence, Some(0.812));
        assert_eq!(arch.ambiguous, Some(true));
        assert_eq!(arch.backfilled, Some(true));
        let back: Value = serde_json::to_value(&rec).expect("序列化");
        assert_eq!(back["oppArchetype"], with["oppArchetype"], "写回同形");
        // serde 直读（WAL / 快照之外的路径）同样兼容缺省
        let direct: MatchRecord = serde_json::from_value(base.clone()).expect("serde 直读");
        assert_eq!(direct.opp_archetype, None);

        for bad in [
            json!("druid"),
            json!({}),
            json!({ "id": "" }),
            json!({ "id": 7 }),
            json!(null),
        ] {
            let mut v = base.clone();
            v["oppArchetype"] = bad.clone();
            let rec = sanitize_match_record(&v).expect("畸形原型不丢整条战绩");
            assert_eq!(rec.opp_archetype, None, "{bad}");
        }
        let mut v = base;
        v["oppArchetype"] =
            json!({ "id": "x", "confidence": 7, "cloudId": 1.5, "ambiguous": "yes" });
        let arch = sanitize_match_record(&v)
            .and_then(|r| r.opp_archetype)
            .expect("id 在就留");
        assert_eq!(arch.confidence, Some(1.0), "置信夹到 [0,1]");
        assert_eq!(arch.cloud_id, None, "非整值 cloudId 丢掉");
        assert_eq!(arch.ambiguous, None, "非布尔不算");
    }

    /// 原型字段不进身份载荷：回填前后 legacy 键不变（WAL / 归档靠它去重）。
    #[test]
    fn opp_archetype_does_not_change_record_key() {
        let legacy = MatchRecord {
            source_key: None,
            ..rec(7)
        };
        let mut tagged = legacy.clone();
        tagged.opp_archetype = Some(MatchOppArchetype {
            id: "a".into(),
            backfilled: Some(true),
            ..MatchOppArchetype::default()
        });
        assert_eq!(match_record_key(&legacy), match_record_key(&tagged));
        assert!(same_match_fingerprint(&legacy, &tagged));
    }

    /// WP-4B（F1-02）R2：旧战绩没有 `mulligan` 照读、缺省不写出；新字段清洗后 JSON 往返一字不差
    /// （WAL / 归档 / spill 读回都走 `sanitize_match_record`，漏掉这个键重启后调度记录就没了）。
    #[test]
    fn mulligan_is_optional_and_round_trips() {
        let old = sanitize_match_record(&json!({ "ts": 1, "result": "WON" })).expect("旧记录照读");
        assert!(old.mulligan.is_none());
        let old_json = serde_json::to_value(&old).expect("序列化");
        assert!(old_json.get("mulligan").is_none(), "缺省不写出");

        let raw = json!({
            "ts": 2,
            "result": "LOST",
            "mulligan": {
                "initial": [
                    { "cardId": "A", "name": "甲", "advice": "keep" },
                    { "cardId": "B", "name": "乙", "advice": "bogus" },
                    { "cardId": "" },
                    { "cardId": 3 },
                    { "cardId": "C" }
                ],
                "replaced": [{ "cardId": "B", "name": "乙", "advice": "swap" }],
                "final": [
                    { "cardId": "A", "name": "甲" },
                    { "cardId": "C" },
                    { "cardId": "D", "name": "丁" }
                ],
                "coin": true
            }
        });
        let rec = sanitize_match_record(&raw).expect("新记录");
        let m = rec.mulligan.as_ref().expect("有调度记录");
        let ids = |list: &[MatchMulliganCard]| -> Vec<String> {
            list.iter().map(|c| c.card_id.clone()).collect()
        };
        assert_eq!(ids(&m.initial), ["A", "B", "C"]);
        assert_eq!(m.initial[0].advice, Some(MulliganAdvice::Keep));
        assert_eq!(m.initial[1].advice, None, "未知建议字面量丢弃");
        assert_eq!(m.initial[2].name, "C", "缺名回落 cardId");
        assert_eq!(ids(&m.replaced), ["B"]);
        assert_eq!(m.replaced[0].advice, None, "建议只认 initial");
        assert_eq!(ids(&m.final_hand), ["A", "C", "D"]);
        assert!(m.coin);

        let written = serde_json::to_value(&rec).expect("序列化");
        assert_eq!(
            written["mulligan"]["final"][2]["cardId"], "D",
            "契约键名是 final"
        );
        let back = sanitize_match_record(&written).expect("读回");
        assert_eq!(back, rec);
    }

    #[test]
    fn malformed_mulligan_is_dropped_not_the_record() {
        for bad in [
            json!(null),
            json!([1]),
            json!({ "initial": [] }),
            json!({ "initial": "A" }),
            json!({ "replaced": [{ "cardId": "A" }] }),
        ] {
            let rec = sanitize_match_record(&json!({ "ts": 1, "result": "WON", "mulligan": bad }))
                .expect("整条战绩不丢");
            assert!(rec.mulligan.is_none(), "{bad}");
        }
    }

    /// WASM 批 1：胜率色阶与 TS `arenaOfferWrTone` 同一组输入逐条对拍（`src/test/sharedModules.test.ts`
    /// 「IR-G3-02：竞技场选牌胜率色阶」）；分享图胜率条的 56 / 55 / 45 / 44 四点
    /// （`rendererShare.test.ts`，`shareRateColor` = 高 ok / 中 muted / 低 err）一并锁住。
    #[test]
    fn wr_tone_matches_ts_arena_offer_wr_tone() {
        for (wr, tone) in [
            (70.0, WrTone::High),
            (56.0, WrTone::High),
            (55.9, WrTone::Mid),
            (45.0, WrTone::Mid),
            (44.99, WrTone::Low),
            (0.0, WrTone::Low),
            (f64::NAN, WrTone::Low),
            // shareRateColor 四点
            (55.0, WrTone::Mid),
            (44.0, WrTone::Low),
        ] {
            assert_eq!(wr_tone(wr), tone, "{wr}");
        }
        assert_eq!(
            serde_json::to_value([WrTone::High, WrTone::Mid, WrTone::Low]).expect("序列化"),
            json!(["wr-high", "wr-mid", "wr-low"]),
            "线上字面量就是渲染层的类名"
        );
    }

    /// r10 补缺：战棋场均名次色档与 TS `placeShape`（`appMatches/ui.ts`）同阈值——hm-ui 原
    /// `metrics::place_shape_thresholds` 的三点（3.5 / 4.2 / 5）与 `rendererBgSplit.test.ts`「IR-H2-04」
    /// 指标卡④ 的 3.3（`value shape good`）平移过来，边界两侧各补一点。
    #[test]
    fn place_tone_matches_ts_place_shape() {
        for (avg, tone) in [
            (1.0, PlaceTone::Good),
            (10.0 / 3.0, PlaceTone::Good),
            (3.5, PlaceTone::Good),
            (3.51, PlaceTone::Neutral),
            (4.2, PlaceTone::Neutral),
            (4.99, PlaceTone::Neutral),
            (5.0, PlaceTone::Bad),
            (8.0, PlaceTone::Bad),
            (f64::NAN, PlaceTone::Neutral),
        ] {
            assert_eq!(place_tone(avg), tone, "{avg}");
        }
        assert_eq!(
            serde_json::to_value([PlaceTone::Good, PlaceTone::Neutral, PlaceTone::Bad])
                .expect("序列化"),
            json!(["good", "neutral", "bad"]),
            "线上字面量就是渲染层的形状类名"
        );
    }
}
