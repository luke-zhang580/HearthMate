//! 战棋饰品 / 黑暗赠礼选择。
//!
//! 三件事，全是纯函数（会话读写在 [`crate::bg::ops`]）：
//!
//! 1. **识别选择时刻**：`discover`（`EntityChoices`，`ChoiceType=GENERAL`）的来源是饰品槽位
//!    （`BG30_Trinket_1st/2nd`）或候选全是饰品 → 饰品四选一；来源是黑暗赠礼钮
//!    （`BG36_Button_DarkGift`）或候选身上挂着礼品附魔 → 黑暗赠礼三选一（[`classify_bg_offer`]）。
//! 2. **结算选了哪个**：日志的 `EntitiesChosen` 只发选择结束、不带选中项，于是按后果认——
//!    饰品是槽位经 `CHANGE_ENTITY` 变成候选之一（[`pick_trinket`]），黑暗赠礼是候选实体进了我方
//!    手牌 / 场上（[`pick_dark_gift`]）。认不出就不记，不猜。
//! 3. **本机统计**：从战绩的 `bgOfferPicks` 派生「出现次数 / 选取次数 / 选取后平均名次」，
//!    单人与 Duo 分桶（Duo 名次只有 1–4，混算没有意义，见 [`bg_offer_personal_stats`]）。
//!
//! 真实形态：饰品见 `fixtures/golden/power/real-bg-duo-206605/input.log` 第 24391 行起
//! （候选 FULL_ENTITY 进 SETASIDE、`Source` 是槽位、选后槽位 CHANGE_ENTITY 成选中项）；
//! 黑暗赠礼（第 14 赛季）手头没有真实日志，钮的 cardId 与礼品附魔形态取自卡库快照
//! （`BG36_Button_DarkGift`「Dark Discovery」、`BG36_MidGameEffect_000tN` 法术 /
//! `…tNe` 附魔），⏳ 待真机复核。

use std::sync::OnceLock;

use indexmap::IndexMap;
use regex::Regex;

use crate::bg::session::{is_bg_trinket_card, is_bg_trinket_slot};
use crate::events::DiscoverChoice;
use hm_contract::bg::{BgOfferCandidateVM, BgOfferKind, BgOfferVM, MatchBgOfferPick};
use hm_contract::game_type::is_battlegrounds_duo;
use hm_contract::types::MatchRecord;

/// 进行中的一次选择（`BgSession::bg_offer`）。
///
/// 选择窗口关闭（`EntitiesChosen`）后仍保留到认出选中项、或下一次选择到来为止：
/// 饰品槽位的 `CHANGE_ENTITY` 在选择结束之后才到。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgPendingOffer {
    pub kind: BgOfferKind,
    /// `EntityChoices` 的 id（`DiscoverEnd` 按它对上号）
    pub choice_id: i64,
    /// 选择窗口还开着：只有这时 VM 才出候选表
    pub open: bool,
    pub candidates: Vec<BgOfferCandidate>,
}

/// 候选之一。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgOfferCandidate {
    pub entity_id: i64,
    pub card_id: String,
    /// 黑暗赠礼：识别时就认出的礼品（统计口径 id）。饰品恒 `None`（口径 id 就是 cardId）。
    pub gift_id: Option<String>,
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("常量正则必然可编译"))
}

/// 黑暗赠礼钮（`BG36_Button_DarkGift`，卡库类型 `GAME_MODE_BUTTON`）。
#[must_use]
pub fn is_dark_gift_button(card_id: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"(?i)^BG\d+_Button_DarkGift").is_match(card_id)
}

/// 礼品法术或礼品附魔 → 统计口径 id（礼品法术 cardId）。
///
/// `BG36_MidGameEffect_000t13e` → `BG36_MidGameEffect_000t13`；`…000t2e2` → `…000t2`；
/// `…000t28te` → `…000t28t`；法术本身原样返回；其它 → `None`。
#[must_use]
pub fn dark_gift_stat_id(card_id: &str) -> Option<String> {
    static ENCH: OnceLock<Regex> = OnceLock::new();
    static SPELL: OnceLock<Regex> = OnceLock::new();
    if let Some(caps) =
        re(&ENCH, r"(?i)^(BG\d+_MidGameEffect_[A-Za-z0-9_]+?)e\d*$").captures(card_id)
    {
        return caps.get(1).map(|m| m.as_str().to_string());
    }
    re(&SPELL, r"(?i)^BG\d+_MidGameEffect_[A-Za-z0-9_]+$")
        .is_match(card_id)
        .then(|| card_id.to_string())
}

