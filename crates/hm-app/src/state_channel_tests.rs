use super::{Broadcaster, Emit, EmitTarget, FrameAudience, FrameChannels, StateFrame};
use crate::test_support::{
    capture_channel as capture, decode_frames as decoded, failing_channel as failing,
};
use hm_contract::ipc::StreamKind;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;

fn frame(seq: i64, turn: i64) -> StateFrame {
    let Value::Object(state) = json!({
        "seq": seq,
        "lang": "zh-CN",
        "game": { "turn": turn },
        "settings": { "a": 1 },
        "bgPool": null,
    }) else {
        unreachable!()
    };
    StateFrame::from_state_map(&state)
}

fn dict() -> Arc<str> {
    Arc::from(r#"{"k":"v"}"#)
}

/// 「窗口都还在」。
fn all_alive(_: &str) -> bool {
    true
}

/// 全局广播：每个订阅按「字典 → 分片 → 热帧」收到三条，载荷与事件路径逐字节相同；
/// 全局消息不算「已定向投出」（事件照发，给没订阅的窗口）。
#[test]
fn every_subscriber_gets_each_stream_in_order_with_event_identical_payloads() {
    let mut b = Broadcaster::new();
    let emits = b.flush(&frame(1, 3), &dict());
    let mut table = FrameChannels::default();
    let (overlay, got_overlay) = capture();
    let (panel, got_panel) = capture();
    assert!(table.subscribe("overlay", overlay).is_none());
    assert!(table.subscribe("panel-deck", panel).is_none());
    let out = table.deliver(&emits, &all_alive);
    assert_eq!(out.sent, 6, "两扇窗 × 三条");
    assert_eq!(out.routed, vec![false; 3]);
    assert!(out.dropped.is_empty());
    for got in [&got_overlay, &got_panel] {
        let msgs = decoded(got);
        let kinds: Vec<StreamKind> = msgs.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            kinds,
            vec![StreamKind::I18n, StreamKind::Shard, StreamKind::State]
        );
        for ((_, payload), e) in msgs.iter().zip(&emits) {
            assert_eq!(
                *payload,
                e.payload_value(),
                "{} 载荷与事件路径不同",
                e.channel
            );
        }
        // 原始字节 = 标签 + 事件载荷原样（不是再序列化一遍的等价 JSON）
        let raw = got.lock().expect("抓包");
        assert_eq!(&raw[2][1..], emits[2].payload.as_bytes());
    }
    assert_eq!(decoded(&got_overlay)[2].1["game"]["turn"], json!(3));
}

/// `renderer-ready` 的整份补发只写那扇窗的 Channel（并标为已定向投出）；没订阅的窗口不经 Channel。
#[test]
fn renderer_ready_replay_goes_only_to_that_windows_channel() {
    let mut b = Broadcaster::new();
    let mut table = FrameChannels::default();
    let (overlay, got_overlay) = capture();
    let (panel, got_panel) = capture();
    table.subscribe("overlay", overlay);
    table.subscribe("panel-deck", panel);
    let out = table.deliver(
        &b.on_renderer_ready("overlay", &frame(2, 1), &dict()),
        &all_alive,
    );
    assert_eq!(out.routed, vec![true; 3], "三条定向消息都经 Channel 投出");
    assert_eq!(out.sent, 3);
    assert_eq!(decoded(&got_overlay).len(), 3);
    assert!(
        got_panel.lock().expect("抓包").is_empty(),
        "别的窗口不收补发"
    );
    // 没订阅的窗口（回落到事件路径）：Channel 一条不写，由调用方 emit_str_to
    let out = table.deliver(
        &b.on_renderer_ready("main", &frame(3, 1), &dict()),
        &all_alive,
    );
    assert_eq!(out.routed, vec![false; 3]);
    assert_eq!(out.sent, 0);
}

/// 页面重载后重新订阅：同一扇窗的旧 Channel 被替换并交回，之后只写新的。
#[test]
fn resubscribe_replaces_and_hands_back_the_old_channel() {
    let mut table = FrameChannels::default();
    let (old, got_old) = capture();
    let old_id = old.id();
    let (new, got_new) = capture();
    assert!(table.subscribe("main", old).is_none());
    let replaced = table.subscribe("main", new).expect("旧订阅交回");
    assert_eq!(replaced.id(), old_id);
    drop(replaced);
    let mut b = Broadcaster::new();
    table.deliver(&b.flush(&frame(1, 1), &dict()), &all_alive);
    assert!(
        got_old.lock().expect("抓包").is_empty(),
        "旧页面的 Channel 不再写"
    );
    assert_eq!(decoded(&got_new).len(), 3);
    assert!(table.contains("main"));
    assert!(table.remove("main").is_some());
    assert!(!table.contains("main"));
    assert!(table.remove("main").is_none());
}

