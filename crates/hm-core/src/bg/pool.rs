//! 战棋随从池。
//!
//! # 占用口径（B1）
//!
//! 「我方当前实际占着的份数」，不是「本局见过的份数」。旧口径按「任何非 Bob 控制、进 PLAY
//! 的随从都计一次」，有两处按设计就会失真：对手每场战斗的盘面都是新建实体，同一只随从每
//! 交手一次多扣一份；我方卖出从不回补。新口径只记我方占用（进我方 PLAY 或 HAND 即占用，
//! 离开即释放），因此：
//!
//! - Bob 商店与对手战斗盘面天然不计（控制者不是我）；
//! - 卖出 / 回手自动回补，无需识别日志里并不存在的「卖出」事件；
//! - 三连自然守恒：3 张普通离场 −3，金卡入场 +3，净 0。
//!
//! 代价（已在 UI 标注）：其他 7 位玩家的消耗日志不可见，「余 n」只是上界。
//! 战斗窗口内不释放：战斗中随从进墓地是过程态，战后会回到场上。

use std::sync::Arc;

use crate::bg::session::{is_golden_card_id, BgSession};
use crate::bg::view::bg_minion_in_available_races;
use crate::cards_db::{BgCard, BgMinionPool, CardsDb};
use hm_contract::bg::{
    BgCardRefVM, BgPoolMinionVM, BgPoolTierVM, BgPoolVM, BgShopSlotVM, BG_POOL_MECHANICS,
};

/// 战棋共享池每酒馆等级份数（T1–T7）。
///
/// 出处（2026-09-09 核对）：Hearthstone Wiki「Battlegrounds」条目的
/// 「Tavern Tier / Copies of each minion」表，本日抓取实读为
/// 1→15、2→15、3→13、4→11、5→9、6→7、7→5。
/// `@firestone-hs/reference-data` 与 `simulate-bgs-battle` 均未收录每等级份数常量，
/// 无法交叉核对；本表为单一来源，改版后需重新核对。
/// 单人与 Duo 同表（wiki.gg 2026-09 核对；ROADMAP §4 Q8）。
pub const BG_POOL_COPIES_BY_TIER: [(i64, i64); 7] =
    [(1, 15), (2, 15), (3, 13), (4, 11), (5, 9), (6, 7), (7, 5)];

/// 表内最高酒馆等级；更高等级视为未知，不再按 T1 口径估计。
pub const BG_POOL_MAX_TIER: i64 = 7;

/// 酒馆等级未知（无 `techLevel`）时的份数：取 T1 口径。
pub const BG_POOL_DEFAULT_COPIES: i64 = BG_POOL_COPIES_BY_TIER[0].1;

/// 战棋随从根 id：剥金色后缀 `_G` / `_g`（金卡 / 三连体一条算 3 张池份）。
///
/// 份数表、本函数与 [`bg_pool_copies_for_tier`] / [`bg_pool_remaining`] 统一在本模块实现。后缀判定与
/// [`is_golden_card_id`] 的 `(?i)_G$` 同口径，按字节做、不分配。
#[must_use]
pub fn bg_pool_base_id(card_id: &str) -> &str {
    let b = card_id.as_bytes();
    if b.len() >= 2 && b[b.len() - 2] == b'_' && (b[b.len() - 1] | 0x20) == b'g' {
        // 末两字节都是 ASCII，切点必在字符边界上
        return &card_id[..card_id.len() - 2];
    }
    card_id
}

/// 金卡 id 前缀：池内随从的金卡多数是 `TB_BaconUps_<n>`（与普通卡 id 无字面关系）。
const BACON_UPS_PREFIX: &str = "TB_BaconUps_";