/// 挂在某个实体上的黑暗赠礼（附魔反查：`ench_parent` 附魔 → 宿主，`ench_cards` 附魔 → cardId）。
#[must_use]
pub fn dark_gift_attached(
    entity_id: i64,
    ench_parent: &IndexMap<i64, i64>,
    ench_cards: &IndexMap<i64, String>,
) -> Option<String> {
    if entity_id <= 0 {
        return None;
    }
    ench_parent
        .iter()
        .filter(|(_, parent)| **parent == entity_id)
        .find_map(|(ench, _)| ench_cards.get(ench).and_then(|id| dark_gift_stat_id(id)))
}

/// 本次 `discover` 是不是饰品 / 黑暗赠礼选择；是则给出候选表（窗口处于打开状态）。
///
/// - `card_type_of`：卡库类型（饰品判定优先信它；查不到时退回 id 形态）；
/// - `gift_of`：实体身上挂着的礼品（见 [`dark_gift_attached`]）。
#[must_use]
pub fn classify_bg_offer(
    choice_id: i64,
    source_card_id: Option<&str>,
    cards: &[DiscoverChoice],
    card_type_of: impl Fn(&str) -> Option<String>,
    gift_of: impl Fn(i64) -> Option<String>,
) -> Option<BgPendingOffer> {
    let cards: Vec<&DiscoverChoice> = cards.iter().filter(|c| !c.card_id.is_empty()).collect();
    if cards.is_empty() {
        return None;
    }
    let source = source_card_id.unwrap_or("");
    let all_trinkets = cards.iter().all(|c| {
        !is_bg_trinket_slot(&c.card_id)
            && is_bg_trinket_card(card_type_of(&c.card_id).as_deref(), &c.card_id)
    });
    if is_bg_trinket_slot(source) || all_trinkets {
        return Some(BgPendingOffer {
            kind: BgOfferKind::Trinket,
            choice_id,
            open: true,
            candidates: cards
                .iter()
                .map(|c| BgOfferCandidate {
                    entity_id: c.entity_id,
                    card_id: c.card_id.clone(),
                    gift_id: None,
                })
                .collect(),
        });
    }
    let gifts: Vec<Option<String>> = cards
        .iter()
        .map(|c| gift_of(c.entity_id).or_else(|| dark_gift_stat_id(&c.card_id)))
        .collect();
    if !is_dark_gift_button(source) && gifts.iter().all(Option::is_none) {
        return None;
    }
    Some(BgPendingOffer {
        kind: BgOfferKind::DarkGift,
        choice_id,
        open: true,
        candidates: cards
            .iter()
            .zip(gifts)
            .map(|(c, gift_id)| BgOfferCandidate {
                entity_id: c.entity_id,
                card_id: c.card_id.clone(),
                gift_id,
            })
            .collect(),
    })
}

/// 候选的统计口径 id：饰品 = cardId；黑暗赠礼 = 礼品（识别时认出的优先，否则现查）。
fn stat_id_of(
    kind: BgOfferKind,
    c: &BgOfferCandidate,
    gift_of: &impl Fn(i64) -> Option<String>,
) -> Option<String> {
    match kind {
        BgOfferKind::Trinket => Some(c.card_id.clone()),
        BgOfferKind::DarkGift => c.gift_id.clone().or_else(|| gift_of(c.entity_id)),
    }
}

/// 选择窗口打开时的候选表 VM（统计字段由 hm-app 按云端 / 本机数据叠上去）。
#[must_use]
pub fn bg_offer_vm(
    offer: Option<&BgPendingOffer>,
    name_of: impl Fn(&str) -> String,
    gift_of: impl Fn(i64) -> Option<String>,
) -> Option<BgOfferVM> {
    let offer = offer.filter(|o| o.open && !o.candidates.is_empty())?;
    let candidates = offer
        .candidates
        .iter()
        .map(|c| {
            let stat_id = stat_id_of(offer.kind, c, &gift_of);
            let gift_name = match offer.kind {
                BgOfferKind::DarkGift => stat_id.as_deref().map(&name_of),
                BgOfferKind::Trinket => None,
            };
            BgOfferCandidateVM {
                card_id: c.card_id.clone(),
                name: name_of(&c.card_id),
                stat_id,
                gift_name,
                ..BgOfferCandidateVM::default()
            }
        })
        .collect();
    Some(BgOfferVM {
        kind: offer.kind,
        candidates,
    })
}