/// 关窗 / 写失败：窗口已不在的订阅先摘掉、一条不写；写失败的本批不再写、批末摘掉，之后也不再写。
#[test]
fn closed_windows_and_failed_writes_are_dropped() {
    let mut table = FrameChannels::default();
    let (overlay, got_overlay) = capture();
    let (dead, dead_calls) = failing();
    let (closed, got_closed) = capture();
    table.subscribe("overlay", overlay);
    table.subscribe("panel-deck", dead);
    table.subscribe("panel-opp", closed);
    let alive = |label: &str| label != "panel-opp";
    let mut b = Broadcaster::new();
    let out = table.deliver(&b.flush(&frame(1, 1), &dict()), &alive);
    assert_eq!(dead_calls.load(Ordering::SeqCst), 1, "写失败之后本批不再写");
    assert!(
        got_closed.lock().expect("抓包").is_empty(),
        "窗口已不在：一条不写"
    );
    assert_eq!(out.dropped.len(), 2);
    assert_eq!(out.sent, 3, "只有 overlay 的三条");
    assert!(table.contains("overlay"));
    assert!(!table.contains("panel-deck"));
    assert!(!table.contains("panel-opp"));
    drop(out);
    table.deliver(&b.flush(&frame(2, 2), &dict()), &all_alive);
    assert_eq!(
        dead_calls.load(Ordering::SeqCst),
        1,
        "摘掉之后不再往死 Channel 写"
    );
    assert_eq!(decoded(&got_overlay).len(), 4, "热帧变了：overlay 再收一条");
}

/// 按受众挑热帧字节——主窗收全量，悬浮层 / 面板收裁剪版；字典 / 分片人人相同；`renderer-ready`
/// 的定向补发按那扇窗的受众收。
#[test]
fn each_window_gets_the_hot_frame_for_its_audience() {
    // 裁剪版去掉了 `game`（全量热帧是 `{"lang":"zh-CN","game":{"turn":3}}`）
    let lite = r#"{"lang":"zh-CN"}"#;
    let mut f = frame(1, 3);
    f.views = vec![(FrameAudience::Overlay, Arc::from(lite))];
    let mut b = Broadcaster::new();
    let emits = b.flush(&f, &dict());
    assert_eq!(emits.len(), 3);
    let mut table = FrameChannels::default();
    let (main, got_main) = capture();
    let (overlay, got_overlay) = capture();
    let (panel, got_panel) = capture();
    table.subscribe("main", main);
    table.subscribe("overlay", overlay);
    table.subscribe("panel-deck", panel);
    let out = table.deliver(&emits, &all_alive);
    assert_eq!(out.sent, 9, "三扇窗 × 三条");
    assert_eq!(out.routed, vec![false; 3]);
    {
        let raw = got_main.lock().expect("抓包");
        assert_eq!(&raw[2][1..], emits[2].payload.as_bytes(), "主窗：全量热帧");
    }
    assert_eq!(decoded(&got_main)[2].1["game"]["turn"], json!(3));
    for got in [&got_overlay, &got_panel] {
        let raw = got.lock().expect("抓包");
        assert_eq!(&raw[0][1..], emits[0].payload.as_bytes(), "字典不分受众");
        assert_eq!(&raw[1][1..], emits[1].payload.as_bytes(), "分片不分受众");
        assert_eq!(
            &raw[2][1..],
            br#"{"seq":1,"lang":"zh-CN"}"#.as_slice(),
            "悬浮层 / 面板：裁剪版"
        );
    }
    // 定向补发：悬浮层按自己的受众收；主窗收全量
    table.deliver(&b.on_renderer_ready("overlay", &f, &dict()), &all_alive);
    assert_eq!(
        decoded(&got_overlay).last().map(|(_, v)| v.clone()),
        Some(json!({ "seq": 1, "lang": "zh-CN" }))
    );
    table.deliver(&b.on_renderer_ready("main", &f, &dict()), &all_alive);
    assert_eq!(
        decoded(&got_main).last().map(|(_, v)| v.clone()),
        Some(emits[2].payload_value())
    );
}

