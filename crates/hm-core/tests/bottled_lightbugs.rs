use hm_contract::types::{CardQueryContext, MatchSide};
use hm_core::{
    log::power::PowerLogParser,
    test_support::scenario::{self, named_card},
    tracker::Tracker,
};

const SWARM: &str = "WW_052";
const LIGHTBUG: &str = "WW_052t";
const BOTTLE: &str = "WW_052t2";
const BOTTLE_ENTITY: i64 = 80;

fn tracker() -> Tracker {
    scenario::empty(vec![
        named_card(5, SWARM, 101_110, "SPELL"),
        named_card(1, LIGHTBUG, 102_058, "MINION"),
        named_card(1, BOTTLE, 102_057, "SPELL"),
        named_card(2, "A", 20, "SPELL"),
    ])
}

fn note(t: &Tracker, entity: i64, side: MatchSide) -> Option<String> {
    t.card_related_context(
        BOTTLE,
        Some(&CardQueryContext {
            side,
            entity_id: Some(entity),
            match_started_at: t.match_started_at().expect("the scenario started a match"),
        }),
    )
    .condition_note?
    .raw
}

struct Cast<'a> {
    amount_tag: &'a str,
    close_spawn: bool,
    first_creator: i64,
    bottle_creator: i64,
    hidden: bool,
}

fn swarm(t: &mut Tracker, p: &mut PowerLogParser, owner: i64, case: Cast<'_>) {
    let face = if case.hidden { "" } else { BOTTLE };
    let close = if case.close_spawn {
        "SUB_SPELL_END\n"
    } else {
        ""
    };
    let body = format!(
        ">PLAY 35 0\n@35 z=PLAY\n>POWER 35 0\n\
         SUB_SPELL_START - SpellPrefabGUID=ReuseFX_Generic_OverrideSpawn_FlyIn_Super_Random_Quick:abcd Source=35 TargetCount=0\n\
         +70 {LIGHTBUG}\n:p={owner}\n:t=M\n:z=PLAY\n:CREATOR={}\n\
         +71 {LIGHTBUG}\n:p={owner}\n:t=M\n:z=PLAY\n:CREATOR=35\n\
         {close}+{BOTTLE_ENTITY} {face}\n:p={owner}\n:t=S\n:z=SETASIDE\n:CREATOR={}\n{}\n\
         SUB_SPELL_START - SpellPrefabGUID=ReuseFX_Holy_SpawnToHand_Hero_Super:abcd Source=0 TargetCount=1\n\
         Targets[0] = {BOTTLE_ENTITY}\n@{BOTTLE_ENTITY} z=HAND\nSUB_SPELL_END\n.\n.",
        case.first_creator, case.bottle_creator, case.amount_tag
    );
    scenario::power(p, t, &body, 1);
}

#[test]
fn bottled_lightbugs_require_native_amount_or_the_same_completed_summon_batch() {
    for (name, amount, closed, bug_creator, bottle_creator, expected) in [
        (
            "native count",
            ":TAG_SCRIPT_DATA_NUM_1=5",
            true,
            35,
            35,
            Some("卡WW_052t × 5"),
        ),
        ("numeric zero", ":2=0", true, 35, 35, Some("卡WW_052t × 0")),
        ("completed summons", "", true, 35, 35, Some("卡WW_052t × 8")),
        ("other creator", "", true, 34, 35, None),
        ("unclosed summon effect", "", false, 35, 35, None),
        ("other bottle creator", "", true, 35, 36, None),
        (
            "malformed native count",
            ":TAG_SCRIPT_DATA_NUM_1=oops",
            true,
            35,
            35,
            None,
        ),
    ] {
        for (owner, side) in [(1, MatchSide::Me), (2, MatchSide::Opp)] {
            let mut t = tracker();
            let mut p = scenario::game(&mut t, &format!("35:{SWARM}:{owner}:HAND"));
            swarm(
                &mut t,
                &mut p,
                owner,
                Cast {
                    amount_tag: amount,
                    close_spawn: closed,
                    first_creator: bug_creator,
                    bottle_creator,
                    hidden: owner == 2,
                },
            );
            assert_eq!(
                note(&t, BOTTLE_ENTITY, side).as_deref(),
                expected,
                "{name} {side:?}"
            );
            if owner == 2 {
                let hand = t.opp_vm().hand;
                let projected = hand
                    .iter()
                    .find(|card| card.entity_id == BOTTLE_ENTITY)
                    .expect("the generated bottle entered the opponent's hand");
                assert_eq!(
                    projected.card_id.as_deref(),
                    (bottle_creator == 35).then_some(BOTTLE),
                    "{name}"
                );
                if name == "completed summons" {
                    scenario::power(&mut p, &mut t, "@80 TAG_SCRIPT_DATA_NUM_1=6", 1);
                    assert_eq!(
                        note(&t, BOTTLE_ENTITY, side).as_deref(),
                        Some("卡WW_052t × 6")
                    );
                }
            }
        }
    }
}