/// 饰品结算：槽位变成了 `card_id`，它在候选里就记一条（不在 = 另一回事，不记）。
#[must_use]
pub fn pick_trinket(offer: &BgPendingOffer, card_id: &str) -> Option<MatchBgOfferPick> {
    if offer.kind != BgOfferKind::Trinket || card_id.is_empty() {
        return None;
    }
    offer
        .candidates
        .iter()
        .any(|c| c.card_id == card_id)
        .then(|| MatchBgOfferPick {
            kind: BgOfferKind::Trinket,
            offered: offer.candidates.iter().map(|c| c.card_id.clone()).collect(),
            chosen: card_id.to_string(),
        })
}

/// 黑暗赠礼结算：候选实体 `entity_id` 进了我方手牌 / 场上；选中项的礼品认不出就不记。
#[must_use]
pub fn pick_dark_gift(
    offer: &BgPendingOffer,
    entity_id: i64,
    gift_of: impl Fn(i64) -> Option<String>,
) -> Option<MatchBgOfferPick> {
    if offer.kind != BgOfferKind::DarkGift || entity_id <= 0 {
        return None;
    }
    let chosen = offer
        .candidates
        .iter()
        .find(|c| c.entity_id == entity_id)
        .and_then(|c| stat_id_of(offer.kind, c, &gift_of))?;
    Some(MatchBgOfferPick {
        kind: BgOfferKind::DarkGift,
        offered: offer
            .candidates
            .iter()
            .filter_map(|c| stat_id_of(offer.kind, c, &gift_of))
            .collect(),
        chosen,
    })
}

/* ═════════════════════ 本机统计（战绩派生） ═════════════════════ */

/// 本机战绩里一个统计口径 id 的累计。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BgOfferPersonalStat {
    /// 出现在候选里的次数
    pub offered: i64,
    /// 选了它的次数
    pub picked: i64,
    /// 选了它、且那局有名次的局数
    pub placed: i64,
    /// 上面那些局的名次之和
    pub place_sum: i64,
}

impl BgOfferPersonalStat {
    /// 选取后的平均名次；没有带名次的局时 `None`（不写 0）。
    #[must_use]
    pub fn avg_place(&self) -> Option<f64> {
        (self.placed > 0).then(|| self.place_sum as f64 / self.placed as f64)
    }
}

/// 按模式分桶的本机统计：单人名次 1–8、Duo 名次 1–4，两种口径不能混算。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgOfferPersonalStats {
    pub solo: IndexMap<String, BgOfferPersonalStat>,
    pub duo: IndexMap<String, BgOfferPersonalStat>,
}

impl BgOfferPersonalStats {
    /// 当前对局模式的那一桶。
    #[must_use]
    pub fn bucket(&self, game_type: Option<&str>) -> &IndexMap<String, BgOfferPersonalStat> {
        if is_battlegrounds_duo(game_type) {
            &self.duo
        } else {
            &self.solo
        }
    }
}

