//! 合计法伤读玩家实体的 `CURRENT_SPELLPOWER_BASE`（LOG-09）。
//!
//! 夹具是本机真实 Power.log 的片段：只留 GameState 的 Power / Game 行，开局（`CREATE_GAME` 到
//! `PlayerName`）加上整块的窗口，战网名与账号换成 `PlayerOne#1001` / `PlayerTwo#1002`。
//! - `spellpower-minion-2026-11-01.log`：`Hearthstone_2026_11_01_11_38_16` 第 35534–36213 行、
//!   64241–64618 行与 64800–65275 行。对手的法伤随从入场（12:02:29，`CURRENT_SPELLPOWER_BASE` 1），
//!   随后离场（12:02:37，回到 0）。
//! - `spellpower-double-2026-11-05.log`：`Hearthstone_2026_11_05_21_43_50` 第 181988–182620 行、
//!   209464–209492 行与 209987–210100 行。本地玩家打出埃提耶什，`SPELLPOWER_DOUBLE` 1（23:25:28），
//!   之后回到 0。

use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario;
use hm_core::tracker::Tracker;

const MINION: &str = include_str!("fixtures/power-log/spellpower-minion-2026-11-01.log");
const DOUBLE: &str = include_str!("fixtures/power-log/spellpower-double-2026-11-05.log");

fn index_of(lines: &[&str], needle: &str) -> usize {
    lines
        .iter()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("夹具里没有 {needle}"))
}

fn parse(p: &mut PowerLogParser, lines: &[&str]) -> Vec<PowerEvent> {
    let mut events = Vec::new();
    for line in lines {
        p.handle_line_into(line, &mut events);
    }
    p.end_batch_into(&mut events);
    events
}

fn spell_power(events: &[PowerEvent], pid: i64) -> Vec<i64> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::PlayerTag {
                player_id,
                tag,
                value,
            } if *player_id == pid && tag == "CURRENT_SPELLPOWER" => Some(*value),
            _ => None,
        })
        .collect()
}

/// 一侧的法伤显示：（合计，翻倍倍数）。
type Shown = (Option<i64>, Option<i64>);

/// 依次喂到每个断点（含该行），`chunk` 行一批；返回每个断点处的（我方，对手）法伤显示。
fn shown_at(lines: &[&str], stops: &[usize], chunk: usize) -> Vec<(Shown, Shown)> {
    shown_with(lines, stops, chunk, |_| {})
}

/// 同 [`shown_at`]，每个断点喂完先对 tracker 做 `extra`（模拟重连等）再读显示。
fn shown_with(
    lines: &[&str],
    stops: &[usize],
    chunk: usize,
    extra: impl Fn(&mut Tracker),
) -> Vec<(Shown, Shown)> {
    let mut t = scenario::empty(Vec::new());
    t.now = Box::new(|| 36_000_000);
    let mut p = PowerLogParser::new();
    let mut from = 0;
    let mut shown = Vec::new();
    for &stop in stops {
        for batch in lines[from..=stop].chunks(chunk) {
            t.feed_power_events(&parse(&mut p, batch), false, true);
        }
        from = stop + 1;
        extra(&mut t);
        shown.push(game_spell_power(&t));
    }
    shown
}

fn game_spell_power(t: &Tracker) -> (Shown, Shown) {
    let vm = t.game_vm();
    (
        (vm.my_spell_power, vm.my_spell_power_double),
        (vm.opp_spell_power, vm.opp_spell_power_double),
    )
}

const NONE: Shown = (None, None);

#[test]
fn player_spell_power_follows_the_minion_on_and_off_the_board() {
    let lines: Vec<&str> = MINION.lines().collect();
    let events = parse(&mut PowerLogParser::new(), &lines);
    assert_eq!(spell_power(&events, 1), vec![0], "现场开局补 0");
    assert_eq!(spell_power(&events, 2), vec![0, 1, 0]);

    let on = index_of(&lines, "tag=CURRENT_SPELLPOWER_BASE value=1");
    let off = index_of(&lines, "tag=CURRENT_SPELLPOWER_BASE value=0");
    for chunk in [1, usize::MAX] {
        assert_eq!(
            shown_at(&lines, &[on - 1, on, off], chunk),
            vec![(NONE, NONE), (NONE, (Some(1), None)), (NONE, NONE)],
            "chunk {chunk}"
        );
    }
}

/// 复审 H-38：客户端内重连后快照不补 0，翻倍层数不知道，法伤整格不出（免得照不翻倍去算）。
#[test]
fn spell_power_hides_after_a_reconnect_until_the_doubling_is_known_again() {
    let lines: Vec<&str> = MINION.lines().collect();
    let on = index_of(&lines, "tag=CURRENT_SPELLPOWER_BASE value=1");
    let reconnect = |t: &mut Tracker| {
        t.feed_power_events(
            &[PowerEvent::GameStart {
                synthesized: None,
                reconnect: Some(true),
                log_time: None,
            }],
            false,
            true,
        );
    };
    assert_eq!(shown_with(&lines, &[on], 1, reconnect), vec![(NONE, NONE)]);
}

/// 复审 H-38：翻倍乘的是整次法术伤害，“+N”仍是合计，倍数 2^k 另给；合计为 0 时只有倍数。
#[test]
fn doubled_spell_power_shows_the_multiplier_next_to_the_total() {
    let lines: Vec<&str> = DOUBLE.lines().collect();
    let events = parse(&mut PowerLogParser::new(), &lines);
    assert_eq!(spell_power(&events, 1), vec![0]);
    assert_eq!(spell_power(&events, 2), vec![0], "翻倍不改合计");
    let on = index_of(&lines, "tag=SPELLPOWER_DOUBLE value=1");
    let off = index_of(&lines, "tag=SPELLPOWER_DOUBLE value=0");
    for chunk in [1, usize::MAX] {
        let shown = shown_at(&lines, &[on, off], chunk);
        let doubled = (None, Some(2));
        assert!(
            shown[0] == (doubled, NONE) || shown[0] == (NONE, doubled),
            "chunk {chunk}: 打出埃提耶什的一方只有倍数 {shown:?}"
        );
        assert_eq!(shown[1], (NONE, NONE), "chunk {chunk}: 回 0 后不显示");
    }

    // 翻倍时合计照旧：把真实的翻倍行接在对手法伤随从入场之后
    // （两份夹具里 PlayerTwo#1002 都是带法伤的一方）。
    let double_on = DOUBLE.lines().nth(on).expect("翻倍行");
    let minion: Vec<&str> = MINION.lines().collect();
    let base_on = index_of(&minion, "tag=CURRENT_SPELLPOWER_BASE value=1");
    let mut spliced = minion[..=base_on].to_vec();
    spliced.push(double_on);
    for chunk in [1, usize::MAX] {
        assert_eq!(
            shown_at(&spliced, &[spliced.len() - 1], chunk),
            vec![(NONE, (Some(1), Some(2)))],
            "chunk {chunk}"
        );
    }
}