#[test]
fn changing_identity_clears_the_previous_bottle_count() {
    let mut t = tracker();
    let mut p = scenario::game(&mut t, "80:WW_052t2:1:HAND 81:WW_052t2:1:HAND");
    let detail = |t: &Tracker, entity| note(t, entity, MatchSide::Me);
    scenario::power(&mut p, &mut t, "@80 TAG_SCRIPT_DATA_NUM_1=4\n@81 2=6", 1);
    assert_eq!(detail(&t, 80).as_deref(), Some("卡WW_052t × 4"));
    assert_eq!(detail(&t, 81).as_deref(), Some("卡WW_052t × 6"));
    scenario::power(&mut p, &mut t, "!80 A\n:p=1\n:t=S\n:z=HAND\n@1 TURN=4", 1);
    scenario::power(
        &mut p,
        &mut t,
        "!80 WW_052t2\n:p=1\n:t=S\n:z=HAND\n@1 TURN=5",
        1,
    );
    assert_eq!(detail(&t, 80), None);
    assert_eq!(detail(&t, 81).as_deref(), Some("卡WW_052t × 6"));
    scenario::power(&mut p, &mut t, "@80 TAG_SCRIPT_DATA_NUM_1=9", 1);
    assert_eq!(detail(&t, 80).as_deref(), Some("卡WW_052t × 9"));
    scenario::power(&mut p, &mut t, "!81 A\n:p=1\n:t=S\n:z=HAND\n@1 TURN=6", 1);
    scenario::power(
        &mut p,
        &mut t,
        "!81 WW_052t2\n:p=1\n:t=S\n:z=HAND\n:2=7\n@1 TURN=7",
        1,
    );
    assert_eq!(detail(&t, 81).as_deref(), Some("卡WW_052t × 7"));
}

#[test]
fn reconnect_requires_the_bottles_contents_to_be_observed_again() {
    use hm_core::events::PowerEvent;

    let mut t = tracker();
    let mut p = scenario::game(&mut t, "80:WW_052t2:1:HAND 81:WW_052t2:1:HAND");
    scenario::power(&mut p, &mut t, "@80 TAG_SCRIPT_DATA_NUM_1=5\n@81 2=6", 1);
    assert_eq!(
        note(&t, 80, MatchSide::Me).as_deref(),
        Some("卡WW_052t × 5")
    );
    let mut snapshot = PowerLogParser::new();
    let observed = scenario::power(
        &mut snapshot,
        &mut t,
        "CREATE_GAME\nGameEntity EntityID=1\n:TURN=3\n:STEP=MAIN_ACTION\n\
         Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=1]\n:p=1\n:CURRENT_PLAYER=1\n\
         Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=2]\n:p=2\n:CURRENT_PLAYER=0\n\
         +80 WW_052t2\n:p=1\n:t=S\n:z=HAND\n\
         +81 WW_052t2\n:p=1\n:t=S\n:z=HAND\n:TAG_SCRIPT_DATA_NUM_1=4\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(observed.iter().any(|event| matches!(
        event,
        PowerEvent::GameStart {
            reconnect: Some(true),
            ..
        }
    )));
    assert_eq!(note(&t, 80, MatchSide::Me), None);
    assert_eq!(
        note(&t, 81, MatchSide::Me).as_deref(),
        Some("卡WW_052t × 4")
    );
}