/// 占用记账用的归一：返回 `(池卡根 id, 是否金卡)`。
///
/// 1. `_G` 后缀 → 剥后缀，金卡；
/// 2. 金卡实体（`premium`）或 `TB_BaconUps_*`：快照没有 `battlegroundsNormalDbfId`
///    （build 251952 实查），兜底按「同名 + 同 techLevel 的池卡」归一，命中即按金卡计；
///    同等级里找不到同名池卡就原样返回（宁可不扣也不扣错）；
/// 3. 其余原样。
///
/// 快照 build 251952 里 127 张 `TB_BaconUps_*` 中能这样归一的是 15 只池内随从（zhCN / enUS 一致），
/// 其余是已退池随从、衍生物与附魔，本就不在池里。
#[must_use]
pub fn bg_pool_base_of(card_id: &str, premium: bool, cards: &dyn CardsDb) -> (String, bool) {
    if is_golden_card_id(card_id) {
        return (bg_pool_base_id(card_id).to_string(), true);
    }
    let ups = card_id.starts_with(BACON_UPS_PREFIX);
    if premium || ups {
        if let Some(base) = pool_card_by_name_and_tier(card_id, cards) {
            return (base, true);
        }
    }
    (card_id.to_string(), premium)
}

/// 同名 + 同 techLevel 的池卡 id（不含自身）。
fn pool_card_by_name_and_tier(card_id: &str, cards: &dyn CardsDb) -> Option<String> {
    let card = cards.get(card_id)?;
    let tier = card.tech_level?;
    let pool = cards.bg_minions_by_tier();
    let bucket = pool.get(&tier)?;
    if bucket.iter().any(|c| c.id == card_id) {
        // 自己就是池卡
        return None;
    }
    bucket
        .iter()
        .find(|c| c.name == card.name)
        .map(|c| c.id.clone())
}

/// Duo 专属随从：卡号 `BGDUO_*` / `BGDUO31_*` / `BGDUO33_*`…。快照没有
/// `BG_DUO_EXCLUSIVE`（3166）字段，按前缀判；单人局的池子不该列出它们（build 251952 里 28 张，
/// wiki.gg 列出的 17 张 Duo 专属全在其中）。
#[must_use]
pub fn is_bg_duo_exclusive(card_id: &str) -> bool {
    card_id
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("BGDUO"))
}

/// 某等级的池份数。`tier` 缺省 → 默认份数；表外等级（0、8+）→ `None`，
/// 调用方应当隐藏「剩余」而不是拿 T1 份数去减。
#[must_use]
pub fn bg_pool_copies_for_tier(tier: Option<i64>) -> Option<i64> {
    let Some(tier) = tier else {
        return Some(BG_POOL_DEFAULT_COPIES);
    };
    BG_POOL_COPIES_BY_TIER
        .iter()
        .find(|(t, _)| *t == tier)
        .map(|(_, copies)| *copies)
}

/// 剩余份数；份数未知（表外等级）→ `None`，调用方不显示「剩余」。
#[must_use]
pub fn bg_pool_remaining(seen: i64, copies: Option<i64>) -> Option<i64> {
    copies.map(|copies| (copies - seen.max(0)).max(0))
}

/// [`build_bg_pool_vm`] 的记忆化缓存：按卡库池身份 + 占用修订号 + 部落键 +
/// Duo 口径及可用酒馆等级命中。由 [`crate::bg::ops::BgOps`] 持有，一局一份。
#[derive(Debug, Clone)]
pub struct BgPoolCache {
    by_tier: BgMinionPool,
    seen_rev: u64,
    /// B1：部落过滤与 Duo 口径都会改变整份 VM，命中缓存前必须一起比对
    races_key: String,
    duo: bool,
    available_tiers: Vec<i64>,
    vm: BgPoolVM,
    /// 这份 VM 的身份（进程内唯一，每次重建取新号）
    id: u64,
}

/// [`BgPoolCache::id`] 的发号器：进程内单调、从 1 起，跨局 / 跨实例不重号。
static NEXT_POOL_VM_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl BgPoolCache {
    /// 这份随从池 VM 的身份：命中缓存时不变，重建即换新号。
    ///
    /// 宿主拿它当 `bgPool` 分片的版本号——池没变就不必为了取指纹把 20–25 KB 的池再序列化一遍。
    #[must_use]
    pub fn id(&self) -> u64 {
        self.id
    }

    fn hits(
        &self,
        by_tier: &BgMinionPool,
        seen_rev: u64,
        races_key: &str,
        duo: bool,
        available_tiers: &[i64],
    ) -> bool {
        Arc::ptr_eq(&self.by_tier, by_tier)
            && self.seen_rev == seen_rev
            && self.races_key == races_key
            && self.duo == duo
            && self.available_tiers == available_tiers
    }
}

