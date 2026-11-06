//! `Meta=DAMAGE` 的伤害量含护甲吸收的部分；`armor_absorbed` 给出其中被护甲吃掉的量（LOG-11）。
//!
//! 夹具是本机真实 Power.log 的片段，取材与脱敏见 `fixtures/README.md`：
//! - `armor-absorb-2026-11-01.log`：`Hearthstone_2026_11_01_11_38_16` 第 264803–265403 行（开局），
//!   加上第 270051、271460、273240、273410、273861、275891、276855、279803、280174 行起的顶层块。
//!   对手英雄（实体 93）先得 1 点护甲，随后受 1 点伤害只掉护甲（全吸收，第 273433 行）；
//!   对手换成古夫（实体 77，护甲 5）后受 8 点伤害，护甲 5→0、生命掉 3（部分吸收，第 275914 行）；
//!   对手随从攻击本方随从（实体 234，第 280174 行起）。第 271460 行起的块定义了本方随从（实体 137），
//!   第 276855 行起致聋术指向它（`log::power` 的打出目标用例也读这份）。
//! - `armor-reconnect-2026-11-01.log`：`Hearthstone_2026_11_01_15_36_15` 第 697658–701320 行的客户端内
//!   重连快照（只留 GameEntity、两名玩家、双方英雄与英雄技能的定义，其余实体定义删去），
//!   加上第 714540 行起的顶层块：本地玩家的闪电箭（实体 375）指向对手英雄（实体 76），造成 3 点伤害。
//!   快照不打印值为 0 的护甲，这时对手英雄的护甲未知。

use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;

const ABSORB: &str = include_str!("fixtures/power-log/armor-absorb-2026-11-01.log");
const RECONNECT: &str = include_str!("fixtures/power-log/armor-reconnect-2026-11-01.log");

fn parse(text: &str, chunk: usize) -> Vec<PowerEvent> {
    let lines: Vec<&str> = text.lines().collect();
    let mut p = PowerLogParser::new();
    let mut events = Vec::new();
    for batch in lines.chunks(chunk) {
        for line in batch {
            p.handle_line_into(line, &mut events);
        }
        p.end_batch_into(&mut events);
    }
    events
}

/// `(受击实体, 伤害量, 护甲吸收)`，按发出顺序。
fn damages(events: &[PowerEvent]) -> Vec<(i64, i64, Option<i64>)> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Damage {
                entity_id,
                amount,
                armor_absorbed,
                ..
            } => Some((*entity_id, *amount, *armor_absorbed)),
            _ => None,
        })
        .collect()
}

#[test]
fn live_damage_reports_the_armor_it_ate() {
    for chunk in [1, usize::MAX] {
        assert_eq!(
            damages(&parse(ABSORB, chunk)),
            vec![(93, 1, Some(1)), (77, 8, Some(5)), (234, 1, Some(0))],
            "chunk {chunk}"
        );
    }
}

#[test]
fn reconnect_hero_with_unknown_armor_stays_unknown() {
    for chunk in [1, usize::MAX] {
        assert_eq!(
            damages(&parse(RECONNECT, chunk)),
            vec![(76, 3, None)],
            "chunk {chunk}"
        );
    }
}

/// 事件顺序不因等护甲新值而变：伤害仍紧挨在该英雄的 ARMOR 标签之前。
#[test]
fn held_damage_keeps_its_place_in_the_stream() {
    let events = parse(ABSORB, usize::MAX);
    for (hero, armor) in [(93, 0), (77, 0)] {
        let at = events
            .iter()
            .position(|e| {
                matches!(e, PowerEvent::Damage { entity_id, armor_absorbed: Some(n), .. }
                    if *entity_id == hero && *n > 0)
            })
            .expect("护甲吸收的伤害");
        assert!(
            matches!(&events[at + 1], PowerEvent::EntityTag { entity_id, tag, value, .. }
                if *entity_id == hero && tag == "ARMOR" && *value == armor),
            "{:?}",
            events[at + 1]
        );
    }
}
