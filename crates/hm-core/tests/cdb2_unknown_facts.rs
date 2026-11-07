//! CDB-2：补充事实未知的牌进奥秘区时分不清是不是持续法术（OBJECTIVE 是补充标签），按 U-7 不显示；
//! 已审阅的照常显示为持续法术。
//!
//! 区移动经 [`PowerLogParser`] 产生后喂 [`Tracker`]。

use hm_core::cards_db::CardData;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{self, game};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::EffectKind;

fn spawn(unknown: &[&str]) -> (Tracker, PowerLogParser) {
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
    let mut t = Tracker::new(Box::new(db));
    let p = game(&mut t, "");
    (t, p)
}

#[test]
fn objectives_with_unknown_facts_are_not_shown_as_ongoing_spells() {
    for owner in [1, 2] {
        let (mut t, mut p) = spawn(&[]);
        scenario::power(
            &mut p,
            &mut t,
            &format!("+100 OBJ_A\n:p={owner}\n:t=S\n:z=SECRET\n@1 STEP=MAIN_ACTION"),
            usize::MAX,
        );
        let vm = t.effects_vm().expect("已审阅的持续法术照常显示");
        let list = if owner == 1 { vm.mine } else { vm.opp };
        assert_eq!(
            list.iter().map(|e| e.kind).collect::<Vec<_>>(),
            [EffectKind::Objective],
            "owner={owner}"
        );
        let (mut t, mut p) = spawn(&["OBJ_A"]);
        scenario::power(
            &mut p,
            &mut t,
            &format!("+100 OBJ_A\n:p={owner}\n:t=S\n:z=SECRET\n@1 STEP=MAIN_ACTION"),
            usize::MAX,
        );
        assert!(t.effects_vm().is_none(), "补充事实未知：owner={owner}");
    }
}
