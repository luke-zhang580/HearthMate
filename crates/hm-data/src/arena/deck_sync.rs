//! 开局码 / 侧车牌集 → 权威牌集，以及选牌的张数与传说团队预览规范化
//! （TS：`archive/electron-ts:src/main/arenaDeckSync.ts` + `arenaStore.ts` 里的 `*ArenaPicks*` 一组）。
//!
//! # 提交优先级（规格 N03 / X-01）
//!
//! 完整来源整表替换，错一帧下一帧即纠正；**只有残缺的 contains 才合并**：
//!
//! | 优先级 | 来源 | 权威 | 整表替换 | 备注 |
//! | --- | --- | --- | --- | --- |
//! | 1 | 重抽 snapshot（`run.redrafting` 期的 `finish_contains`） | 是 | 是 | 并清 `redrafting` |
//! | 2 | 完整开局码 | 是 | 是 | 重抽过的轮次须过 [`deckstring_covers_deck`] |
//! | 3 | 侧车 slots | 是 | 是 | 重抽期与非重抽期都替换，**不清** `redrafting` |
//! | 4 | contains 快照（非重抽） | 否 | 否 | 张数只升不降，不删未列出的牌 |
//! | 5 | 部分解码 / 空映射 | 否 | 否 | 不提交，保留 pending |
//!
//! # 开局码的解码
//!
//! 「记开局码」与「解牌集」拆开（TS D3）：开局码先记到轮次上（不依赖卡库），
//! 解码在 [`decode_arena_deckstring`]（dbfId → cardId 查表由调用方注入，卡库读锁在它外面取），
//! 完整才整表替换（[`super::store::ArenaStore::bind_decoded_arena_deck`]），不完整挂起、
//! 卡库就绪 / 刷新 / 切语言时重投（C2-03；TS `arenaDeckSync.ts:bindArenaQueueDeck`）。
//!
//! # 备牌区（IR2-I-08）
//!
//! 开局码的备牌区随主牌区一起解出、存在 `ArenaRun.sideboards`。**「组卡时并入牌库」类**
//! （`deckModel.json` 的 `merge`，指挥官贝阿特丽克丝：每张 ×10）按份数并入轮次的牌表——竞技场页
//! 牌表展示、逐抓评分 / 套分、三选一的卡组修正都用 [`arena_deck_with_sideboards`] 的结果，与悬浮层
//! 记牌（tracker `apply_active_deck` 同样按份数并入牌库）同口径；`separate` / `attached` 类
//! （E.T.C. 的乐队、奇利亚斯的模块、下水道之王的违禁野兽）不进牌库，单列展示。
//!
//! `ArenaRun.deck` 本身存**并入前的主牌区**：侧车 `m_draftDeck` 的牌表带不带并入的复制还待真机
//! 确认（⏳），重抽快照同理。凡是写入 / 比对牌集的地方（权威牌集写入、重抽守卫、侧车指纹）一律先经
//! [`strip_merged_sideboard_copies`] 归一到并入前的口径——两种口径的同一副牌读成同一副，不来回翻、
//! 不误判陈旧。

use hm_core::types::{ArenaDeckEntry, ArenaPick, ArenaSideboardEntry};
use indexmap::IndexMap;

use super::store::RarityLookup;

/// 面卡礼包归属查询（TS `packageOwnerOf`）：子卡 id → 它所属面卡 id。
pub type PackageOwnerFn<'a> = &'a dyn Fn(&str) -> Option<String>;

/// 一条牌集来源的提交规则（TS `ARENA_DECK_SOURCE_RULES`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaDeckSourceRule {
    /// 来源名。
    pub source: &'static str,
    /// 是否权威来源。
    pub authoritative: bool,
    /// 是否整表替换。
    pub replace: bool,
    /// 是否要过重抽守卫。
    pub redraft_guard: bool,
}

/// 五条规则，顺序即优先级（TS `ARENA_DECK_SOURCE_RULES`）。
pub const ARENA_DECK_SOURCE_RULES: [ArenaDeckSourceRule; 5] = [
    ArenaDeckSourceRule {
        source: "redraft-snapshot",
        authoritative: true,
        replace: true,
        redraft_guard: false,
    },
    ArenaDeckSourceRule {
        source: "complete-deckstring",
        authoritative: true,
        replace: true,
        redraft_guard: true,
    },
    ArenaDeckSourceRule {
        source: "sidecar-slots",
        authoritative: true,
        replace: true,
        redraft_guard: false,
    },
    ArenaDeckSourceRule {
        source: "contains-snapshot",
        authoritative: false,
        replace: false,
        redraft_guard: false,
    },
    ArenaDeckSourceRule {
        source: "partial-deckstring",
        authoritative: false,
        replace: false,
        redraft_guard: false,
    },
];

