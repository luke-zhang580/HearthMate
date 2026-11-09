use super::{
    Broadcaster, Emit, EmitTarget, FrameAudience, FrameChannel, FrameChannels, StateFrame,
    StreamAck, MAX_ORPHANED_BYTES, MAX_UNACKED_BYTES, MAX_UNACKED_MSGS,
    RESYNC_REQUEST_MIN_INTERVAL, RESYNC_RETRY_ACKS, STATE_CHANNEL,
};
use crate::test_support::{capture_channel as capture, decode_frames as decoded};
use hm_contract::ipc::StreamKind;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MIB: usize = 1024 * 1024;

fn frame(seq: i64) -> StateFrame {
    let Value::Object(state) = json!({
        "seq": seq,
        "lang": "zh-CN",
        "game": { "turn": 1 },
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

/// 一条热帧广播（载荷 `{"seq":n}`）。
fn hot(n: usize) -> Emit {
    Emit::all(STATE_CHANNEL, Arc::from(format!(r#"{{"seq":{n}}}"#)))
}

/// 恰好 `len` 字节的 JSON 串载荷（写进 Channel 是 `len + 1` 字节：多 1 字节帧标签）。
fn blob(len: usize) -> Arc<str> {
    let mut s = String::with_capacity(len);
    s.push('"');
    s.extend(std::iter::repeat_n('x', len - 2));
    s.push('"');
    Arc::from(s)
}

/// 定向给 `label` 的一条热帧（整份重发的形状：`renderer-ready` / 确认触发的补发都是定向消息）。
fn replay_to(label: &str, payload: Arc<str>) -> Emit {
    Emit {
        target: EmitTarget::Window(label.to_string()),
        channel: STATE_CHANNEL,
        payload,
        views: Vec::new(),
    }
}

/// 只计数、不留字节的 Channel。
fn sink() -> (FrameChannel, Arc<AtomicUsize>) {
    let writes = Arc::new(AtomicUsize::new(0));
    let hits = Arc::clone(&writes);
    let channel = FrameChannel::new(move |_| {
        hits.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    (channel, writes)
}

/// 前 `ok` 次写成功、之后一律失败的 Channel（WebView2 渲染进程中途没了）。
fn flaky(ok: usize) -> FrameChannel {
    let calls = AtomicUsize::new(0);
    FrameChannel::new(move |_| {
        if calls.fetch_add(1, Ordering::SeqCst) < ok {
            Ok(())
        } else {
            Err(tauri::Error::WindowNotFound)
        }
    })
}

/// 按 label 定受众登记，交回代次（被替换的旧 Channel 直接丢弃）。
fn join(table: &mut FrameChannels, label: &str, channel: FrameChannel) -> u64 {
    table
        .subscribe_tracked(label, FrameAudience::of_label(label), channel)
        .0
}

/// 这扇窗当前订阅的确认账（[`FrameChannels::diagnostics`]）。
fn diag(table: &FrameChannels, label: &str) -> Value {
    table.diagnostics()["windows"][label].clone()
}

/// 这扇窗跨订阅遗留的账；没有遗留时为 `null`。
fn orphaned(table: &FrameChannels, label: &str) -> Value {
    table.diagnostics()["orphaned"][label].clone()
}

fn accepted(resync: bool) -> StreamAck {
    StreamAck::Accepted { resync }
}

/// 不确认、一批连发 `n` 条热帧（载荷 `{"seq":1}` 起），交回写出的份数。
fn flood(table: &mut FrameChannels, n: usize) -> usize {
    let emits: Vec<Emit> = (1..=n).map(hot).collect();
    table.deliver(&emits, &all_alive).sent
}

/// 连发 40 帧不确认：只写出前 32 条（条数预算），第 33 条起停写并记「恢复时整份重发」；停写只记一次
/// （`stalls` = 1，告警随之只打一次），停写期间再来的热帧一条不写。字节预算同理：1 MiB 的消息写到第 4 条超 4 MiB。
#[test]
fn forty_unacked_frames_write_at_most_the_budget_then_stall_once_a08() {
    assert_eq!(MAX_UNACKED_MSGS, 32);
    assert_eq!(MAX_UNACKED_BYTES, 4 * MIB as u64);
    let mut table = FrameChannels::default();
    let (overlay, got) = capture();
    join(&mut table, "overlay", overlay);
    assert_eq!(flood(&mut table, 40), MAX_UNACKED_MSGS);
    let seqs: Vec<Value> = decoded(&got)
        .into_iter()
        .map(|(_, v)| v["seq"].clone())
        .collect();
    let want: Vec<Value> = (1..=MAX_UNACKED_MSGS).map(|n| json!(n)).collect();
    assert_eq!(seqs, want, "写出的是前 32 条，超预算的丢弃");
    assert!(table.is_stalled("overlay"));
    let d = diag(&table, "overlay");
    assert_eq!(d["sent"], json!(32));
    assert_eq!(d["unacked"], json!(32));
    assert_eq!(d["needResync"], json!(true));
    assert_eq!(d["stalls"], json!(1), "40 条里 8 条撞预算，停写只记一次");
    // 停写期间：再来一批照样不写，也不再记停写
    assert_eq!(flood(&mut table, 5), 0);
    assert_eq!(got.lock().expect("抓包").len(), 32);
    assert_eq!(diag(&table, "overlay")["stalls"], json!(1));

    let mut table = FrameChannels::default();
    let (panel, writes) = sink();
    join(&mut table, "panel-deck", panel);
    let mib = blob(MIB);
    let emits: Vec<Emit> = (0..5)
        .map(|_| Emit::all(STATE_CHANNEL, Arc::clone(&mib)))
        .collect();
    assert_eq!(table.deliver(&emits, &all_alive).sent, 3);
    assert_eq!(writes.load(Ordering::SeqCst), 3);
    assert!(table.is_stalled("panel-deck"));
    let d = diag(&table, "panel-deck");
    assert_eq!(d["inflightBytes"], json!(3 * (MIB as u64 + 1)));
    assert_eq!(d["stalls"], json!(1));
}

/// 累计确认只扣已确认的那部分：发 10 条、确认 4 → 在途 6；重复 / 更旧的确认不弹出、不回退，但都算心跳；
/// 确认 10 → 清零。
#[test]
fn cumulative_ack_releases_only_the_acknowledged_part_a08() {
    let mut table = FrameChannels::default();
    let (overlay, got) = capture();
    let sub = join(&mut table, "overlay", overlay);
    assert_eq!(flood(&mut table, 10), 10);
    let lens: Vec<u64> = got
        .lock()
        .expect("抓包")
        .iter()
        .map(|m| m.len() as u64)
        .collect();
    let tail = |from: usize| -> u64 { lens[from..].iter().sum() };
    assert_eq!(diag(&table, "overlay")["inflightBytes"], json!(tail(0)));

    assert_eq!(table.ack("overlay", sub, 4), accepted(false));
    let d = diag(&table, "overlay");
    assert_eq!(d["acked"], json!(4));
    assert_eq!(d["unacked"], json!(6));
    assert_eq!(d["inflightBytes"], json!(tail(4)), "只扣前 4 条的字节");

    // 重复确认 / 比已确认还旧的确认：不弹出、不回退
    assert_eq!(table.ack("overlay", sub, 4), accepted(false));
    assert_eq!(table.ack("overlay", sub, 2), accepted(false));
    let d = diag(&table, "overlay");
    assert_eq!(d["acked"], json!(4));
    assert_eq!(d["unacked"], json!(6));
    assert_eq!(d["inflightBytes"], json!(tail(4)));
    assert_eq!(table.subs[0].acks, 3, "三次确认都算心跳");

    assert_eq!(table.ack("overlay", sub, 10), accepted(false));
    let d = diag(&table, "overlay");
    assert_eq!(d["acked"], json!(10));
    assert_eq!(d["unacked"], json!(0));
    assert_eq!(d["inflightBytes"], json!(0));
    assert_eq!(d["stalled"], json!(false));
}

/// 被拒的确认（`state-stream-ack` 回包：`staleSub` / `outOfRange` / `notSubscribed`）：上一条订阅或 0 代的
/// 迟到确认、超过已写出条数的、没订阅的窗口；被拒的不算心跳。
#[test]
fn acks_from_another_subscription_beyond_sent_or_unsubscribed_are_rejected_a08() {
    let mut table = FrameChannels::default();
    let (old, _) = capture();
    let (new, _) = capture();
    let first = join(&mut table, "main", old);
    assert_eq!(first, 1, "代次从 1 起（0 = 宿主不收确认）");
    let second = join(&mut table, "main", new);
    assert!(second > first, "同一扇窗重新订阅换新代次");
    assert_eq!(table.sub_of("main"), Some(second));
    assert_eq!(table.renderer_progress("main"), Some((second, 0)));
    assert_eq!(table.ack("main", first, 0), StreamAck::StaleSub);
    assert_eq!(table.ack("main", 0, 0), StreamAck::StaleSub);
    assert_eq!(
        table.ack("main", second, 1),
        StreamAck::OutOfRange,
        "一条没写"
    );
    assert_eq!(flood(&mut table, 2), 2);
    assert_eq!(table.ack("main", second, 3), StreamAck::OutOfRange);
    assert_eq!(
        table.renderer_progress("main"),
        Some((second, 0)),
        "无效确认不延长未响应恢复期"
    );
    assert_eq!(table.ack("main", second, 2), accepted(false));
    assert_eq!(table.subs[0].acks, 1, "被拒的确认不算心跳");
    assert_eq!(table.ack("overlay", second, 0), StreamAck::NotSubscribed);
    assert!(table.remove("main").is_some());
    assert_eq!(table.sub_of("main"), None);
    assert_eq!(table.ack("main", second, 2), StreamAck::NotSubscribed);
    assert_eq!(
        table.renderer_progress("main"),
        Some((second, 1)),
        "导航摘订阅不丢已确认的进展"
    );
    table.forget_window("main");
    assert_eq!(table.renderer_progress("main"), None);
}

/// 停写后的确认（含心跳）把在途降到一半（16 条）以下 → 要定向整份重发，紧接的心跳不重复要；调用方锁外
/// `push_renderer_ready` 的整份重发按「字典 → 分片 → 热帧」写完（不看预算），need_resync 清掉、恢复常规投递。
#[test]
fn stalled_window_asks_for_resync_once_inflight_halves_and_replay_resumes_it_a08() {
    let mut table = FrameChannels::default();
    let (overlay, got) = capture();
    let sub = join(&mut table, "overlay", overlay);
    assert_eq!(flood(&mut table, 40), 32);
    assert!(table.is_stalled("overlay"));
    assert_eq!(table.ack("overlay", sub, 15), accepted(false), "在途 17 条");
    assert_eq!(table.ack("overlay", sub, 16), accepted(true), "在途 16 条");
    assert_eq!(table.ack("overlay", sub, 16), accepted(false), "不重复要");
    assert!(table.is_stalled("overlay"), "重发写出之前仍停写");
    assert_eq!(flood(&mut table, 1), 0);

    let mut b = Broadcaster::new();
    let out = table.deliver(
        &b.on_renderer_ready("overlay", &frame(41), &dict()),
        &all_alive,
    );
    assert_eq!(out.routed, vec![true; 3]);
    assert_eq!(out.sent, 3);
    let msgs = decoded(&got);
    assert_eq!(msgs.len(), 35);
    let kinds: Vec<StreamKind> = msgs[32..].iter().map(|(k, _)| *k).collect();
    assert_eq!(
        kinds,
        vec![StreamKind::I18n, StreamKind::Shard, StreamKind::State]
    );
    assert_eq!(msgs[34].1["seq"], json!(41));
    assert!(!table.is_stalled("overlay"));
    let d = diag(&table, "overlay");
    assert_eq!(d["needResync"], json!(false));
    assert_eq!(d["unacked"], json!(19), "旧的 16 条 + 重发 3 条");
    assert_eq!(d["stalls"], json!(1));
    assert_eq!(flood(&mut table, 1), 1, "恢复常规投递");
    assert_eq!(table.ack("overlay", sub, 36), accepted(false));
    assert_eq!(diag(&table, "overlay")["unacked"], json!(0));
}

/// 请求过整份重发后又收到 8 次确认仍没发出（重发任务异常退出），就再请求一次。
#[test]
fn resync_request_repeats_when_no_replay_follows_within_eight_acks_a08() {
    let mut table = FrameChannels::default();
    let (overlay, _) = sink();
    let sub = join(&mut table, "overlay", overlay);
    flood(&mut table, 40);
    assert_eq!(table.ack("overlay", sub, 16), accepted(true));
    for _ in 1..RESYNC_RETRY_ACKS {
        assert_eq!(table.ack("overlay", sub, 16), accepted(false));
    }
    assert_eq!(
        table.ack("overlay", sub, 16),
        accepted(true),
        "第 8 次心跳仍没等到重发：再要一次"
    );
    assert_eq!(table.ack("overlay", sub, 16), accepted(false));
}

/// 停写期间（在途还没降到一半）的定向整份重发判定不发，但三条都算已接手、不回落事件（订阅了 Channel 的窗口
/// 不挂事件监听，回落只会绕过限流）；常规广播一条不写；没订阅的窗口照旧回落事件。判定不发不留重发请求。
#[test]
fn stalled_window_swallows_targeted_replay_instead_of_falling_back_to_events_a08() {
    let mut table = FrameChannels::default();
    let (overlay, got) = capture();
    let sub = join(&mut table, "overlay", overlay);
    flood(&mut table, 40);
    let mut b = Broadcaster::new();
    let out = table.deliver(
        &b.on_renderer_ready("overlay", &frame(41), &dict()),
        &all_alive,
    );
    assert_eq!(out.routed, vec![true; 3], "已接手，调用方不再走事件");
    assert_eq!(out.sent, 0);
    assert_eq!(got.lock().expect("抓包").len(), 32);
    assert!(table.is_stalled("overlay"));
    assert_eq!(diag(&table, "overlay")["needResync"], json!(true));

    let out = table.deliver(&[hot(42)], &all_alive);
    assert_eq!(out.routed, vec![false], "全局消息本就不算定向");
    assert_eq!(out.sent, 0);
    assert_eq!(got.lock().expect("抓包").len(), 32);

    let out = table.deliver(
        &b.on_renderer_ready("main", &frame(43), &dict()),
        &all_alive,
    );
    assert_eq!(out.routed, vec![false; 3], "没订阅的窗口回落事件");

    assert_eq!(table.ack("overlay", sub, 16), accepted(true));
}

/// 跨订阅遗留：替换 / 摘掉（页面重载）时旧订阅没确认的字节记到 label 名下，累计超 64 MiB 后新订阅一登记即
/// 降级（一条不写、定向的也算已接手、不要重发），页面重载不清；窗口销毁（`forget_window`）才清零。
///
/// 每条订阅只留一份 4 MiB 的整份重发没确认（定向补发不看预算），16 份恰过 64 MiB；载荷共用一份，写进只计数的
/// Channel，峰值约 12 MiB。
#[test]
fn orphaned_bytes_across_resubscriptions_degrade_the_window_until_it_is_destroyed_a08() {
    let snapshot = blob(4 * MIB);
    let each = snapshot.len() as u64 + 1;
    assert!(15 * each <= MAX_ORPHANED_BYTES && 16 * each > MAX_ORPHANED_BYTES);
    let mut table = FrameChannels::default();
    for round in 0..16u64 {
        if round % 2 == 1 {
            // 页面开始重载：先摘（`forget_frame_channel`），再订阅
            assert!(table.remove("main").is_some());
        }
        let (main, writes) = sink();
        join(&mut table, "main", main);
        let want = if round == 0 {
            Value::Null
        } else {
            json!(round * each)
        };
        assert_eq!(orphaned(&table, "main")["bytes"], want, "第 {round} 轮");
        assert!(!table.is_degraded("main"));
        let out = table.deliver(&[replay_to("main", Arc::clone(&snapshot))], &all_alive);
        assert_eq!(out.sent, 1, "第 {round} 轮");
        assert_eq!(writes.load(Ordering::SeqCst), 1);
    }

    let (main, got) = capture();
    let sub = join(&mut table, "main", main);
    assert!(table.is_degraded("main"));
    assert_eq!(
        orphaned(&table, "main"),
        json!({ "bytes": 16 * each, "degraded": true })
    );
    assert_eq!(diag(&table, "main")["degraded"], json!(true));
    assert_eq!(table.deliver(&[hot(1)], &all_alive).sent, 0);
    let mut b = Broadcaster::new();
    let out = table.deliver(&b.on_renderer_ready("main", &frame(2), &dict()), &all_alive);
    assert_eq!(out.routed, vec![true; 3], "降级：定向的也算已接手");
    assert_eq!(out.sent, 0);
    assert!(got.lock().expect("抓包").is_empty());
    assert!(table.stall("main", "测试"));
    assert_eq!(
        table.ack("main", sub, 0),
        accepted(false),
        "降级的窗不要重发"
    );

    // 页面重载不清遗留
    assert!(table.remove("main").is_some());
    let (again, _) = capture();
    join(&mut table, "main", again);
    assert!(table.is_degraded("main"));

    // 窗口销毁才清：同 label 补建的新窗从零起步
    assert!(table.forget_window("main").is_some());
    assert!(!table.contains("main"));
    assert!(!table.is_degraded("main"));
    assert_eq!(orphaned(&table, "main"), Value::Null);
    let (fresh, got) = capture();
    join(&mut table, "main", fresh);
    assert_eq!(diag(&table, "main")["degraded"], json!(false));
    assert_eq!(table.deliver(&[hot(3)], &all_alive).sent, 1);
    assert_eq!(decoded(&got).len(), 1);
}

/// 写失败摘掉的订阅：没确认的字节记进遗留；窗口已不在（`alive` 为假）的不记（tauri 的队列随 webview 清了）。
#[test]
fn failed_writes_orphan_unacked_bytes_but_closed_windows_do_not_a08() {
    let mut table = FrameChannels::default();
    join(&mut table, "panel-deck", flaky(2));
    assert_eq!(table.deliver(&[hot(1), hot(2)], &all_alive).sent, 2);
    let inflight = diag(&table, "panel-deck")["inflightBytes"].clone();
    assert_eq!(inflight, json!(2 * (r#"{"seq":1}"#.len() as u64 + 1)));
    let out = table.deliver(&[hot(3)], &all_alive);
    assert_eq!(out.sent, 0);
    assert_eq!(out.dropped.len(), 1);
    assert!(!table.contains("panel-deck"));
    assert_eq!(orphaned(&table, "panel-deck")["bytes"], inflight);

    let (opp, _) = capture();
    join(&mut table, "panel-opp", opp);
    assert_eq!(table.deliver(&[hot(4)], &all_alive).sent, 1);
    let alive = |label: &str| label != "panel-opp";
    let out = table.deliver(&[hot(5)], &alive);
    assert_eq!(out.dropped.len(), 1);
    assert_eq!(orphaned(&table, "panel-opp"), Value::Null);
}

/// 环空时单条超过字节上限的消息照样放行（之后再来的才停写）；整份重发的字节不计入停写判定，但计入恢复判定。
#[test]
fn oversized_message_passes_on_an_empty_ring_and_replay_bytes_do_not_stall_a08() {
    let mut table = FrameChannels::default();
    let (overlay, writes) = sink();
    let sub = join(&mut table, "overlay", overlay);
    let huge = blob(5 * MIB);
    assert!(huge.len() as u64 > MAX_UNACKED_BYTES);
    let huge = Emit::all(STATE_CHANNEL, huge);
    assert_eq!(table.deliver(&[huge], &all_alive).sent, 1);
    assert!(!table.is_stalled("overlay"));
    assert_eq!(table.deliver(&[hot(2)], &all_alive).sent, 0);
    assert!(table.is_stalled("overlay"));
    assert_eq!(table.ack("overlay", sub, 1), accepted(true));
    assert_eq!(writes.load(Ordering::SeqCst), 1);

    // 3 条 1 MiB 常规帧（seq 1..=3）+ 一份 3 MiB 整份重发（seq 4）：在途已超 4 MiB，但不算重发的只有 3 MiB 出头
    let mut table = FrameChannels::default();
    let (overlay, writes) = sink();
    let sub = join(&mut table, "overlay", overlay);
    let mib = blob(MIB);
    let frames: Vec<Emit> = (0..3)
        .map(|_| Emit::all(STATE_CHANNEL, Arc::clone(&mib)))
        .collect();
    assert_eq!(table.deliver(&frames, &all_alive).sent, 3);
    let out = table.deliver(&[replay_to("overlay", blob(3 * MIB))], &all_alive);
    assert_eq!(out.sent, 1);
    let inflight = diag(&table, "overlay")["inflightBytes"]
        .as_u64()
        .expect("字节数");
    assert!(inflight > MAX_UNACKED_BYTES, "在途 {inflight} 已超字节上限");
    assert_eq!(
        table.deliver(&[hot(5)], &all_alive).sent,
        1,
        "重发的字节不计入停写判定"
    );
    assert!(!table.is_stalled("overlay"));
    let one_more = Emit::all(STATE_CHANNEL, Arc::clone(&mib));
    assert_eq!(table.deliver(&[one_more], &all_alive).sent, 0);
    assert!(table.is_stalled("overlay"));
    // 确认前 3 条：剩下的几乎全是重发（3 MiB 出头 > 2 MiB），不到恢复线
    assert_eq!(table.ack("overlay", sub, 3), accepted(false));
    assert_eq!(table.ack("overlay", sub, 4), accepted(true));
    assert_eq!(writes.load(Ordering::SeqCst), 5);
}

/// 整份重发作为整体只在开始前看一次预算：不停写时 40 条定向一次写完；条数照计，之后的常规帧停写。
#[test]
fn replay_is_judged_once_and_written_whole_but_still_counts_a08() {
    let mut table = FrameChannels::default();
    let (overlay, writes) = sink();
    join(&mut table, "overlay", overlay);
    let replay: Vec<Emit> = (1..=40)
        .map(|n| replay_to("overlay", Arc::from(format!(r#"{{"seq":{n}}}"#))))
        .collect();
    let out = table.deliver(&replay, &all_alive);
    assert_eq!(out.sent, 40);
    assert_eq!(out.routed, vec![true; 40]);
    assert!(!table.is_stalled("overlay"));
    assert_eq!(diag(&table, "overlay")["unacked"], json!(40));
    assert_eq!(table.deliver(&[hot(41)], &all_alive).sent, 0);
    assert!(table.is_stalled("overlay"));
    assert_eq!(writes.load(Ordering::SeqCst), 40);
}

/// `stall(label)`（WebView2 渲染进程未响应）：置停写与 need_resync，重复调用不重复记；停写期间常规广播不写；渲染层恢复
/// 后的心跳确认（没有新确认）触发整份重发，重发写完恢复投递。没订阅的窗口返回 `false`。
#[test]
fn explicit_stall_holds_writes_until_a_heartbeat_ack_triggers_resync_a08() {
    let mut table = FrameChannels::default();
    let (overlay, got) = capture();
    let sub = join(&mut table, "overlay", overlay);
    assert_eq!(flood(&mut table, 2), 2);
    assert!(table.stall("overlay", "渲染进程未响应"));
    assert!(!table.stall("panel-deck", "渲染进程未响应"), "没订阅的窗口");
    assert!(table.is_stalled("overlay"));
    let d = diag(&table, "overlay");
    assert_eq!(d["needResync"], json!(true));
    assert_eq!(d["stalls"], json!(1));
    assert!(table.stall("overlay", "渲染进程未响应"));
    assert_eq!(
        diag(&table, "overlay")["stalls"],
        json!(1),
        "已停写：不重复记"
    );
    assert_eq!(flood(&mut table, 3), 0, "停写期间常规广播不写");
    assert_eq!(table.ack("overlay", sub, 0), accepted(true), "心跳即恢复");

    let mut b = Broadcaster::new();
    let out = table.deliver(
        &b.on_renderer_ready("overlay", &frame(9), &dict()),
        &all_alive,
    );
    assert_eq!(out.sent, 3);
    assert!(!table.is_stalled("overlay"));
    assert_eq!(diag(&table, "overlay")["needResync"], json!(false));
    assert_eq!(flood(&mut table, 1), 1);
    assert_eq!(decoded(&got).len(), 6);
}

/* ───── 整份重发按订阅合并、未确认期间不叠发；确认可带 resync 请求 ───── */

/// 给 `label` 定向整份重发一次（字典 → 分片 → 热帧，共 3 条），交回投递结论。
fn ready(
    table: &mut FrameChannels,
    b: &mut Broadcaster,
    label: &str,
    seq: i64,
) -> super::ChannelDelivery {
    table.deliver(
        &b.on_renderer_ready(label, &frame(seq), &dict()),
        &all_alive,
    )
}

/// 上一份整份重发没确认完时，再来的 `renderer-ready` 不发第二份（算已接手、不回落事件）、只置 pending；停写恢复
/// 的心跳确认同样等着；确认越过上一份的结束序号后恰好要一份，发完 pending / need_resync 清掉、记下新的结束序号。
#[test]
fn unconfirmed_replay_defers_renderer_ready_and_stall_recovery_until_acked_a08r2() {
    let mut table = FrameChannels::default();
    let (overlay, got) = capture();
    let sub = join(&mut table, "overlay", overlay);
    let mut b = Broadcaster::new();
    assert_eq!(ready(&mut table, &mut b, "overlay", 1).sent, 3);
    assert_eq!(diag(&table, "overlay")["replayEnd"], json!(3));

    let out = ready(&mut table, &mut b, "overlay", 2);
    assert_eq!(out.routed, vec![true; 3], "已接手，调用方不再走事件");
    assert_eq!(out.sent, 0, "上一份没确认完：不发第二份");
    assert_eq!(diag(&table, "overlay")["resyncPending"], json!(true));
    assert_eq!(flood(&mut table, 1), 1, "常规广播照写（seq 4）");

    // 停写恢复路径同样遵守：心跳确认没越过上一份的结束序号就不要
    assert!(table.stall("overlay", "渲染进程未响应"));
    assert_eq!(table.ack("overlay", sub, 0), accepted(false), "心跳");
    assert_eq!(table.ack("overlay", sub, 2), accepted(false));
    assert_eq!(table.ack("overlay", sub, 3), accepted(true), "越过结束序号");
    assert_eq!(table.ack("overlay", sub, 3), accepted(false), "不重复要");
    assert_eq!(diag(&table, "overlay")["replayEnd"], Value::Null);

    assert_eq!(ready(&mut table, &mut b, "overlay", 3).sent, 3);
    assert!(!table.is_stalled("overlay"));
    let d = diag(&table, "overlay");
    assert_eq!(d["resyncPending"], json!(false));
    assert_eq!(d["needResync"], json!(false));
    assert_eq!(d["replayEnd"], json!(7));
    assert_eq!(decoded(&got).len(), 7, "两份重发 + 一条常规帧");
    assert_eq!(
        table.ack("overlay", sub, 7),
        accepted(false),
        "没有待发的了"
    );
    assert_eq!(diag(&table, "overlay")["replayEnd"], Value::Null);
}

/// 一份整份重发没确认完期间连来 5 次重发请求（`renderer-ready` ×3、resync ×2）只合并成一份：确认越过结束序号时
/// 要一次，发完之后再确认不再要。
#[test]
fn five_replay_requests_during_one_unconfirmed_replay_merge_into_one_a08r2() {
    let mut table = FrameChannels::default();
    let (overlay, writes) = sink();
    let sub = join(&mut table, "overlay", overlay);
    let mut b = Broadcaster::new();
    let t0 = Instant::now();
    assert_eq!(ready(&mut table, &mut b, "overlay", 1).sent, 3);
    for seq in 2..=4 {
        assert_eq!(
            ready(&mut table, &mut b, "overlay", seq).sent,
            0,
            "seq {seq}"
        );
    }
    assert_eq!(table.ack_with("overlay", sub, 1, true, t0), accepted(false));
    assert_eq!(
        table.ack_with("overlay", sub, 2, true, t0 + RESYNC_REQUEST_MIN_INTERVAL),
        accepted(false),
        "隔满 2 s 的 resync 受理了，但上一份没确认完：合并"
    );
    assert_eq!(writes.load(Ordering::SeqCst), 3);
    assert_eq!(diag(&table, "overlay")["resyncPending"], json!(true));

    assert_eq!(table.ack("overlay", sub, 3), accepted(true));
    assert_eq!(table.ack("overlay", sub, 3), accepted(false));
    assert_eq!(ready(&mut table, &mut b, "overlay", 5).sent, 3);
    assert_eq!(
        table.ack("overlay", sub, 6),
        accepted(false),
        "合并成的那一份发完就没有待发的了"
    );
    assert_eq!(writes.load(Ordering::SeqCst), 6);
}

/// `ack(resync = true)`：先按常规处理 received，再置 need_resync；不停写、常规广播照写；结论里要一份整份重发，
/// 重发写完 need_resync 清掉。
#[test]
fn ack_with_resync_marks_need_resync_and_yields_one_replay_a08r2() {
    let mut table = FrameChannels::default();
    let (overlay, got) = capture();
    let sub = join(&mut table, "overlay", overlay);
    assert_eq!(flood(&mut table, 2), 2);
    assert_eq!(
        table.ack_with("overlay", sub, 2, true, Instant::now()),
        accepted(true)
    );
    let d = diag(&table, "overlay");
    assert_eq!(d["needResync"], json!(true));
    assert_eq!(d["unacked"], json!(0), "received 照常处理");
    assert!(!table.is_stalled("overlay"), "resync 不停写");
    assert_eq!(table.ack("overlay", sub, 2), accepted(false), "不重复要");
    assert_eq!(flood(&mut table, 1), 1, "常规广播照写");

    let mut b = Broadcaster::new();
    assert_eq!(ready(&mut table, &mut b, "overlay", 4).sent, 3);
    let d = diag(&table, "overlay");
    assert_eq!(d["needResync"], json!(false));
    assert_eq!(d["replayEnd"], json!(6));
    let kinds: Vec<StreamKind> = decoded(&got)[3..].iter().map(|(k, _)| *k).collect();
    assert_eq!(
        kinds,
        vec![StreamKind::I18n, StreamKind::Shard, StreamKind::State]
    );
}

/// 同一订阅 2 s 内第二次 resync 请求只记 debug、忽略（不报错、不置 need_resync）；满 2 s 再受理。新订阅从零起步。
#[test]
fn second_resync_request_within_two_seconds_is_ignored_a08r2() {
    assert_eq!(RESYNC_REQUEST_MIN_INTERVAL, Duration::from_secs(2));
    let mut table = FrameChannels::default();
    let (overlay, writes) = sink();
    let sub = join(&mut table, "overlay", overlay);
    let mut b = Broadcaster::new();
    let t0 = Instant::now();
    assert_eq!(table.ack_with("overlay", sub, 0, true, t0), accepted(true));
    assert_eq!(ready(&mut table, &mut b, "overlay", 1).sent, 3);
    assert_eq!(
        table.ack("overlay", sub, 3),
        accepted(false),
        "这份确认完，没有待办"
    );

    let soon = t0 + RESYNC_REQUEST_MIN_INTERVAL - Duration::from_millis(1);
    assert_eq!(
        table.ack_with("overlay", sub, 3, true, soon),
        accepted(false)
    );
    assert_eq!(diag(&table, "overlay")["needResync"], json!(false));
    assert_eq!(
        diag(&table, "overlay")["resyncDeferred"],
        json!(true),
        "窗口内的请求推迟、不丢"
    );
    assert_eq!(
        table.ack_with("overlay", sub, 3, true, t0 + RESYNC_REQUEST_MIN_INTERVAL),
        accepted(true)
    );
    assert_eq!(diag(&table, "overlay")["resyncDeferred"], json!(false));
    assert_eq!(writes.load(Ordering::SeqCst), 3);

    let (again, _) = sink();
    let fresh = join(&mut table, "overlay", again);
    assert_eq!(
        table.ack_with("overlay", fresh, 0, true, soon),
        accepted(true),
        "新订阅的限流从零起步"
    );
}

/// 限速的反例：界面两次 resync 相隔 2.1 s，第一次 IPC 晚到 0.4 s，宿主收到间隔只有 1.7 s——
/// 第二次不得丢：推迟到限速窗口开后，由不带 resync 的心跳确认受理并要一份整份重发。
#[test]
fn resync_arriving_inside_the_window_is_deferred_not_dropped_a08r3() {
    let mut table = FrameChannels::default();
    let (overlay, _writes) = sink();
    let sub = join(&mut table, "overlay", overlay);
    let mut b = Broadcaster::new();
    let t0 = Instant::now();
    // 第一次请求（界面 t=0 发出，宿主 t0 收到）：受理、整份重发并确认完
    assert_eq!(table.ack_with("overlay", sub, 0, true, t0), accepted(true));
    let sent = u64::try_from(ready(&mut table, &mut b, "overlay", 1).sent).expect("条数");
    assert_eq!(
        table.ack_with("overlay", sub, sent, false, t0),
        accepted(false)
    );
    // 第二次请求（界面 t=2.1 s 发出、第一次晚到 0.4 s → 宿主收到间隔 1.7 s）：推迟
    let second = t0 + Duration::from_millis(1_700);
    assert_eq!(
        table.ack_with("overlay", sub, sent, true, second),
        accepted(false)
    );
    assert_eq!(diag(&table, "overlay")["resyncDeferred"], json!(true));
    // 窗口未开的心跳：仍推迟
    let early = t0 + Duration::from_millis(1_900);
    assert_eq!(
        table.ack_with("overlay", sub, sent, false, early),
        accepted(false)
    );
    assert_eq!(diag(&table, "overlay")["resyncDeferred"], json!(true));
    // 窗口开后的心跳（不带 resync）：受理推迟的请求，要一份整份重发
    let heartbeat = t0 + RESYNC_REQUEST_MIN_INTERVAL + Duration::from_millis(100);
    assert_eq!(
        table.ack_with("overlay", sub, sent, false, heartbeat),
        accepted(true)
    );
    assert_eq!(diag(&table, "overlay")["resyncDeferred"], json!(false));
    assert_eq!(diag(&table, "overlay")["needResync"], json!(true));
}

/// 降级的窗口不受理 resync：不置 need_resync / pending、结论里不要重发；定向补发也一条不写。
#[test]
fn degraded_window_does_not_accept_resync_a08r2() {
    let mut table = FrameChannels::default();
    table.orphan("main", MAX_ORPHANED_BYTES + 1);
    let (main, got) = capture();
    let sub = join(&mut table, "main", main);
    assert!(table.is_degraded("main"));
    let t0 = Instant::now();
    assert_eq!(table.ack_with("main", sub, 0, true, t0), accepted(false));
    let d = diag(&table, "main");
    assert_eq!(d["needResync"], json!(false));
    assert_eq!(d["resyncPending"], json!(false));
    let mut b = Broadcaster::new();
    let out = ready(&mut table, &mut b, "main", 1);
    assert_eq!(out.routed, vec![true; 3]);
    assert_eq!(out.sent, 0);
    assert_eq!(
        table.ack_with("main", sub, 0, true, t0 + RESYNC_REQUEST_MIN_INTERVAL),
        accepted(false)
    );
    assert!(got.lock().expect("抓包").is_empty());
}