/// 声明了主窗投影的主窗订阅只收投影的键（热帧少对局态 7 键、分片少 metaStats / bgPool），整份补发
/// 同样；没声明受众的主窗与悬浮层收到的字节与事件载荷逐字节相同。
#[test]
fn declared_main_projection_gets_trimmed_bytes_and_undeclared_windows_do_not() {
    use super::ShardValue;
    let st = hm_contract::types::AppState {
        lang: "zh-CN".to_string(),
        secrets: Some(Default::default()),
        counters: Some(Default::default()),
        bg: Some(Default::default()),
        ..hm_contract::types::AppState::default()
    };
    let body = super::hot_frame_body(&st).expect("直出");
    let f = StateFrame::new(
        3,
        super::assemble_scoped(&body, &[]),
        "zh-CN".to_string(),
        vec![
            ("settings", ShardValue::by_content(json!({ "a": 1 }))),
            (
                "metaStats",
                ShardValue::by_content(json!({ "CS2_029": { "wr": 55.0 } })),
            ),
            ("bgPool", ShardValue::by_content(Value::Null)),
        ],
    );
    let mut b = Broadcaster::new();
    let emits = b.flush(&f, &dict());
    assert_eq!(emits.len(), 3);

    // 两张表：订阅表按 label 一条，同一个 label 的两种订阅分开看
    let declared = json!(hm_contract::ipc::STATE_STREAM_AUDIENCE_MAIN);
    let mut hm_ui = FrameChannels::default();
    let (lean, got_lean) = capture();
    hm_ui.subscribe_as(
        "main",
        FrameAudience::of_subscription("main", Some(&declared)),
        lean,
    );
    let mut ts = FrameChannels::default();
    let (main, got_main) = capture();
    let (overlay, got_overlay) = capture();
    ts.subscribe("main", main);
    ts.subscribe("overlay", overlay);
    hm_ui.deliver(&emits, &all_alive);
    ts.deliver(&emits, &all_alive);

    for got in [&got_main, &got_overlay] {
        let raw = got.lock().expect("抓包");
        assert_eq!(raw.len(), 3);
        for (bytes, e) in raw.iter().zip(&emits) {
            assert_eq!(
                &bytes[1..],
                e.payload.as_bytes(),
                "{} 逐字节同事件载荷",
                e.channel
            );
        }
    }
    let lean = decoded(&got_lean);
    assert_eq!(lean[0].1, json!({ "k": "v" }), "字典不分受众");
    assert_eq!(
        lean[1].1,
        json!({ "settings": { "a": 1 } }),
        "分片只收 settings"
    );
    let full = emits[2].payload_value();
    let mut want = full.as_object().expect("对象").clone();
    for key in [
        "secrets", "grave", "board", "counters", "effects", "discover", "bg",
    ] {
        assert!(want.remove(key).is_some(), "全量带 {key}");
    }
    assert_eq!(
        lean[2].1,
        Value::Object(want),
        "热帧少对局态 7 键，其余同全量"
    );
    assert_eq!(lean[2].1["seq"], json!(3));

    // 页面重载后的整份补发：同样按声明的受众收
    hm_ui.deliver(&b.on_renderer_ready("main", &f, &dict()), &all_alive);
    let lean = decoded(&got_lean);
    assert_eq!(lean.len(), 6);
    assert_eq!(lean[4].1, json!({ "settings": { "a": 1 } }));
    assert!(lean[5].1.get("secrets").is_none());
    assert!(lean[5].1.get("bg").is_none());
}

/// 非状态流的消息（热键 / 剪贴板 / 聚焦……）不经 Channel。
#[test]
fn non_stream_messages_do_not_use_channels() {
    let mut table = FrameChannels::default();
    let (overlay, got) = capture();
    table.subscribe("overlay", overlay);
    let hotkey = Emit {
        target: EmitTarget::Window("overlay".to_string()),
        channel: "overlay-hotkey",
        payload: Arc::from(r#"{"action":"toggle-lock"}"#),
        views: Vec::new(),
    };
    let out = table.deliver(&[hotkey], &all_alive);
    assert_eq!(out.routed, vec![false]);
    assert_eq!(out.sent, 0);
    assert!(got.lock().expect("抓包").is_empty());
}