/* ───────────────────────── 开局码解码 ───────────────────────── */

/// [`decode_arena_deckstring`] 的结果（TS `ArenaDeckDecode`，C2-03）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArenaDeckDecode {
    /// 已映射到 cardId 的槽（张数 clamp 到 1–30）。
    pub slots: Vec<ArenaDeckEntry>,
    /// 码里的总张数。
    pub total_cards: i64,
    /// 其中查得到 cardId 的张数。
    pub mapped_cards: i64,
    /// 查不到的 dbfId（卡库未就绪 / 新卡）。
    pub missing_dbfs: Vec<i64>,
    /// 有牌且全部映射上：只有这时才能当权威牌集整表替换（规格 N03 优先级 2）。
    pub complete: bool,
    /// 备牌区（IR2-I-08）：主人与牌都查得到 cardId 的条目；查不到的跳过、不影响 `complete`
    /// （主牌区照常整表替换，备牌区是附带信息，卡库追上后随下一次解码补齐）。
    pub sideboards: Vec<ArenaSideboardEntry>,
}

/// 备牌区主人 → 「组卡时并入牌库」的份数（[`decode_arena_deckstring_full`] 的注入查询）。
///
/// 参数是主人的 cardId（查不到时 `None`）与 dbfId；只有 `deckModel.json` 里的 `merge` 类
/// （指挥官贝阿特丽克丝）返回 `Some(份数)`，其余类型与未登记的主人返回 `None`。
pub type SideboardMergeCopiesFn<'a> = &'a dyn Fn(Option<&str>, i64) -> Option<i64>;

/// 竞技场开局码 → cardId × 张数（TS `decodeArenaDeckstring`，C2-03）。
///
/// 解不开的码与空码都给「不完整」（不抛错）。备牌区照样解出（IR2-I-08），但不知道哪些是
/// 「组卡时并入牌库」类——要这一项用 [`decode_arena_deckstring_full`]。
#[must_use]
pub fn decode_arena_deckstring(
    code: &str,
    card_id_of: &dyn Fn(i64) -> Option<String>,
) -> ArenaDeckDecode {
    decode_arena_deckstring_full(code, card_id_of, &|_, _| None)
}

/// [`decode_arena_deckstring`] + 备牌区类型（IR2-I-08）。
///
/// 36.0 起竞技场可以选到带备牌区的卡（改进计划 §3.5：E.T.C. 的乐队、奇利亚斯豪华版 3000 的模块、
/// 指挥官贝阿特丽克丝的并入随从、下水道之王的违禁野兽），此前开局码的备牌区段整段丢弃，竞技场页
/// 牌表与悬浮层记牌（tracker 按 `deckModel.json` 处理备牌区）口径不一。解码层把备牌区放在
/// [`ArenaDeckDecode::sideboards`]、`slots` 只含主牌区（存进 `ArenaRun.deck` 的就是这份并入前的
/// 主牌区）；「组卡时并入牌库」类按份数并入牌表在取数时做（[`arena_deck_with_sideboards`]，见模块文档）。
#[must_use]
pub fn decode_arena_deckstring_full(
    code: &str,
    card_id_of: &dyn Fn(i64) -> Option<String>,
    merge_copies_of: SideboardMergeCopiesFn<'_>,
) -> ArenaDeckDecode {
    let Ok(def) = hm_core::deckstring::decode_deckstring(code) else {
        return ArenaDeckDecode::default();
    };
    let mut out = ArenaDeckDecode::default();
    for (dbf, count) in def.cards {
        let n = count.min(30);
        if n <= 0 {
            continue;
        }
        out.total_cards += n;
        match card_id_of(dbf).filter(|id| !id.is_empty()) {
            Some(card_id) => {
                out.mapped_cards += n;
                out.slots.push(ArenaDeckEntry { card_id, count: n });
            }
            None => out.missing_dbfs.push(dbf),
        }
    }
    out.complete = out.total_cards > 0 && out.missing_dbfs.is_empty();
    for sb in &def.sideboards {
        let n = sb.count.min(30);
        if n <= 0 {
            continue;
        }
        let owner = card_id_of(sb.owner).filter(|id| !id.is_empty());
        let (Some(owner_card_id), Some(card_id)) = (
            owner.clone(),
            card_id_of(sb.card).filter(|id| !id.is_empty()),
        ) else {
            continue;
        };
        let merge_copies = merge_copies_of(owner.as_deref(), sb.owner);
        match out
            .sideboards
            .iter_mut()
            .find(|e| e.owner_card_id == owner_card_id && e.card_id == card_id)
        {
            Some(existing) => existing.count = (existing.count + n).min(30),
            None => out.sideboards.push(ArenaSideboardEntry {
                owner_card_id,
                card_id,
                count: n,
                merge_copies,
            }),
        }
    }
    out
}

