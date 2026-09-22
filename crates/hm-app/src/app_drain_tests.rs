//! [`super::deliver_drain`] 的接线测试（CR-21 起）。
//!
//! 全部走真 `Stores`（临时 userData），不起 Tauri：`deliver_drain` 本来就是
//! 「无 `Ctx`、无 `AppHandle`」的那一半。

use super::deliver_drain;
use crate::engine::EngineDrain;
use crate::stores::test_stores;
use hm_core::types::MatchRecord;

fn now_ms() -> i64 {
    hm_data::clock::system_now_ms()
}

fn record(ts: i64, game_type: &str) -> MatchRecord {
    MatchRecord {
        ts,
        source_key: Some(format!("test:{game_type}:{ts}")),
        game_type: Some(game_type.to_string()),
        format_type: Some("FT_STANDARD".to_string()),
        my_class: Some("MAGE".to_string()),
        opp_class: Some("DRUID".to_string()),
        result: "WON".to_string(),
        turns: 8,
        duration_sec: 300,
        ..MatchRecord::default()
    }
}

/// CR-21：「记录好友对战」关掉时好友局不落库、不进重试队列，但仍要广播（对局内结果展示照常）。
#[test]
fn friendly_match_is_skipped_but_still_broadcasts_when_setting_off() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let now = now_ms();
    let drain = EngineDrain {
        matches: vec![(record(now, "GT_VS_FRIEND"), false)],
        skip_friendly_matches: true,
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &drain), "被过滤的好友局仍要广播");
    assert_eq!(stores.with_matches(|m| m.len()), 0, "好友局不得落库");
    assert!(
        stores.pending_match_writes_vm().is_none(),
        "被过滤的不是失败，不进重试队列"
    );
    assert_eq!(stores.matches_revision(), 0, "战绩版本号不动");

    // 同一批里的天梯局照常落库
    let drain = EngineDrain {
        matches: vec![
            (record(now + 1, "GT_VS_FRIEND"), false),
            (record(now + 2, "GT_RANKED"), false),
        ],
        skip_friendly_matches: true,
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &drain));
    let rows = stores.with_matches(|m| m.list());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].game_type.as_deref(), Some("GT_RANKED"));
}

/// CR-21：开关打开（缺省）时好友局照常落库。
#[test]
fn friendly_match_lands_when_setting_on() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let drain = EngineDrain {
        matches: vec![(record(now_ms(), "GT_VS_FRIEND"), false)],
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &drain));
    assert_eq!(stores.with_matches(|m| m.len()), 1);
}
