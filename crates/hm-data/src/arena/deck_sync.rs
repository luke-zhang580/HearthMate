//! 开局码 / 侧车牌集 → 权威牌集，以及选牌的张数与传说团队预览规范化
//! （TS：`src/main/arenaDeckSync.ts` + `arenaStore.ts` 里的 `*ArenaPicks*` 一组）。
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
//! # 卡组码解码是注入点
//!
//! `decodeDeckstring` 属 **W1-rules**（`hm_core::deckstring`）。本包声明
//! [`DeckstringDecoder`] 与 [`DbfToCardId`] 两个 trait，波次 2 接上真实实现；
//! 在那之前 `noteQueuedArenaDeckCode` 这条「只存码不解牌」的路径就已经能工作——
//! 这正是 TS 侧 D3 把「记开局码」与「解牌集」拆开的理由。

use hm_core::types::{ArenaDeckEntry, ArenaPick};
use indexmap::IndexMap;

use super::store::{ArenaStore, RarityLookup};

/// 面卡礼包归属查询（TS `packageOwnerOf`）：子卡 id → 它所属面卡 id。
pub type PackageOwnerFn<'a> = &'a dyn Fn(&str) -> Option<String>;

/// 挂起中的开局码上限（TS `MAX_PENDING_ARENA_CODES`）。
pub const MAX_PENDING_ARENA_CODES: usize = 16;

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

/// 卡组码解码（TS `decodeDeckstring`，属 W1-rules 的 `hm_core::deckstring`）。
pub trait DeckstringDecoder: std::fmt::Debug + Send + Sync {
    /// 解出 `(dbfId, count)` 列表；非法码返回 `None`。
    fn decode(&self, code: &str) -> Option<Vec<(i64, i64)>>;
}

/// dbfId → cardId（TS `cardsDb.getByDbf(dbf)?.id`，属 W1-cards-cloud）。
pub trait DbfToCardId: std::fmt::Debug + Send + Sync {
    /// 查 cardId；查不到返回 `None`。
    fn card_id_of(&self, dbf: i64) -> Option<String>;
}

/// 开局码解码结果（TS `ArenaDeckDecode`）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArenaDeckDecode {
    /// 已映射到 cardId 的槽位。
    pub slots: Vec<ArenaDeckEntry>,
    /// 码里声明的总张数。
    pub total_cards: i64,
    /// 成功映射的张数。
    pub mapped_cards: i64,
    /// 卡库里查不到的 dbfId。
    pub missing_dbfs: Vec<i64>,
    /// 是否完整（有牌且一个 dbf 都不缺）——**只有完整才允许整表替换**。
    pub complete: bool,
}

/// 解码开局码（TS `decodeArenaDeckstring`）。
#[must_use]
pub fn decode_arena_deckstring(
    code: &str,
    decoder: &dyn DeckstringDecoder,
    card_ids: &dyn DbfToCardId,
) -> ArenaDeckDecode {
    let Some(cards) = decoder.decode(code) else {
        return ArenaDeckDecode::default();
    };
    let mut out = ArenaDeckDecode::default();
    for (dbf, count) in cards {
        let n = count.min(30);
        if n <= 0 {
            continue;
        }
        out.total_cards += n;
        match card_ids.card_id_of(dbf) {
            None => out.missing_dbfs.push(dbf),
            Some(card_id) => {
                out.mapped_cards += n;
                out.slots.push(ArenaDeckEntry { card_id, count: n });
            }
        }
    }
    out.complete = out.total_cards > 0 && out.missing_dbfs.is_empty();
    out
}

/// 记住一条尚不能解码的开局码；超上限丢最旧（TS `rememberPendingArenaCode`）。
pub fn remember_pending_arena_code(
    pending_codes: &mut IndexMap<String, String>,
    deck_id: &str,
    code: &str,
    cap: usize,
) {
    if !pending_codes.contains_key(deck_id) && pending_codes.len() >= cap {
        pending_codes.shift_remove_index(0);
    }
    pending_codes.insert(deck_id.to_string(), code.to_string());
}

/// Decks.log 竞技场排队块 → store（TS `bindArenaQueueDeck`）。
///
/// **开局码本身先记到轮次上**（不依赖卡库）：对局靠牌表指纹钉轮次，时间窗只当兜底（D3）。
/// 解不全就把码挂起，卡库就绪后由 [`flush_pending_arena_queue_codes`] 重投。
pub fn bind_arena_queue_deck(
    store: &mut ArenaStore,
    deck_id: &str,
    code: &str,
    decoder: &dyn DeckstringDecoder,
    card_ids: &dyn DbfToCardId,
    pending_codes: &mut IndexMap<String, String>,
) -> bool {
    let deck_id = deck_id.trim();
    let code = code.trim();
    if deck_id.is_empty() || code.is_empty() {
        return false;
    }
    let noted = store.note_queued_arena_deck_code(deck_id, code);
    let decoded = decode_arena_deckstring(code, decoder, card_ids);
    if !decoded.complete {
        remember_pending_arena_code(pending_codes, deck_id, code, MAX_PENDING_ARENA_CODES);
        return noted;
    }
    pending_codes.shift_remove(deck_id);
    store.apply_queued_arena_deck(deck_id, &decoded.slots) || noted
}

/// 卡库就绪 / 刷新 / 切语言后重投全部挂起开局码（TS `flushPendingArenaQueueCodes`）。
pub fn flush_pending_arena_queue_codes(
    store: &mut ArenaStore,
    decoder: &dyn DeckstringDecoder,
    card_ids: &dyn DbfToCardId,
    pending_codes: &mut IndexMap<String, String>,
) -> bool {
    let snapshot: Vec<(String, String)> = pending_codes
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut any = false;
    for (deck_id, code) in snapshot {
        if bind_arena_queue_deck(store, &deck_id, &code, decoder, card_ids, pending_codes) {
            any = true;
        }
    }
    any
}