/// 一条「组卡时并入牌库」的备牌区条目并入牌库的张数（张数 × 份数，夹到
/// [`hm_core::rules::deck_model::MERGE_COPIES_MAX`] 以内）；不是并入类返回 `None`。
fn merged_copies_of(entry: &ArenaSideboardEntry) -> Option<i64> {
    let copies = entry.merge_copies?;
    let n = entry
        .count
        .max(0)
        .saturating_mul(copies.max(0))
        .min(hm_core::rules::deck_model::MERGE_COPIES_MAX);
    (n > 0).then_some(n)
}

/// 并入前的主牌区 + 「组卡时并入牌库」类备牌区按份数并入（IR2-I-08）：竞技场页牌表、逐抓评分 / 套分、
/// 三选一卡组修正用的牌表。
///
/// 只并主人还在主牌区里的条目（重抽把主人换掉后，旧开局码留下的备牌区不再算数）；同一张牌已在主牌区
/// 时加到那一条上，否则追加在末尾。`separate` / `attached` 类（没有 `merge_copies`）不进牌库，不并。
#[must_use]
pub fn arena_deck_with_sideboards(
    deck: &[ArenaDeckEntry],
    sideboards: &[ArenaSideboardEntry],
) -> Vec<ArenaDeckEntry> {
    let mut out = deck.to_vec();
    for entry in sideboards {
        let Some(merged) = merged_copies_of(entry) else {
            continue;
        };
        if !deck
            .iter()
            .any(|d| d.card_id == entry.owner_card_id && d.count > 0)
        {
            continue;
        }
        match out.iter_mut().find(|d| d.card_id == entry.card_id) {
            Some(row) => row.count = row.count.saturating_add(merged),
            None => out.push(ArenaDeckEntry {
                card_id: entry.card_id.clone(),
                count: merged,
            }),
        }
    }
    out
}

