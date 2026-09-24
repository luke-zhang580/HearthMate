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

use hm_core::types::{ArenaDeckEntry, ArenaPick};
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
}

/// 竞技场开局码 → cardId × 张数（TS `decodeArenaDeckstring`，C2-03）。
///
/// 解不开的码与空码都给「不完整」（不抛错）；只看主牌区，与 TS 同。注意 36.0 起竞技场可以选到带
/// 备牌区的卡（改进计划 §3.5），这里不解备牌区——备牌区的牌是否进牌库按类型而定（见 hm-core
/// `rules::deck_model` 的 merge / attached / separate），并入权威牌集要另做。
#[must_use]
pub fn decode_arena_deckstring(
    code: &str,
    card_id_of: &dyn Fn(i64) -> Option<String>,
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
    out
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
