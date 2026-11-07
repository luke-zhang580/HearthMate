//! WP-4B（F1-02）：调度记录状态机在金标事件流上的取数结果。
//!
//! 输入是 [`hm_golden::case_events`] 现场重放 `fixtures/golden/power/<case>/input.log` 的事件流，
//! 按 tracker 的口径喂给 `MulliganCapture`：localPlayer 解析之前的事件 tracker 会先缓冲、
//! 解析后按原序重放，阶段标志都挂在事件上，所以这里直接取 localPlayer 的 id 从头喂等价。
//!
//! - `real-arena-underground-2026-09-10`：真实日志（开局发牌在 BEGIN_MULLIGAN 之前，调度期先换入
//!   后洗回）；真值对照 `input.log` 第 500–1250 行的 SHOW_ENTITY / ZONE 变化逐张核对；
//! - `mulligan-*`：初版 TS 导出的合成 case（起手在调度期发）。

use hm_core::events::PowerEvent;
use hm_core::tracker::mulligan::{MulliganCapture, MulliganHands};

fn case_dir(name: &str) -> std::path::PathBuf {
    hm_golden::require_golden().join("power").join(name)
}

/// 按 tracker 口径跑一遍状态机：取流里第一个 `LocalPlayer` 的 id，从头喂。
fn capture_of(name: &str) -> MulliganCapture {
    let events = hm_golden::case_events(&case_dir(name))
        .unwrap_or_else(|e| panic!("{name} 读事件失败：{e}"));
    let me = events
        .iter()
        .find_map(|ev| match ev {
            PowerEvent::LocalPlayer { player_id, .. } => Some(*player_id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{name} 没有 localPlayer 事件"));
    let mut cap = MulliganCapture::default();
    for ev in &events {
        cap.on_event(ev, me);
    }
    cap
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn real_underground_arena_log() {
    let cap = capture_of("real-arena-underground-2026-09-10");
    assert!(cap.is_frozen(), "第 2 回合抽牌后冻结");
    assert_eq!(
        cap.hands(),
        Some(MulliganHands {
            // 开局发牌（后手 4 张 + REV_COIN2）
            initial: ids(&["CAP_105", "TLC_606", "CAP_103", "TIME_715"]),
            // 调度换掉 2 张：TLC_606（id 34）、TIME_715（id 7）
            replaced: ids(&["TLC_606", "TIME_715"]),
            // 换入 CATA_111（id 10）、TLC_600（id 25）；第 2 回合抽到的 EDR_454 不算
            final_hand: ids(&["CAP_105", "CAP_103", "CATA_111", "TLC_600"]),
            coin: true,
        })
    );
}

#[test]
fn synthetic_mulligan_cases() {
    type Case<'a> = (&'a str, &'a [&'a str], &'a [&'a str], &'a [&'a str], bool);
    let cases: [Case<'_>; 6] = [
        // 我方调度：换 1 张
        (
            "mulligan-3ec2b7d3412e",
            &["A1", "B2", "C3"],
            &["A1"],
            &["B2", "C3", "D4"],
            false,
        ),
        // 我方调度：全换（合成夹具里 A1 又被抽回）
        (
            "mulligan-e8bd1ed4f00a",
            &["A1", "B2", "C3"],
            &["A1", "B2", "C3"],
            &["D4", "E5", "A1"],
            false,
        ),
        // 我方调度：0 换
        (
            "mulligan-d1d3e7526596",
            &["A1", "B2", "C3"],
            &[],
            &["A1", "B2", "C3"],
            false,
        ),
        // 先入手后揭示：cardId 后补
        (
            "mulligan-e74a100d165a",
            &["A1", "B2"],
            &[],
            &["A1", "B2"],
            false,
        ),
        // 起手 4 张 + 幸运币
        (
            "mulligan-317595e522fa",
            &["A1", "B2", "C3", "D4"],
            &[],
            &["A1", "B2", "C3", "D4"],
            true,
        ),
        // 先见到 3 张再出硬币：改判后手
        (
            "mulligan-58b28aec0e74",
            &["A1", "B2", "C3"],
            &[],
            &["A1", "B2", "C3"],
            true,
        ),
    ];
    for (name, initial, replaced, final_hand, coin) in cases {
        let hands = capture_of(name)
            .hands()
            .unwrap_or_else(|| panic!("{name} 该有起手"));
        assert_eq!(hands.initial, ids(initial), "{name} initial");
        assert_eq!(hands.replaced, ids(replaced), "{name} replaced");
        assert_eq!(hands.final_hand, ids(final_hand), "{name} final");
        assert_eq!(hands.coin, coin, "{name} coin");
    }
}

/// 只有对手调度的 case：对手的起手 / 换牌 / 幸运币一张都不能漏进我方记录。
#[test]
fn opponent_mulligan_does_not_leak() {
    for name in [
        "mulligan-0a6bb583a013",
        "mulligan-2c4a7e6efd8d",
        "mulligan-e4241294ed1c",
    ] {
        assert_eq!(capture_of(name).hands(), None, "{name}");
    }
}