/// 把牌表归一到**并入前的主牌区**（IR2-I-08；[`arena_deck_with_sideboards`] 的逆）。
///
/// 侧车 `m_draftDeck` / 重抽快照的牌表带不带贝阿特丽克丝组卡并入的复制还待真机确认（⏳），两种口径都要
/// 读成同一副：某条并入类条目的主人在牌表里、且那张牌的张数 ≥ 并入张数时，认为并入的复制在表里、减掉；
/// 不够就是不含并入的口径，原样保留。同名牌合并成一条，顺序按首次出现，减到 0 的条目去掉。
///
/// 局限：主牌区里本来就有 ≥ 并入张数（10）的同一张牌时会被误减——竞技场一副 30 张里同名 10 张以上
/// 只可能是坏数据。
#[must_use]
pub fn strip_merged_sideboard_copies(
    deck: &[ArenaDeckEntry],
    sideboards: &[ArenaSideboardEntry],
) -> Vec<ArenaDeckEntry> {
    let mut counts: IndexMap<String, i64> = IndexMap::new();
    for row in deck {
        *counts.entry(row.card_id.clone()).or_insert(0) += row.count;
    }
    for entry in sideboards {
        let Some(merged) = merged_copies_of(entry) else {
            continue;
        };
        if counts
            .get(entry.owner_card_id.as_str())
            .copied()
            .unwrap_or(0)
            <= 0
        {
            continue;
        }
        if let Some(have) = counts.get_mut(entry.card_id.as_str()) {
            if *have >= merged {
                *have -= merged;
            }
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(card_id, count)| ArenaDeckEntry { card_id, count })
        .collect()
}

/* ───────────────────────── 选牌规范化 ───────────────────────── */

fn is_legendary(rarity: Option<&str>) -> bool {
    rarity.unwrap_or("").to_uppercase() == "LEGENDARY"
}

/// 开局「传说随从团队」三选一的预览折叠（TS `collapseArenaLegendaryBrowsePrefix`）。
///
/// 预览未选中的两队也会打出 `Client chooses`。折叠开头连续多张**不同**传说，
/// 只保留最终确认的那张面卡；其后的非传说 / 普通选牌不动。
///
/// - 前缀内出现重复 id → 视为再次点开 / 确认，取最后一次；
/// - 给了 `package_owner_of` 且前缀后第一张属于某面卡礼包 → 取该面卡；
/// - 否则无法判断时**不折叠**（交给快照 / 日志缓冲路径）；
/// - `assume_browse`（规格 A-22）：调用方已确知这段前缀是在「卡库未就绪」的重放里
///   落下的，此时按 `commit_legendary_browse` 同口径取最后一张，使结果与卡库就绪时一致。
#[must_use]
pub fn collapse_arena_legendary_browse_prefix(
    picks: &[ArenaPick],
    is_legendary_id: &dyn Fn(&str) -> bool,
    package_owner_of: Option<PackageOwnerFn<'_>>,
    assume_browse: bool,
) -> Vec<ArenaPick> {
    let mut i = 0usize;
    while i < picks.len() && is_legendary_id(&picks[i].card_id) {
        i += 1;
    }
    if i < 2 {
        return picks.to_vec();
    }
    let prefix = &picks[..i];
    let ids: Vec<&str> = prefix.iter().map(|p| p.card_id.as_str()).collect();
    let unique: indexmap::IndexSet<&str> = ids.iter().copied().collect();
    if unique.len() < 2 {
        return picks.to_vec();
    }
    let mut selected: Option<String> = None;
    if i < picks.len() {
        if let Some(owner_of) = package_owner_of {
            if let Some(owner) = owner_of(&picks[i].card_id) {
                if unique.contains(owner.as_str()) {
                    selected = Some(owner);
                }
            }
        }
    }
    if selected.is_none() {
        let mut seen: indexmap::IndexSet<&str> = indexmap::IndexSet::new();
        let mut has_dup = false;
        for id in &ids {
            if !seen.insert(*id) {
                has_dup = true;
            }
        }
        if has_dup {
            selected = ids.last().map(|s| (*s).to_string());
        }
    }
    if selected.is_none() && assume_browse {
        selected = ids.last().map(|s| (*s).to_string());
    }
    let Some(selected) = selected else {
        return picks.to_vec();
    };
    let Some(row) = prefix.iter().rev().find(|p| p.card_id == selected) else {
        return picks.to_vec();
    };
    let mut out = vec![row.clone()];
    out.extend_from_slice(&picks[i..]);
    out
}

/// 选牌历史规范化：折叠传说团队预览（TS `normalizeArenaPicks` 的前一半）。
///
/// **不按稀有度裁张数**（B3-15）：现行竞技场不限张数（传说团队、礼包都能带来第三张同名牌，
/// 真实夹具里有 CAP_105×3）。TS 沿用的「传说 1、其余 2」上限已删；它顺带挡住的重放重复
/// 改由 [`super::store::ArenaStore`] 按事件（同卡 + 同日志时刻）去重。
#[must_use]
pub fn normalize_arena_picks(
    picks: &[ArenaPick],
    rarity: &dyn RarityLookup,
    package_owner_of: Option<PackageOwnerFn<'_>>,
    assume_browse: bool,
) -> Vec<ArenaPick> {
    let legendary = |id: &str| is_legendary(rarity.rarity_of(id).as_deref());
    collapse_arena_legendary_browse_prefix(picks, &legendary, package_owner_of, assume_browse)
        .into_iter()
        .filter(|p| !p.card_id.is_empty())
        .collect()
}

/// 重抽守卫（TS `deckstringCoversDeck`，规格 X-01）。
///
/// `incoming` 是否**按张数覆盖**当前牌组。重抽后 contains 快照缺套牌包复份（26 张）时，
/// 重抽后的完整开局码（30 张）仍能通过；重抽前的陈旧开局码缺少换进来的新牌，判 `false`，
/// 调用方应丢弃而不是覆盖重抽后的牌组。`existing` 为空视为覆盖（无可比对象）。
#[must_use]
pub fn deckstring_covers_deck(
    incoming: &[ArenaDeckEntry],
    existing: Option<&[ArenaDeckEntry]>,
) -> bool {
    let Some(existing) = existing.filter(|e| !e.is_empty()) else {
        return true;
    };
    let mut have: IndexMap<&str, i64> = IndexMap::new();
    for row in incoming {
        if row.card_id.is_empty() {
            continue;
        }
        *have.entry(row.card_id.as_str()).or_insert(0) += row.count.max(0);
    }
    for row in existing {
        if row.card_id.is_empty() || row.count <= 0 {
            continue;
        }
        if have.get(row.card_id.as_str()).copied().unwrap_or(0) < row.count {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(id: &str) -> ArenaPick {
        ArenaPick {
            card_id: id.to_string(),
            name: id.to_string(),
        }
    }

    fn entry(id: &str, count: i64) -> ArenaDeckEntry {
        ArenaDeckEntry {
            card_id: id.to_string(),
            count,
        }
    }

    fn code_of(cards: Vec<(i64, i64)>) -> String {
        hm_core::deckstring::encode_deckstring(&hm_core::deckstring::DeckDefinition {
            cards,
            heroes: vec![7],
            format: 2,
            ..Default::default()
        })
        .expect("编码")
    }

    /// C2-03：开局码解码——全部映射上才算完整；缺 dbf（卡库未就绪 / 新卡）只给部分槽、不完整。
    #[test]
    fn deckstring_decode_is_complete_only_when_every_dbf_maps() {
        let code = code_of(vec![(1, 2), (2, 3), (3, 1)]);
        let full = |dbf: i64| Some(format!("C{dbf}"));
        let got = decode_arena_deckstring(&code, &full);
        assert!(got.complete);
        assert_eq!((got.total_cards, got.mapped_cards), (6, 6));
        assert!(
            got.slots.iter().any(|e| e.card_id == "C2" && e.count == 3),
            "竞技场不限张数：3 张照记"
        );
        let partial = |dbf: i64| (dbf != 2).then(|| format!("C{dbf}"));
        let got = decode_arena_deckstring(&code, &partial);
        assert!(!got.complete);
        assert_eq!(got.missing_dbfs, vec![2]);
        assert_eq!(got.mapped_cards, 3);
        assert!(!decode_arena_deckstring("not a deck", &full).complete);
        assert!(!decode_arena_deckstring("", &full).complete);
    }

    /// IR2-I-08：开局码的备牌区不再整段丢弃——E.T.C. 的三张乐队成员、贝阿特丽克丝的并入随从都解出来，
    /// 放在 `sideboards`（解码层 `slots` 只含主牌区、存进 `ArenaRun.deck` 的是并入前的口径，完整性照旧只看
    /// 主牌区；并入牌表在取数时做，见 `merged_sideboard_copies_join_the_deck_and_strip_back_both_ways`）；并入类带份数。
    #[test]
    fn deckstring_decode_keeps_sideboards_apart_from_main_slots() {
        use hm_core::deckstring::SideboardCard;
        let code = hm_core::deckstring::encode_deckstring(&hm_core::deckstring::DeckDefinition {
            cards: vec![(90749, 1), (126621, 1), (2, 2)],
            heroes: vec![7],
            format: 2,
            sideboards: vec![
                SideboardCard {
                    card: 11,
                    owner: 90749,
                    count: 1,
                },
                SideboardCard {
                    card: 12,
                    owner: 90749,
                    count: 1,
                },
                SideboardCard {
                    card: 13,
                    owner: 90749,
                    count: 1,
                },
                SideboardCard {
                    card: 21,
                    owner: 126621,
                    count: 1,
                },
            ],
        })
        .expect("编码带备牌区的码");
        let ids = |dbf: i64| -> Option<String> {
            Some(match dbf {
                90749 => "ETC_080".to_string(),
                126621 => "JAIL_397".to_string(),
                other => format!("C{other}"),
            })
        };
        let merge = |owner: Option<&str>, _dbf: i64| (owner == Some("JAIL_397")).then_some(10);
        let got = decode_arena_deckstring_full(&code, &ids, &merge);
        assert!(got.complete, "主牌区全部映射上");
        assert_eq!(got.total_cards, 4, "备牌区不计入主牌区张数");
        assert!(
            got.slots
                .iter()
                .all(|e| !["C11", "C12", "C13", "C21"].contains(&e.card_id.as_str())),
            "备牌区不并进主牌区：{:?}",
            got.slots
        );
        let band: Vec<&str> = got
            .sideboards
            .iter()
            .filter(|e| e.owner_card_id == "ETC_080")
            .map(|e| e.card_id.as_str())
            .collect();
        assert_eq!(band, ["C11", "C12", "C13"], "E.T.C. 的乐队三张都在");
        assert!(got
            .sideboards
            .iter()
            .filter(|e| e.owner_card_id == "ETC_080")
            .all(|e| e.merge_copies.is_none()));
        let beatrix = got
            .sideboards
            .iter()
            .find(|e| e.owner_card_id == "JAIL_397")
            .expect("贝阿特丽克丝的并入随从");
        assert_eq!(
            (beatrix.card_id.as_str(), beatrix.merge_copies),
            ("C21", Some(10))
        );
        // 不注入类型查询的旧入口：备牌区照样解出，只是不知道份数
        let plain = decode_arena_deckstring(&code, &ids);
        assert_eq!(plain.sideboards.len(), 4);
        assert!(plain.sideboards.iter().all(|e| e.merge_copies.is_none()));
        // 备牌区的牌卡库还查不到：跳过该条，主牌区完整性不受影响
        let no_band = |dbf: i64| (!(11..=13).contains(&dbf)).then(|| ids(dbf)).flatten();
        let partial = decode_arena_deckstring_full(&code, &no_band, &merge);
        assert!(partial.complete);
        assert_eq!(partial.sideboards.len(), 1);
    }

    /// IR2-I-08（用户裁决）：「组卡时并入牌库」类按份数并进牌表，其余类型不并；主人不在主牌区时不并。
    /// 归一到并入前的主牌区对「含 / 不含并入复制」两种口径给出同一副——侧车与重抽快照的口径待真机，
    /// 重抽守卫拿归一后的主牌区与开局码比，两种口径都不把重抽后的新码误判成陈旧码。
    #[test]
    fn merged_sideboard_copies_join_the_deck_and_strip_back_both_ways() {
        let sb = |owner: &str, card: &str, copies: Option<i64>| ArenaSideboardEntry {
            owner_card_id: owner.to_string(),
            card_id: card.to_string(),
            count: 1,
            merge_copies: copies,
        };
        let sideboards = vec![
            sb("ETC_080", "BAND_1", None),
            sb("ETC_080", "BAND_2", None),
            sb("JAIL_397", "MINI", Some(10)),
        ];
        let main = vec![entry("ETC_080", 1), entry("JAIL_397", 1), entry("C2", 2)];
        let with = arena_deck_with_sideboards(&main, &sideboards);
        assert_eq!(
            with,
            vec![
                entry("ETC_080", 1),
                entry("JAIL_397", 1),
                entry("C2", 2),
                entry("MINI", 10)
            ],
            "贝阿特丽克丝 ×10 并进牌表，E.T.C. 的乐队不进牌库"
        );
        // 两种口径归一到同一副主牌区
        assert_eq!(strip_merged_sideboard_copies(&with, &sideboards), main);
        assert_eq!(strip_merged_sideboard_copies(&main, &sideboards), main);
        // 主牌区本来就有同一张：并入加在那一条上，剥回来还是原张数
        let main_with_mini = vec![entry("JAIL_397", 1), entry("MINI", 1)];
        let joined = arena_deck_with_sideboards(&main_with_mini, &sideboards);
        assert_eq!(joined, vec![entry("JAIL_397", 1), entry("MINI", 11)]);
        assert_eq!(
            strip_merged_sideboard_copies(&joined, &sideboards),
            main_with_mini
        );
        // 主人不在主牌区（重抽换掉了）：旧开局码的备牌区不并、也不剥
        let no_owner = vec![entry("C2", 2), entry("MINI", 10)];
        assert_eq!(arena_deck_with_sideboards(&no_owner, &sideboards), no_owner);
        assert_eq!(
            strip_merged_sideboard_copies(&no_owner, &sideboards),
            no_owner
        );
        // 重抽守卫：轮次牌集按两种口径之一存着，重抽后的新开局码（主牌区）都算覆盖
        let incoming = vec![entry("ETC_080", 1), entry("JAIL_397", 1), entry("C2", 2)];
        for existing in [&main, &with] {
            let existing_main = strip_merged_sideboard_copies(existing, &sideboards);
            assert!(deckstring_covers_deck(
                &incoming,
                Some(existing_main.as_slice())
            ));
        }
        assert!(
            !deckstring_covers_deck(&incoming, Some(with.as_slice())),
            "不归一就会把新码误判成陈旧码（少 10 张并入牌）"
        );
    }

    #[derive(Debug)]
    struct OnlyL;
    impl RarityLookup for OnlyL {
        fn rarity_of(&self, card_id: &str) -> Option<String> {
            (card_id == "L").then(|| "LEGENDARY".to_string())
        }
    }

    /// B3-15：竞技场不限张数——规范化只折叠传说团队预览，不按稀有度裁张数。
    #[test]
    fn normalize_keeps_every_copy() {
        let picks = vec![
            pick("A"),
            pick("A"),
            pick("A"),
            pick("L"),
            pick("B"),
            pick("L"),
        ];
        let out = normalize_arena_picks(&picks, &OnlyL, None, false);
        assert_eq!(
            out.iter().map(|p| p.card_id.as_str()).collect::<Vec<_>>(),
            vec!["A", "A", "A", "L", "B", "L"]
        );
    }

    #[test]
    fn browse_prefix_collapses_only_with_evidence() {
        let legendary = |id: &str| id.starts_with('L');
        let browse = vec![pick("L1"), pick("L2"), pick("L3"), pick("A")];
        // 没有重复、没有礼包线索、也没说是重放：不折叠
        assert_eq!(
            collapse_arena_legendary_browse_prefix(&browse, &legendary, None, false).len(),
            4
        );
        // 说了是重放：取最后确认的那一张
        let out = collapse_arena_legendary_browse_prefix(&browse, &legendary, None, true);
        assert_eq!(
            out.iter().map(|p| p.card_id.as_str()).collect::<Vec<_>>(),
            vec!["L3", "A"]
        );
        // 前缀里出现重复：也按「最后一次确认」折叠
        let repeated = vec![pick("L1"), pick("L2"), pick("L1"), pick("A")];
        let out = collapse_arena_legendary_browse_prefix(&repeated, &legendary, None, false);
        assert_eq!(
            out.iter().map(|p| p.card_id.as_str()).collect::<Vec<_>>(),
            vec!["L1", "A"]
        );
    }

    #[test]
    fn browse_prefix_uses_package_owner_when_available() {
        let legendary = |id: &str| id.starts_with('L');
        let owner = |id: &str| (id == "CHILD").then(|| "L2".to_string());
        let picks = vec![pick("L1"), pick("L2"), pick("L3"), pick("CHILD")];
        let out = collapse_arena_legendary_browse_prefix(&picks, &legendary, Some(&owner), false);
        assert_eq!(
            out.iter().map(|p| p.card_id.as_str()).collect::<Vec<_>>(),
            vec!["L2", "CHILD"],
            "礼包子卡指认了面卡，取那张"
        );
    }

    #[test]
    fn single_legendary_prefix_is_left_alone() {
        let legendary = |_: &str| true;
        let picks = vec![pick("L1"), pick("L1")];
        assert_eq!(
            collapse_arena_legendary_browse_prefix(&picks, &legendary, None, true).len(),
            2,
            "前缀里只有一个不同 id，不是团队预览"
        );
    }

    #[test]
    fn covers_deck_requires_every_copy() {
        let existing = vec![entry("A", 2), entry("B", 1)];
        assert!(deckstring_covers_deck(
            &[entry("A", 2), entry("B", 1), entry("C", 1)],
            Some(&existing)
        ));
        assert!(
            !deckstring_covers_deck(&[entry("A", 1), entry("B", 1)], Some(&existing)),
            "少一张复份就不算覆盖"
        );
        assert!(
            !deckstring_covers_deck(&[entry("A", 2)], Some(&existing)),
            "缺一整张牌不算覆盖"
        );
        assert!(deckstring_covers_deck(&[], None), "没有可比对象视为覆盖");
        assert!(deckstring_covers_deck(&[], Some(&[])));
    }
}
