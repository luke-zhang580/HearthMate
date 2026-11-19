use super::{MAIN_PROJECTION_KEYS, STATE_STREAM_AUDIENCE_MAIN};
use crate::types::{AppState, StatusVM, STATE_SHARD_KEYS};

/// 主窗投影的键都是 `AppState` 的顶层线上名、不重复、按 `AppState` 字段序；含 `seq`，不含字典；分片键只有
/// `settings` / `cloud` / `skin`（metaStats 三片与 bgPool 主窗不读）。
#[test]
fn main_projection_keys_are_app_state_wire_keys_in_field_order() {
    // `status` / `skin` 缺省不写出：给上值，序列化才列得全
    let full = serde_json::to_value(AppState {
        deck_lib_revision: Some(1),
        status: Some(StatusVM::default()),
        skin: Some(crate::skin::SkinFrameVM::default()),
        ..AppState::default()
    })
    .expect("序列化");
    let wire: Vec<&str> = full
        .as_object()
        .expect("对象")
        .keys()
        .map(String::as_str)
        .collect();
    let at: Vec<usize> = MAIN_PROJECTION_KEYS
        .iter()
        .map(|k| {
            wire.iter()
                .position(|w| w == k)
                .unwrap_or_else(|| panic!("{k} 不是 AppState 的顶层键"))
        })
        .collect();
    assert!(
        at.windows(2).all(|w| w[0] < w[1]),
        "按 AppState 字段序、不重复"
    );
    assert_eq!(MAIN_PROJECTION_KEYS[0], "seq");
    assert!(!MAIN_PROJECTION_KEYS.contains(&"i18n"), "字典另走 i18n 流");
    let shards: Vec<&str> = MAIN_PROJECTION_KEYS
        .iter()
        .copied()
        .filter(|k| STATE_SHARD_KEYS.contains(k))
        .collect();
    assert_eq!(shards, ["settings", "cloud", "skin"]);
    assert_eq!(STATE_STREAM_AUDIENCE_MAIN, "mainProjection");
}