/// 从战绩派生本机统计（只看带 `bgOfferPicks` 的记录；旧记录没有这个字段，自然不计）。
///
/// 同一局里两次选择都给出了同一个 id 就各记一次出现；选中项不在候选里（手改过的战绩）
/// 也补记一次出现，保证选取率不超过 100%。
#[must_use]
pub fn bg_offer_personal_stats<'a>(
    records: impl IntoIterator<Item = &'a MatchRecord>,
) -> BgOfferPersonalStats {
    let mut out = BgOfferPersonalStats::default();
    for r in records {
        let Some(picks) = r.bg_offer_picks.as_ref().filter(|p| !p.is_empty()) else {
            continue;
        };
        let bucket = if is_battlegrounds_duo(r.game_type.as_deref()) {
            &mut out.duo
        } else {
            &mut out.solo
        };
        for pick in picks {
            if pick.chosen.is_empty() {
                continue;
            }
            for id in pick.offered.iter().filter(|id| !id.is_empty()) {
                bucket.entry(id.clone()).or_default().offered += 1;
            }
            let entry = bucket.entry(pick.chosen.clone()).or_default();
            entry.picked += 1;
            if !pick.offered.contains(&pick.chosen) {
                entry.offered += 1;
            }
            if let Some(place) = r.bg_place.filter(|p| *p > 0) {
                entry.placed += 1;
                entry.place_sum += place;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        bg_offer_personal_stats, bg_offer_vm, classify_bg_offer, dark_gift_attached,
        dark_gift_stat_id, is_dark_gift_button, pick_dark_gift, pick_trinket, BgPendingOffer,
    };
    use crate::events::DiscoverChoice;
    use hm_contract::bg::{BgOfferKind, MatchBgOfferPick};
    use hm_contract::types::MatchRecord;
    use indexmap::IndexMap;

    fn choice(entity_id: i64, card_id: &str) -> DiscoverChoice {
        DiscoverChoice {
            entity_id,
            card_id: card_id.to_string(),
            ..Default::default()
        }
    }

    fn trinket_type(id: &str) -> Option<String> {
        id.contains("MagicItem")
            .then(|| "BATTLEGROUND_TRINKET".to_string())
    }

    fn no_gift(_: i64) -> Option<String> {
        None
    }

    /// 真实形态（real-bg-duo-206605 第 24391–24396 行）：Source 是小型饰品槽位，四件候选。
    #[test]
    fn trinket_offer_from_slot_source() {
        let cards = [
            choice(4297, "BG30_MagicItem_803"),
            choice(4300, "BG30_MagicItem_416"),
            choice(4299, "BG30_MagicItem_426"),
            choice(4298, "BG30_MagicItem_998"),
        ];
        let offer = classify_bg_offer(2, Some("BG30_Trinket_1st"), &cards, trinket_type, no_gift)
            .expect("饰品选择");
        assert_eq!(offer.kind, BgOfferKind::Trinket);
        assert!(offer.open);
        assert_eq!(offer.choice_id, 2);
        assert_eq!(offer.candidates.len(), 4);
        assert_eq!(offer.candidates[2].card_id, "BG30_MagicItem_426");
    }

    /// 来源缺失（Source 行没解析到）时，候选全是饰品也认。
    #[test]
    fn trinket_offer_without_source_needs_all_trinkets() {
        let all = [choice(1, "BG30_MagicItem_1"), choice(2, "BG32_MagicItem_2")];
        assert!(classify_bg_offer(5, None, &all, trinket_type, no_gift).is_some());
        let mixed = [choice(1, "BG30_MagicItem_1"), choice(2, "BG25_040")];
        assert!(
            classify_bg_offer(5, None, &mixed, trinket_type, no_gift).is_none(),
            "混着随从的发现不是饰品选择"
        );
    }

    /// 普通发现（随从三选一）不是选择统计的对象。
    #[test]
    fn plain_minion_discover_is_not_an_offer() {
        let cards = [choice(8883, "BG28_550"), choice(8885, "BG27_024")];
        assert!(classify_bg_offer(3, Some("BG24_715"), &cards, |_| None, no_gift).is_none());
        assert!(classify_bg_offer(3, None, &[], trinket_type, no_gift).is_none());
    }

    #[test]
    fn dark_gift_ids_normalize_to_the_gift_spell() {
        assert_eq!(
            dark_gift_stat_id("BG36_MidGameEffect_000t13e").as_deref(),
            Some("BG36_MidGameEffect_000t13")
        );
        assert_eq!(
            dark_gift_stat_id("BG36_MidGameEffect_000t2e2").as_deref(),
            Some("BG36_MidGameEffect_000t2")
        );
        assert_eq!(
            dark_gift_stat_id("BG36_MidGameEffect_000t28te").as_deref(),
            Some("BG36_MidGameEffect_000t28t")
        );
        assert_eq!(
            dark_gift_stat_id("BG36_MidGameEffect_000t13").as_deref(),
            Some("BG36_MidGameEffect_000t13"),
            "礼品法术本身原样"
        );
        assert_eq!(dark_gift_stat_id("BG25_040"), None);
        assert_eq!(dark_gift_stat_id("BG30_MagicItem_422e2"), None);
        assert!(is_dark_gift_button("BG36_Button_DarkGift"));
        assert!(!is_dark_gift_button("BG30_Trinket_1st"));
    }

    #[test]
    fn attached_gift_is_found_through_the_enchant_maps() {
        let mut parent = IndexMap::new();
        let mut cards = IndexMap::new();
        parent.insert(900, 50);
        cards.insert(900, "BG25_040e".to_string());
        parent.insert(901, 50);
        cards.insert(901, "BG36_MidGameEffect_000t16e".to_string());
        assert_eq!(
            dark_gift_attached(50, &parent, &cards).as_deref(),
            Some("BG36_MidGameEffect_000t16")
        );
        assert_eq!(dark_gift_attached(51, &parent, &cards), None);
        assert_eq!(dark_gift_attached(0, &parent, &cards), None);
    }

    /// 黑暗赠礼：钮作来源，或候选身上挂着礼品附魔。
    #[test]
    fn dark_gift_offer_from_button_or_attached_gifts() {
        let cards = [choice(10, "BG25_040"), choice(11, "BG27_024")];
        let gift_of = |eid: i64| match eid {
            10 => Some("BG36_MidGameEffect_000t13".to_string()),
            _ => None,
        };
        let offer = classify_bg_offer(7, Some("BG36_Button_DarkGift"), &cards, |_| None, gift_of)
            .expect("按钮来源");
        assert_eq!(offer.kind, BgOfferKind::DarkGift);
        assert_eq!(
            offer.candidates[0].gift_id.as_deref(),
            Some("BG36_MidGameEffect_000t13")
        );
        assert_eq!(offer.candidates[1].gift_id, None, "认不出的礼品留空，不猜");
        // 来源未知但挂着礼品同样认
        assert!(classify_bg_offer(7, None, &cards, |_| None, gift_of).is_some());
    }

    #[test]
    fn vm_only_while_the_window_is_open() {
        let offer = BgPendingOffer {
            kind: BgOfferKind::Trinket,
            choice_id: 1,
            open: true,
            candidates: vec![super::BgOfferCandidate {
                entity_id: 1,
                card_id: "BG30_MagicItem_426".into(),
                gift_id: None,
            }],
        };
        let vm = bg_offer_vm(Some(&offer), |id| format!("名-{id}"), no_gift).expect("打开");
        assert_eq!(vm.kind, BgOfferKind::Trinket);
        assert_eq!(vm.candidates[0].name, "名-BG30_MagicItem_426");
        assert_eq!(
            vm.candidates[0].stat_id.as_deref(),
            Some("BG30_MagicItem_426")
        );
        assert!(vm.candidates[0].gift_name.is_none());
        let closed = BgPendingOffer {
            open: false,
            ..offer
        };
        assert!(bg_offer_vm(Some(&closed), |id| id.to_string(), no_gift).is_none());
        assert!(bg_offer_vm(None, |id| id.to_string(), no_gift).is_none());
    }

    /// 黑暗赠礼的礼品晚于候选挂上：VM 现查，统计 id 与礼品名随之出现。
    #[test]
    fn dark_gift_vm_resolves_late_attached_gifts() {
        let offer = BgPendingOffer {
            kind: BgOfferKind::DarkGift,
            choice_id: 1,
            open: true,
            candidates: vec![super::BgOfferCandidate {
                entity_id: 42,
                card_id: "BG25_040".into(),
                gift_id: None,
            }],
        };
        let vm = bg_offer_vm(
            Some(&offer),
            |id| format!("名-{id}"),
            |eid| (eid == 42).then(|| "BG36_MidGameEffect_000t16".to_string()),
        )
        .expect("打开");
        assert_eq!(
            vm.candidates[0].stat_id.as_deref(),
            Some("BG36_MidGameEffect_000t16")
        );
        assert_eq!(
            vm.candidates[0].gift_name.as_deref(),
            Some("名-BG36_MidGameEffect_000t16")
        );
    }

    #[test]
    fn trinket_pick_needs_the_card_to_be_offered() {
        let offer = classify_bg_offer(
            2,
            Some("BG30_Trinket_1st"),
            &[
                choice(1, "BG30_MagicItem_803"),
                choice(2, "BG30_MagicItem_426"),
            ],
            trinket_type,
            no_gift,
        )
        .expect("饰品选择");
        let pick = pick_trinket(&offer, "BG30_MagicItem_426").expect("选中");
        assert_eq!(
            pick,
            MatchBgOfferPick {
                kind: BgOfferKind::Trinket,
                offered: vec!["BG30_MagicItem_803".into(), "BG30_MagicItem_426".into()],
                chosen: "BG30_MagicItem_426".into(),
            }
        );
        assert!(
            pick_trinket(&offer, "BG30_MagicItem_999").is_none(),
            "不在候选里不记"
        );
        assert!(
            pick_dark_gift(&offer, 2, no_gift).is_none(),
            "类型对不上不记"
        );
    }

    #[test]
    fn dark_gift_pick_by_entity_entering_hand() {
        let offer = BgPendingOffer {
            kind: BgOfferKind::DarkGift,
            choice_id: 1,
            open: false,
            candidates: vec![
                super::BgOfferCandidate {
                    entity_id: 10,
                    card_id: "BG25_040".into(),
                    gift_id: Some("BG36_MidGameEffect_000t13".into()),
                },
                super::BgOfferCandidate {
                    entity_id: 11,
                    card_id: "BG27_024".into(),
                    gift_id: None,
                },
            ],
        };
        let gift_of = |eid: i64| (eid == 11).then(|| "BG36_MidGameEffect_000t2".to_string());
        let pick = pick_dark_gift(&offer, 11, gift_of).expect("选中");
        assert_eq!(pick.chosen, "BG36_MidGameEffect_000t2");
        assert_eq!(
            pick.offered,
            vec![
                "BG36_MidGameEffect_000t13".to_string(),
                "BG36_MidGameEffect_000t2".to_string()
            ]
        );
        assert!(pick_dark_gift(&offer, 99, gift_of).is_none());
        assert!(
            pick_dark_gift(&offer, 11, no_gift).is_none(),
            "选中项的礼品认不出就不记"
        );
    }

    fn pick(offered: &[&str], chosen: &str) -> MatchBgOfferPick {
        MatchBgOfferPick {
            kind: BgOfferKind::Trinket,
            offered: offered.iter().map(|s| (*s).to_string()).collect(),
            chosen: chosen.to_string(),
        }
    }

    fn rec(game_type: &str, place: Option<i64>, picks: Vec<MatchBgOfferPick>) -> MatchRecord {
        MatchRecord {
            game_type: Some(game_type.to_string()),
            bg_place: place,
            bg_offer_picks: Some(picks),
            ..MatchRecord::default()
        }
    }

    #[test]
    fn personal_stats_split_solo_and_duo() {
        let records = vec![
            rec(
                "GT_BATTLEGROUNDS",
                Some(2),
                vec![pick(&["A", "B", "C"], "A")],
            ),
            rec("GT_BATTLEGROUNDS", Some(6), vec![pick(&["A", "D"], "D")]),
            rec("GT_BATTLEGROUNDS", None, vec![pick(&["A"], "A")]),
            rec(
                "GT_BATTLEGROUNDS_DUO",
                Some(1),
                vec![pick(&["A", "B"], "A")],
            ),
            // 旧记录：没有 bgOfferPicks
            MatchRecord {
                game_type: Some("GT_BATTLEGROUNDS".into()),
                bg_place: Some(1),
                ..MatchRecord::default()
            },
        ];
        let stats = bg_offer_personal_stats(&records);
        let a = stats.solo["A"];
        assert_eq!((a.offered, a.picked), (3, 2));
        assert_eq!(a.avg_place(), Some(2.0), "没名次的那局不进平均");
        assert_eq!(stats.solo["B"].picked, 0);
        assert_eq!(stats.solo["B"].avg_place(), None);
        assert_eq!(stats.solo["D"].avg_place(), Some(6.0));
        let duo_a = stats.duo["A"];
        assert_eq!((duo_a.offered, duo_a.picked), (1, 1));
        assert_eq!(duo_a.avg_place(), Some(1.0));
        assert_eq!(stats.bucket(Some("GT_BATTLEGROUNDS_DUO"))["A"].offered, 1);
        assert_eq!(stats.bucket(Some("GT_BATTLEGROUNDS"))["A"].offered, 3);
    }

    #[test]
    fn chosen_outside_offered_still_counts_once_as_offered() {
        let records = vec![rec("GT_BATTLEGROUNDS", Some(3), vec![pick(&["A"], "Z")])];
        let z = bg_offer_personal_stats(&records).solo["Z"];
        assert_eq!((z.offered, z.picked), (1, 1), "选取率不超过 100%");
    }
}
