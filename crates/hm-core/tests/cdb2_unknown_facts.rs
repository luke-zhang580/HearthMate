//! CDB-2：补充事实未知的牌进奥秘区时分不清是不是持续法术（OBJECTIVE 是补充标签），按 U-7 不显示；
//! 已审阅的照常显示为持续法术。

use hm_core::cards_db::CardData;
use hm_core::test_support::scenario::{ready, zone};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::EffectKind;

fn tracker(unknown: &[&str]) -> Tracker {
    let mut db = MapCardsDb::from_cards([CardData {
        id: "OBJ_A".into(),
        name: "OBJ_A".into(),
        dbf_id: 1,
        cost: 1,
        card_type: Some("SPELL".into()),
        card_class: Some("PALADIN".into()),
        collectible: true,
        mechanics: Some(vec!["OBJECTIVE".into()]),
        ..CardData::default()
    }]);
    db.unknown_facts = unknown.iter().map(|id| (*id).to_owned()).collect();
    ready(Tracker::new(Box::new(db)))
}

#[test]
fn objectives_with_unknown_facts_are_not_shown_as_ongoing_spells() {
    for owner in [1, 2] {
        let mut t = tracker(&[]);
        t.feed_power_events(&[zone(100, "OBJ_A", owner, "HAND", "SECRET")], false, true);
        let vm = t.effects_vm().expect("已审阅的持续法术照常显示");
        let list = if owner == 1 { vm.mine } else { vm.opp };
        assert_eq!(
            list.iter().map(|e| e.kind).collect::<Vec<_>>(),
            [EffectKind::Objective],
            "owner={owner}"
        );
        let mut t = tracker(&["OBJ_A"]);
        t.feed_power_events(&[zone(100, "OBJ_A", owner, "HAND", "SECRET")], false, true);
        assert!(t.effects_vm().is_none(), "补充事实未知：owner={owner}");
    }
}
