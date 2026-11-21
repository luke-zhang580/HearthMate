//! Tavern suggestions derived from the currently observed friendly sources.

use hm_contract::bg::{BgCardRefVM, BgShopSlotVM};

use super::{pool::bg_pool_base_id, session::BgSession};
use crate::cards_db::CardsDb;

const GAMBLER: &str = "BGS_049";
const DRAKKARI: &str = "BG26_ICC_901";
const FUNGALMANCER: &str = "BG30_MagicItem_710";

/// Firestone 19.3.2 BgsBoardHighlighterService, with current card effects.
pub(crate) struct ShopAdvice<'a> {
    hero_power: Option<&'a str>,
    tier: Option<i64>,
    fungalmancer: bool,
    captain: Option<&'a str>,
    hogrider: Option<&'a str>,
}

impl<'a> ShopAdvice<'a> {
    pub(crate) fn new(session: &'a BgSession, player: i64, tier: Option<i64>) -> Self {
        let board = |base| {
            session.bg_my_play_minions.values().find_map(|minion| {
                (bg_pool_base_id(&minion.card_id) == base).then_some(minion.card_id.as_str())
            })
        };
        Self {
            hero_power: session
                .bg_hero_power_by_pid
                .get(&player)
                .map(|hp| hp.card_id.as_str()),
            tier,
            fungalmancer: session
                .bg_my_trinkets
                .values()
                .any(|card| card == FUNGALMANCER),
            captain: board("BG33_826"),
            hogrider: board("BG31_323"),
        }
    }

    pub(crate) fn apply(&self, slot: &mut BgShopSlotVM, cards: &dyn CardsDb) {
        let base = slot
            .normal_card_id
            .as_deref()
            .or(slot.minion_card_id.as_deref())
            .map(bg_pool_base_id);
        let tribe = match self.hero_power {
            Some("TB_BaconShop_HP_072") => Some("PIRATE"),
            Some("TB_BaconShop_HP_088") if self.tier.is_some_and(|tier| (1..6).contains(&tier)) => {
                Some("ELEMENTAL")
            }
            _ => None,
        };
        let chosen = if tribe.is_some() || self.hogrider.is_some() {
            base.or_else(|| slot.spell.as_ref().map(|spell| spell.card_id.as_str()))
                .and_then(|id| cards.get_by_alias(id))
        } else {
            None
        };

        let mut source = self
            .hero_power
            .filter(|power| base.is_some_and(|id| power_supports(power, id)));
        if source.is_none() && self.fungalmancer && base == Some(GAMBLER) {
            source = Some(FUNGALMANCER);
        }
        if source.is_none() && slot.spell.is_some() {
            source = self.captain;
        }
        if source.is_none() && chosen.is_some_and(|card| card.has_mechanic("CHOOSE_ONE")) {
            source = self.hogrider;
        }
        slot.card_advice = source.map(|source| card_ref(source, cards));

        slot.tribe_advice = self
            .hero_power
            .zip(tribe)
            .filter(|(_, tribe)| {
                base.is_some()
                    && (chosen.is_some_and(|card| card.has_race(tribe))
                        || slot.races.iter().any(|race| race == tribe || race == "ALL"))
            })
            .map(|(power, _)| card_ref(power, cards));
    }
}

fn power_supports(power: &str, card: &str) -> bool {
    match power {
        "BG26_HERO_101p"
        | "TB_BaconShop_HP_001"
        | "TB_BaconShop_HP_008"
        | "TB_BaconShop_HP_042"
        | "TB_BaconShop_HP_056"
        | "TB_BaconShop_HP_072"
        | "BG27_HERO_801p2" => card == GAMBLER,
        "TB_BaconShop_HP_104" | "TB_BaconShop_HP_087t" | "BG26_HERO_104p" => card == DRAKKARI,
        "TB_BaconShop_HP_054" => matches!(card, GAMBLER | "BG24_715" | "BGS_115" | "BG21_040"),
        _ => false,
    }
}

fn card_ref(id: &str, cards: &dyn CardsDb) -> BgCardRefVM {
    let name = cards
        .get_by_alias(id)
        .map(|card| card.name.as_str())
        .filter(|name| !name.is_empty());
    BgCardRefVM {
        card_id: id.to_owned(),
        name: name.unwrap_or(id).to_owned(),
    }
}
