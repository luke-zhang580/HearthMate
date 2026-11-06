//! 「受到伤害」只认 `META_DATA - Meta=DAMAGE`（LOG-10）：生命 `DAMAGE` 标签的增量不再补算。
//!
//! 夹具是本机真实 Power.log 的片段，裁法同 `spell_power_base.rs`：
//! - `damage-gauntlet-2026-11-05.log`：`Hearthstone_2026_11_05_21_43_50` 第 33085–33652 行与
//!   36612–36679、40784–40853 行。对手英雄（实体 66）攻击后有 `Meta=DAMAGE` 1 / 3，
//!   随后石头护手的触发把 `DAMAGE` 推高 5 而没有元数据（第 36677、40851 行）。
//! - `damage-alexstrasza-2026-11-01.log`：`Hearthstone_2026_11_01_11_38_16` 第 264803–265403 行与
//!   278737–278854 行。阿莱克丝塔萨把本地英雄（实体 91）的生命设为 15，`DAMAGE` 0→15（第 278830 行），
//!   没有元数据。

use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;

const GAUNTLET: &str = include_str!("fixtures/power-log/damage-gauntlet-2026-11-05.log");
const ALEXSTRASZA: &str = include_str!("fixtures/power-log/damage-alexstrasza-2026-11-01.log");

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

fn damage_to(events: &[PowerEvent], id: i64) -> Vec<i64> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Damage {
                entity_id, amount, ..
            } if *entity_id == id => Some(*amount),
            _ => None,
        })
        .collect()
}

fn damage_tags(events: &[PowerEvent], id: i64) -> Vec<i64> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::EntityTag {
                entity_id,
                tag,
                value,
                ..
            } if *entity_id == id && tag == "DAMAGE" => Some(*value),
            _ => None,
        })
        .collect()
}

#[test]
fn metadata_damage_counts_and_armor_trigger_does_not() {
    for chunk in [1, usize::MAX] {
        let events = parse(GAUNTLET, chunk);
        assert_eq!(damage_to(&events, 66), vec![1, 3], "chunk {chunk}");
        let tags = damage_tags(&events, 66);
        assert!(
            tags.ends_with(&[8, 13]) && tags.contains(&6),
            "生命标签照常转发：{tags:?}"
        );
    }
}

#[test]
fn set_health_without_metadata_is_not_damage() {
    for chunk in [1, usize::MAX] {
        let events = parse(ALEXSTRASZA, chunk);
        assert!(damage_to(&events, 91).is_empty(), "chunk {chunk}");
        assert_eq!(damage_tags(&events, 91).last(), Some(&15), "chunk {chunk}");
    }
}