/// Tavern tiers the lobby can offer, plus Tier 7 when our current effect grants access.
fn available_tavern_tiers(session: &BgSession, player_id: i64) -> Vec<i64> {
    let anomaly = session.bg_anomaly_card_id.as_deref();
    match anomaly {
        Some("BG27_Anomaly_100") => return vec![3, 4, 5, 6],
        Some("BG27_Anomaly_800") => return vec![1, 2, 3, 4],
        Some("BG27_Anomaly_101") => return vec![1, 3, 5],
        Some("BG27_Anomaly_102") => return vec![2, 4, 6],
        _ => {}
    }
    let tier_seven = anomaly == Some("BG27_Anomaly_504")
        || (player_id > 0
            && (session
                .bg_hero_power_by_pid
                .get(&player_id)
                .is_some_and(|power| power.card_id == "BG27_HERO_801p2")
                || session
                    .bg_my_trinkets
                    .values()
                    .any(|id| id == "BG30_MagicItem_993")
                || session
                    .bg_quest_reward_eids
                    .values()
                    .any(|q| q.pid == player_id && q.card_id == "BG33_Reward_010")));
    let first = if anomaly == Some("BG27_Anomaly_556") {
        2
    } else {
        1
    };
    (first..=if tier_seven { 7 } else { 6 }).collect()
}

/// 组装随从池 VM。非战棋局由调用方返回 `None`。
///
/// 组内序**原样沿用** [`crate::cards_db::CardsDb::bg_minions_by_tier`]（已按 cost → 卡名排好），
/// 档位按 tier 升序；过滤后为空的档整档不出。
pub fn build_bg_pool_vm(
    session: &BgSession,
    by_tier: &BgMinionPool,
    seen_rev: u64,
    is_duo: bool,
    player_id: i64,
    cache: &mut Option<BgPoolCache>,
) -> BgPoolVM {
    // B1：本局轮出的部落不该继续占着列表——它们已经不会再出现在酒馆里。
    // 部落未知（内存侧车没给 AvailableRaces）时不过滤，见 bg_minion_in_available_races。
    let races_key = session
        .bg_available_races
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join(",");
    let available_tiers = available_tavern_tiers(session, player_id);
    if let Some(cached) = cache.as_ref() {
        if cached.hits(by_tier, seen_rev, &races_key, is_duo, &available_tiers) {
            return cached.vm.clone();
        }
    }
    let mut tiers = Vec::new();
    for &tier in &available_tiers {
        let Some(cards) = by_tier.get(&tier) else {
            continue;
        };
        let copies = bg_pool_copies_for_tier(Some(tier));
        let minions: Vec<BgPoolMinionVM> = cards
            .iter()
            .filter(|c| is_duo || !is_bg_duo_exclusive(&c.id))
            .filter(|c| bg_minion_in_available_races(&c.races, &session.bg_available_races))
            .map(|c| pool_minion_vm(session, c, copies))
            .collect();
        if minions.is_empty() {
            continue;
        }
        tiers.push(BgPoolTierVM { tier, minions });
    }
    let vm = BgPoolVM { tiers };
    *cache = Some(BgPoolCache {
        by_tier: Arc::clone(by_tier),
        seen_rev,
        races_key,
        duo: is_duo,
        available_tiers,
        vm: vm.clone(),
        id: NEXT_POOL_VM_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
    });
    vm
}