/// 卡库就绪后的统一补偿入口（TS `retryPendingArenaDecks`，规格 N03）。
pub fn retry_pending_arena_decks(
    store: &mut ArenaStore,
    decoder: &dyn DeckstringDecoder,
    card_ids: &dyn DbfToCardId,
    pending_codes: &mut IndexMap<String, String>,
    rarity: Option<std::sync::Arc<dyn RarityLookup>>,
) -> bool {
    if rarity.is_some() {
        store.set_rarity_of(rarity);
    }
    let queued = flush_pending_arena_queue_codes(store, decoder, card_ids, pending_codes);
    let clamped = store.clamp_all_picks();
    queued || clamped
}

/* ───────────────────────── 选牌规范化 ───────────────────────── */

/// 竞技场构筑规则：传说 1 张，其余最多 2 张（无稀有度信息时按 2）（TS `arenaPickMaxCopies`）。
#[must_use]
pub fn arena_pick_max_copies(rarity: Option<&str>) -> usize {
    if rarity.unwrap_or("").to_uppercase() == "LEGENDARY" {
        1
    } else {
        2
    }
}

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

/// 按张数上限裁剪选牌历史（保留先出现的）（TS `clampArenaPicksByCopyLimits`）。
#[must_use]
pub fn clamp_arena_picks_by_copy_limits(
    picks: &[ArenaPick],
    rarity_of: &dyn Fn(&str) -> Option<String>,
) -> Vec<ArenaPick> {
    let mut counts: IndexMap<String, usize> = IndexMap::new();
    let mut out = Vec::new();
    for p in picks {
        if p.card_id.is_empty() {
            continue;
        }
        let max = arena_pick_max_copies(rarity_of(&p.card_id).as_deref());
        let n = counts.get(&p.card_id).copied().unwrap_or(0);
        if n >= max {
            continue;
        }
        counts.insert(p.card_id.clone(), n + 1);
        out.push(p.clone());
    }
    out
}

/// 先折叠传说团队预览，再按张数上限裁剪（TS `normalizeArenaPicks`）。
#[must_use]
pub fn normalize_arena_picks(
    picks: &[ArenaPick],
    rarity: &dyn RarityLookup,
    package_owner_of: Option<PackageOwnerFn<'_>>,
    assume_browse: bool,
) -> Vec<ArenaPick> {
    let rarity_of = |id: &str| rarity.rarity_of(id);
    let legendary = |id: &str| is_legendary(rarity_of(id).as_deref());
    let collapsed =
        collapse_arena_legendary_browse_prefix(picks, &legendary, package_owner_of, assume_browse);
    clamp_arena_picks_by_copy_limits(&collapsed, &rarity_of)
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

    #[test]
    fn copy_limits_follow_rarity() {
        assert_eq!(arena_pick_max_copies(Some("legendary")), 1);
        assert_eq!(arena_pick_max_copies(Some("EPIC")), 2);
        assert_eq!(arena_pick_max_copies(None), 2, "无稀有度信息按 2");
    }

    #[test]
    fn clamp_keeps_earliest_copies() {
        let rarity = |id: &str| (id == "L").then(|| "LEGENDARY".to_string());
        let picks = vec![pick("A"), pick("A"), pick("A"), pick("L"), pick("L")];
        let out = clamp_arena_picks_by_copy_limits(&picks, &rarity);
        assert_eq!(out.len(), 3);
        assert_eq!(
            out.iter().map(|p| p.card_id.as_str()).collect::<Vec<_>>(),
            vec!["A", "A", "L"]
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

    #[derive(Debug)]
    struct FakeDecoder;
    impl DeckstringDecoder for FakeDecoder {
        fn decode(&self, code: &str) -> Option<Vec<(i64, i64)>> {
            match code {
                "FULL" => Some(vec![(1, 2), (2, 1)]),
                "PARTIAL" => Some(vec![(1, 2), (99, 1)]),
                _ => None,
            }
        }
    }

    #[derive(Debug)]
    struct FakeDbf;
    impl DbfToCardId for FakeDbf {
        fn card_id_of(&self, dbf: i64) -> Option<String> {
            (dbf < 10).then(|| format!("C{dbf}"))
        }
    }

    #[test]
    fn decode_reports_completeness() {
        let full = decode_arena_deckstring("FULL", &FakeDecoder, &FakeDbf);
        assert!(full.complete);
        assert_eq!(full.total_cards, 3);
        assert_eq!(full.mapped_cards, 3);
        let partial = decode_arena_deckstring("PARTIAL", &FakeDecoder, &FakeDbf);
        assert!(!partial.complete, "缺 dbf 映射即不完整，不得整表替换");
        assert_eq!(partial.missing_dbfs, vec![99]);
        let bad = decode_arena_deckstring("NOPE", &FakeDecoder, &FakeDbf);
        assert_eq!(bad, ArenaDeckDecode::default());
    }

    #[test]
    fn pending_codes_drop_oldest_over_cap() {
        let mut pending = IndexMap::new();
        for i in 0..20 {
            remember_pending_arena_code(
                &mut pending,
                &format!("d{i}"),
                "AAEB",
                MAX_PENDING_ARENA_CODES,
            );
        }
        assert_eq!(pending.len(), MAX_PENDING_ARENA_CODES);
        assert!(!pending.contains_key("d0"));
        assert!(pending.contains_key("d19"));
    }
}