fn pool_minion_vm(session: &BgSession, card: &BgCard, copies: Option<i64>) -> BgPoolMinionVM {
    let mine = session
        .bg_pool_seen
        .get(bg_pool_base_id(&card.id))
        .copied()
        .unwrap_or(0);
    BgPoolMinionVM {
        card_id: card.id.clone(),
        name: card.name.clone(),
        races: card.races.clone(),
        mechanics: bg_mechanic_keys(card.mechanic_tags.iter().map(String::as_str)),
        // 没占用时 `seen` 缺省、`remaining` 直接给整份额；占着时才扣
        seen: (mine > 0).then_some(mine),
        remaining: if mine > 0 {
            bg_pool_remaining(mine, copies)
        } else {
            copies
        },
    }
}

fn bg_mechanic_keys<'a>(tags: impl Iterator<Item = &'a str> + Clone) -> Vec<String> {
    BG_POOL_MECHANICS
        .iter()
        .map(|(key, _)| *key)
        .filter(|key| {
            tags.clone().any(|tag| {
                let normalized = match tag {
                    "END_OF_TURN_TRIGGER" => "END_OF_TURN",
                    "MODULAR" => "MAGNETIC",
                    "BACON_ACTIVATE_TOOLTIP" => "INTERACTABLE_OBJECT",
                    tag => tag,
                };
                normalized == *key
            })
        })
        .map(str::to_owned)
        .collect()
}

pub(crate) fn bg_shop_slot(
    entity_id: i64,
    position: i64,
    card_id: &str,
    minion: bool,
    premium: bool,
    cards: &dyn CardsDb,
) -> BgShopSlotVM {
    let card = cards.get_by_alias(card_id);
    let (base, golden) = if minion {
        bg_pool_base_of(card_id, premium, cards)
    } else {
        (card_id.to_owned(), false)
    };
    let mechanics = card.map_or_else(Vec::new, |card| {
        bg_mechanic_keys(
            card.mechanics
                .as_deref()
                .unwrap_or_default()
                .iter()
                .chain(card.bg_referenced_tags.as_deref().unwrap_or_default())
                .map(String::as_str),
        )
    });
    BgShopSlotVM {
        entity_id,
        position,
        minion_card_id: minion.then(|| card_id.to_owned()),
        spell: (!minion).then(|| BgCardRefVM {
            card_id: card_id.to_owned(),
            name: card
                .map(|card| card.name.as_str())
                .filter(|name| !name.is_empty())
                .unwrap_or(card_id)
                .to_owned(),
        }),
        normal_card_id: (base != card_id).then_some(base),
        tier: card
            .and_then(|card| card.tech_level)
            .filter(|tier| *tier > 0),
        mechanics,
        races: card.and_then(|card| card.races.clone()).unwrap_or_default(),
        golden: (golden || (minion && card_id.starts_with(BACON_UPS_PREFIX))).then_some(true),
        ..BgShopSlotVM::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_id_strips_golden_suffix() {
        assert_eq!(bg_pool_base_id("BG26_135_G"), "BG26_135");
        assert_eq!(bg_pool_base_id("BG26_135_g"), "BG26_135");
        assert_eq!(bg_pool_base_id("BG26_135"), "BG26_135");
    }

    #[test]
    fn copies_table_is_single_sourced() {
        assert_eq!(bg_pool_copies_for_tier(Some(1)), Some(15));
        assert_eq!(bg_pool_copies_for_tier(Some(7)), Some(5));
        assert_eq!(
            bg_pool_copies_for_tier(Some(8)),
            None,
            "表外等级不得按 T1 估计"
        );
        assert_eq!(bg_pool_copies_for_tier(Some(0)), None);
        assert_eq!(bg_pool_copies_for_tier(None), Some(BG_POOL_DEFAULT_COPIES));
        assert_eq!(BG_POOL_COPIES_BY_TIER.len() as i64, BG_POOL_MAX_TIER);
    }

    /// 缓存命中时身份不变（宿主据此复用 `bgPool` 分片、不再序列化取指纹），
    /// 任一命中条件变了即重建换新号。
    #[test]
    fn pool_vm_identity_is_stable_on_cache_hits_and_renewed_on_rebuild() {
        let session = BgSession::default();
        let by_tier = BgMinionPool::default();
        let mut cache: Option<BgPoolCache> = None;
        build_bg_pool_vm(&session, &by_tier, 0, false, 0, &mut cache);
        let first = cache.as_ref().map(BgPoolCache::id).expect("建过即有身份");
        build_bg_pool_vm(&session, &by_tier, 0, false, 0, &mut cache);
        assert_eq!(cache.as_ref().map(BgPoolCache::id), Some(first), "命中缓存");
        build_bg_pool_vm(&session, &by_tier, 1, false, 0, &mut cache);
        let second = cache.as_ref().map(BgPoolCache::id).expect("重建");
        assert_ne!(second, first, "占用修订号变了：重建换新号");
        build_bg_pool_vm(&session, &by_tier, 1, true, 0, &mut cache);
        assert_ne!(
            cache.as_ref().map(BgPoolCache::id),
            Some(second),
            "Duo 口径变了"
        );
        // 卡库换了一份池（身份按 Arc 判）：同样重建
        let other = BgMinionPool::default();
        let before = cache.as_ref().map(BgPoolCache::id);
        build_bg_pool_vm(&session, &other, 1, true, 0, &mut cache);
        assert_ne!(cache.as_ref().map(BgPoolCache::id), before);
    }

    /// Duo 与单人同一份份数表：Duo 局的「余 n」照常给出。
    #[test]
    fn duo_pool_keeps_remaining_counts() {
        let minion = BgCard {
            id: "BG_A".to_string(),
            name: "甲".to_string(),
            tech_level: Some(3),
            ..BgCard::default()
        };
        let by_tier: BgMinionPool = Arc::new([(3, vec![minion])].into_iter().collect());
        let vm = build_bg_pool_vm(&BgSession::default(), &by_tier, 0, true, 0, &mut None);
        assert_eq!(vm.tiers[0].minions[0].remaining, Some(13));
    }

    #[test]
    fn remaining_never_goes_negative_and_hides_when_unknown() {
        assert_eq!(bg_pool_remaining(3, Some(15)), Some(12));
        assert_eq!(bg_pool_remaining(99, Some(15)), Some(0));
        assert_eq!(bg_pool_remaining(-1, Some(15)), Some(15));
        assert_eq!(bg_pool_remaining(3, None), None);
    }

    #[test]
    fn tier_six_seven_and_out_of_table_tier_remaining_counts() {
        let card = |id: &str, tier: i64| BgCard {
            id: id.to_string(),
            name: id.to_string(),
            tech_level: Some(tier),
            ..BgCard::default()
        };
        let by_tier: BgMinionPool = Arc::new(
            [
                (6, vec![card("BG_T6", 6)]),
                (7, vec![card("BG_T7", 7)]),
                (9, vec![card("BG_T9", 9)]),
            ]
            .into_iter()
            .collect(),
        );
        // 默认对局只列出 T1–T6，T6 份数为 7
        let normal = build_bg_pool_vm(&BgSession::default(), &by_tier, 0, false, 1, &mut None);
        assert_eq!(normal.tiers.len(), 1);
        assert_eq!(normal.tiers[0].tier, 6);
        assert_eq!(normal.tiers[0].minions[0].remaining, Some(7));

        // 畸变解锁 T7 时列出 T7（份数 5）；表外 T9 不在可用酒馆等级且份数表返回 None
        let mut session = BgSession {
            bg_anomaly_card_id: Some("BG27_Anomaly_504".to_string()),
            ..BgSession::default()
        };
        session.bg_pool_seen.insert("BG_T7".to_string(), 2);
        let with_t7 = build_bg_pool_vm(&session, &by_tier, 1, false, 1, &mut None);
        assert_eq!(
            with_t7.tiers.iter().map(|t| t.tier).collect::<Vec<_>>(),
            vec![6, 7]
        );
        assert_eq!(with_t7.tiers[1].minions[0].remaining, Some(3));
        assert_eq!(bg_pool_copies_for_tier(Some(9)), None);
        assert_eq!(bg_pool_remaining(0, bg_pool_copies_for_tier(Some(9))), None);
    }
}
