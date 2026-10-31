//! 状态流消费回执的节流（审阅 A08「状态流缺消费者背压」界面侧缓解）：纯状态机，不碰 JS，原生可测。
//!
//! 协议（宿主侧同批实现）：`subscribe-state-stream` 的回包 `StateStreamSubscribed` 带 `sub`（本订阅号；缺失 = 0 = 宿主不
//! 支持 / 替身宿主，此后**不回执**）。渲染层经 `state-stream-ack { sub, received }` 告诉宿主「这条订阅上累计处理完了多少条
//! Channel 消息」（从 0 起每条 +1；坏帧丢弃也算处理完——宿主按条计在途，不计会让在途预算永久少一格）。回包 `{ ok }` 不看，
//! 失败不重试。节流与宿主 80 ms 的广播去抖互相独立：
//! - 距上次回执满 [`ACK_GAP_MS`]，处理完一条就回；
//! - 自上次回执起新处理满 [`ACK_BATCH`] 条（宿主在途预算 32 条的一半）立即回，不等间隔；
//! - 尾包：最后一条消息后 [`ACK_TAIL_MS`] 仍有未确认的，补回一次；
//! - 心跳：订阅成功后每 [`ACK_HEARTBEAT_MS`] 回一次（`received` 没变也回），宿主据此判断「渲染器曾无响应」后已恢复。
//!
//! 坏帧重同步（审阅 A08 复核）：Channel 消息解码失败只能丢弃，丢的若是字典 / 分片，界面状态会缺块。坏帧照常计入 `received`，
//! 另记「待请求重同步」（[`AckPacer::note_bad_frame`]）；下一次发出的回执（节流点、尾包或心跳，不单独发）带 `resync: true`
//! 请宿主整份重发，随即清掉。不单独发，送达仍 ≤ 1 s：坏帧这条距上次回执满 [`ACK_GAP_MS`] 就当场回，否则尾包 / 心跳带出。
//! 限速（宿主按订阅合并、2 s 内至多受理一次）：同一订阅两次请求间隔 ≥ [`RESYNC_GAP_MS`]；连续 [`RESYNC_BACKOFF_AFTER`] 次
//! 请求期间没有一帧解码成功（坏帧多半是确定性的，重发了还是坏），此后间隔退避到 ≥ [`RESYNC_BACKOFF_MS`]；任意一帧解码成功
//! （[`AckPacer::note_decoded`]）连续计数归零。限速期间待请求的不丢，窗口一开由下一次回执带出。
//!
//! 时刻一律由调用方传入（生产 `js_sys::Date::now()`，单测直接给数）；接线（两只计时、发命令、重新订阅 / 页面卸载时停掉）
//! 在 `bridge.rs`。只走 Channel 路径：事件回落（没有 `core.Channel` / 订阅失败）不建本状态机。

use serde_json::Value;

/// 距上次回执满这么久（毫秒），处理完一条消息就回。
pub(crate) const ACK_GAP_MS: f64 = 250.0;
/// 自上次回执起新处理满这么多条就立即回，不等 [`ACK_GAP_MS`]（宿主在途预算 32 条的一半）。
pub(crate) const ACK_BATCH: u64 = 16;
/// 尾包：最后一条消息后这么久（毫秒）仍有未确认的，补回一次。
pub(crate) const ACK_TAIL_MS: f64 = 250.0;
/// 心跳间隔（毫秒）：订阅成功后按这个间隔回执，`received` 没变也回。
pub(crate) const ACK_HEARTBEAT_MS: u64 = 1000;
/// 同一订阅两次重同步请求的最小间隔（毫秒），与宿主「2 s 内至多受理一次」对齐。
pub(crate) const RESYNC_GAP_MS: f64 = 2000.0;
/// 连续这么多次重同步请求期间没有一帧解码成功，此后的请求间隔退避到 [`RESYNC_BACKOFF_MS`]。
pub(crate) const RESYNC_BACKOFF_AFTER: u32 = 3;
/// 退避后的重同步请求最小间隔（毫秒）。
pub(crate) const RESYNC_BACKOFF_MS: f64 = 10_000.0;

/// 一次回执：`state-stream-ack` 的入参。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StreamAck {
    /// 订阅号（`subscribe-state-stream` 回包的 `sub`，非 0）
    pub(crate) sub: u64,
    /// 这条订阅上累计处理完的 Channel 消息条数
    pub(crate) received: u64,
    /// 本订阅上丢弃过解码不了的帧，请宿主整份重发（只在 `true` 时上线；宿主缺省 `false`）
    pub(crate) resync: bool,
}

/// 一条 Channel 订阅的回执节流。建 Channel 时新建（计数从 0 起），订阅回包到了 [`AckPacer::start`]，重新订阅 / 页面卸载时
/// [`AckPacer::stop`]（之后一律不回）。回包前就到的消息照计（宿主已按这条订阅计在途），只是要等 `start` 才回。
#[derive(Debug, Default)]
pub(crate) struct AckPacer {
    /// 订阅号；0 = 还没 `start` / 宿主不支持 / 已停，一律不回
    sub: u64,
    /// 已 `start` 或已 `stop`：订阅号只认第一次
    settled: bool,
    /// 累计处理完的条数
    applied: u64,
    /// 上次回执里的 `received`
    acked: u64,
    /// 上次回执的时刻（`start` 时以订阅成功时刻为基线）
    last_sent_ms: f64,
    /// 最后一条消息处理完的时刻
    last_applied_ms: f64,
    /// 丢过坏帧、重同步还没请求出去（下一次可带的回执带上）
    resync_pending: bool,
    /// 上次带 `resync` 的回执时刻（限速基线）；`None` = 本订阅还没请求过
    resync_sent_ms: Option<f64>,
    /// 自上次解码成功起连续请求了几次重同步（满 [`RESYNC_BACKOFF_AFTER`] 退避）
    resync_streak: u32,
}

impl AckPacer {
    /// 订阅回包到了：记下订阅号（0 = 宿主不支持 / 替身，从此不回），以此刻为节流基线。回包前已攒满一批的立即回；
    /// 不满一批的由尾包补（[`AckPacer::tail_due`]）。只认第一次；`stop` 之后不再起来。
    ///
    /// 重同步限速从这条订阅起算（间隔基线、连续计数清空）。回包前就丢的坏帧属于这条订阅（宿主建订阅后才往这个 Channel
    /// 写），待请求照留、随首次回执带出；订阅号 0 时一并清掉（永不回执）。
    pub(crate) fn start(&mut self, sub: u64, now: f64) -> Option<StreamAck> {
        if self.settled {
            return None;
        }
        self.settled = true;
        self.sub = sub;
        self.last_sent_ms = now;
        self.resync_sent_ms = None;
        self.resync_streak = 0;
        self.resync_pending &= self.live();
        (self.live() && self.unacked() >= ACK_BATCH).then(|| self.emit(now))
    }

    /// 停掉（重新订阅 / 页面卸载）：此后任何时刻都不回执，旧订阅号不再出现，待请求的重同步一并作废（新订阅整份重发）。
    pub(crate) fn stop(&mut self) {
        self.settled = true;
        self.sub = 0;
        self.resync_pending = false;
    }

    /// 一条 Channel 消息解码失败、已丢弃：记「待请求重同步」，由下一次发出的回执带出（不单独发；本条照常经
    /// [`AckPacer::on_applied`] 计数，距上次回执满间隔就当场回）。已停 / 订阅号 0 时不记（永不回执）。
    pub(crate) fn note_bad_frame(&mut self) {
        if self.settled && !self.live() {
            return;
        }
        self.resync_pending = true;
    }

    /// 一条 Channel 消息解码成功：重同步的连续请求计数归零（退避解除；间隔下限仍按上次请求算）。待请求的照留——
    /// 成功的这帧补不回丢掉的那块。
    pub(crate) fn note_decoded(&mut self) {
        self.resync_streak = 0;
    }

    /// 此刻能否带 `resync`：距上次请求满限速间隔（连续 [`RESYNC_BACKOFF_AFTER`] 次后为 [`RESYNC_BACKOFF_MS`]）。
    fn resync_open(&self, now: f64) -> bool {
        let gap = if self.resync_streak >= RESYNC_BACKOFF_AFTER {
            RESYNC_BACKOFF_MS
        } else {
            RESYNC_GAP_MS
        };
        self.resync_sent_ms.is_none_or(|at| now - at >= gap)
    }

    /// 在回执（订阅成功、订阅号非 0、没停）。心跳与尾包计时只在这时挂。
    pub(crate) fn live(&self) -> bool {
        self.sub != 0
    }

    fn unacked(&self) -> u64 {
        self.applied - self.acked
    }

    fn emit(&mut self, now: f64) -> StreamAck {
        self.acked = self.applied;
        self.last_sent_ms = now;
        let resync = self.resync_pending && self.resync_open(now);
        if resync {
            self.resync_pending = false;
            self.resync_sent_ms = Some(now);
            self.resync_streak = self.resync_streak.saturating_add(1);
        }
        StreamAck {
            sub: self.sub,
            received: self.applied,
            resync,
        }
    }

    /// 一条消息处理完（交给合帧器 / 作坏帧丢弃；坏帧先 [`AckPacer::note_bad_frame`]）：计数 +1；满一批或距上次回执满间隔
    /// 就回（待请求的重同步随这次带出）。
    pub(crate) fn on_applied(&mut self, now: f64) -> Option<StreamAck> {
        self.applied += 1;
        self.last_applied_ms = now;
        let due =
            self.live() && (self.unacked() >= ACK_BATCH || now - self.last_sent_ms >= ACK_GAP_MS);
        due.then(|| self.emit(now))
    }

    /// 尾包该在什么时刻补：有未确认的（且在回执）时是最后一条消息后 [`ACK_TAIL_MS`]，否则 `None`（不用挂尾包计时）。
    pub(crate) fn tail_due(&self) -> Option<f64> {
        (self.live() && self.unacked() > 0).then_some(self.last_applied_ms + ACK_TAIL_MS)
    }

    /// 尾包计时到点：最后一条消息后已满 [`ACK_TAIL_MS`] 且仍有未确认的才回。没到点（计时挂着期间又来了消息）返回 `None`，
    /// 调用方按新的 [`AckPacer::tail_due`] 重挂。
    pub(crate) fn on_tail(&mut self, now: f64) -> Option<StreamAck> {
        let due = self.tail_due().is_some_and(|at| now >= at);
        due.then(|| self.emit(now))
    }

    /// 心跳到点：在回执就回，`received` 没变也回。
    pub(crate) fn on_heartbeat(&mut self, now: f64) -> Option<StreamAck> {
        self.live().then(|| self.emit(now))
    }
}

/// 从 `now` 到 `due` 还要等的毫秒数（向上取整，已过点为 0）——挂尾包计时用。
pub(crate) fn delay_ms(due: f64, now: f64) -> u64 {
    (due - now).max(0.0).ceil() as u64
}

/// `subscribe-state-stream` 回包（JSON 树）里的订阅号：按 JSON 取 `sub`，缺失 / 不是非负整数时为 0（旧宿主、替身宿主）。
/// 不经契约类型的字段：宿主侧给 `StateStreamSubscribed` 加字段前后都能编、语义不变。
pub(crate) fn reply_sub(reply: &Value) -> u64 {
    reply.get("sub").and_then(Value::as_u64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// 照 `bridge.rs` 的接线跑一条时间线：`start_at` 订阅成功，`msgs` 是各条消息处理完的时刻（升序），跑到 `until`。
    /// 尾包计时同接线：没挂着且 `tail_due` 有值时挂一只（到点 = `tail_due`，挂计时按毫秒向上取整），到点先摘再 `on_tail`、
    /// 仍有未确认的再挂；心跳从 `start_at` 起每 [`ACK_HEARTBEAT_MS`] 一次（只在 `live` 时挂）。返回（时刻, 回执）。
    fn run(
        pacer: &mut AckPacer,
        sub: u64,
        start_at: f64,
        msgs: &[f64],
        until: f64,
    ) -> Vec<(f64, StreamAck)> {
        run_with(pacer, sub, start_at, msgs, &[], until)
    }

    /// 同 [`run`]，`bad` 里的时刻是坏帧（同接线：坏帧先 `note_bad_frame`、其余先 `note_decoded`，再 `on_applied`）。
    fn run_with(
        pacer: &mut AckPacer,
        sub: u64,
        start_at: f64,
        msgs: &[f64],
        bad: &[f64],
        until: f64,
    ) -> Vec<(f64, StreamAck)> {
        let apply = |p: &mut AckPacer, t: f64| {
            if bad.contains(&t) {
                p.note_bad_frame();
            } else {
                p.note_decoded();
            }
            p.on_applied(t)
        };
        fn rearm(p: &AckPacer, tail: &mut Option<f64>, now: f64) {
            if tail.is_none() {
                *tail = p.tail_due().map(|due| now + delay_ms(due, now) as f64);
            }
        }
        let mut out = Vec::new();
        let mut tail: Option<f64> = None;
        let mut pending = msgs.iter().copied().filter(|&t| t < start_at).count();
        // 回包前到的消息：照计，不回
        for &t in &msgs[..pending] {
            assert_eq!(apply(pacer, t), None, "订阅回包前不回执");
        }
        out.extend(pacer.start(sub, start_at).map(|a| (start_at, a)));
        let beating = pacer.live();
        rearm(pacer, &mut tail, start_at);
        let mut beat = start_at + ACK_HEARTBEAT_MS as f64;
        loop {
            let next_msg = msgs.get(pending).copied();
            let next_beat = beating.then_some(beat);
            let next = [next_msg, tail, next_beat]
                .into_iter()
                .flatten()
                .fold(f64::INFINITY, f64::min);
            if next > until {
                return out;
            }
            if next_msg == Some(next) {
                pending += 1;
                out.extend(apply(pacer, next).map(|a| (next, a)));
                rearm(pacer, &mut tail, next);
            } else if tail == Some(next) {
                tail = None;
                out.extend(pacer.on_tail(next).map(|a| (next, a)));
                rearm(pacer, &mut tail, next);
            } else {
                beat += ACK_HEARTBEAT_MS as f64;
                out.extend(pacer.on_heartbeat(next).map(|a| (next, a)));
            }
        }
    }

    fn ack(sub: u64, received: u64) -> StreamAck {
        StreamAck {
            sub,
            received,
            resync: false,
        }
    }

    /// 带 `resync: true` 的回执
    fn rack(sub: u64, received: u64) -> StreamAck {
        StreamAck {
            resync: true,
            ..ack(sub, received)
        }
    }

    /// 时间线里带 `resync` 的回执时刻
    fn resync_times(sent: &[(f64, StreamAck)]) -> Vec<f64> {
        sent.iter()
            .filter(|(_, a)| a.resync)
            .map(|&(t, _)| t)
            .collect()
    }

    /// 40 条在 100 ms 内连到（每 2 ms 一条）：第 16、32 条处各立即回一次（不等 250 ms），其余攒着；尾包在最后一条后
    /// 250 ms 补回终值。（时刻取整毫秒，同 `Date.now()`。）
    #[test]
    fn burst_acks_every_batch_then_tail_with_final_count() {
        let msgs: Vec<f64> = (1..=40_i32).map(|i| 1000.0 + f64::from(i) * 2.0).collect();
        let mut p = AckPacer::default();
        let sent = run(&mut p, 7, 1000.0, &msgs, 1600.0);
        assert_eq!(
            sent,
            vec![
                (msgs[15], ack(7, 16)),
                (msgs[31], ack(7, 32)),
                (msgs[39] + ACK_TAIL_MS, ack(7, 40)),
            ]
        );
    }

    /// 稀疏消息：只有距上次回执满 250 ms 的那条处理完时才回，两次回执之间不少于 250 ms，最后一条由尾包补。
    #[test]
    fn sparse_messages_ack_at_most_every_gap() {
        // 每 100 ms 一条：第 3、6 条处回（距上次 300 ms），第 7 条由尾包在 700 + 250 ms 补
        let msgs: Vec<f64> = (1..=7_i32).map(|i| f64::from(i) * 100.0).collect();
        let mut p = AckPacer::default();
        let sent = run(&mut p, 1, 0.0, &msgs, 999.0);
        assert_eq!(
            sent,
            vec![(300.0, ack(1, 3)), (600.0, ack(1, 6)), (950.0, ack(1, 7))]
        );
        for pair in sent.windows(2) {
            assert!(pair[1].0 - pair[0].0 >= ACK_GAP_MS, "{pair:?}");
        }
        // 每 260 ms 一条：条条都回
        let mut p = AckPacer::default();
        let sent = run(&mut p, 1, 0.0, &[260.0, 520.0, 780.0], 999.0);
        assert_eq!(
            sent,
            vec![(260.0, ack(1, 1)), (520.0, ack(1, 2)), (780.0, ack(1, 3))]
        );
    }

    /// 尾包：最后一条后不满 250 ms 不补，满了补一次、`received` 是终值；确认完不再补。
    #[test]
    fn tail_waits_full_gap_after_last_message() {
        let mut p = AckPacer::default();
        assert_eq!(p.start(3, 0.0), None);
        for t in [10.0, 20.0, 30.0, 40.0, 50.0] {
            assert_eq!(p.on_applied(t), None);
        }
        assert_eq!(p.tail_due(), Some(50.0 + ACK_TAIL_MS));
        assert_eq!(p.on_tail(299.0), None, "最后一条后 249 ms");
        assert_eq!(p.on_tail(300.0), Some(ack(3, 5)));
        assert_eq!(p.tail_due(), None, "已全部确认");
        assert_eq!(p.on_tail(1000.0), None);
        // 计时挂着期间又来了消息：按新的最后一条推迟
        assert_eq!(p.on_applied(400.0), None);
        assert_eq!(p.on_applied(500.0), None);
        assert_eq!(
            p.on_tail(650.0),
            None,
            "首条后 250 ms，但最后一条后才 150 ms"
        );
        assert_eq!(p.tail_due(), Some(750.0));
        assert_eq!(p.on_tail(750.0), Some(ack(3, 7)));
        assert_eq!(delay_ms(750.0, 649.5), 101);
        assert_eq!(delay_ms(750.0, 800.0), 0);
    }

    /// 心跳：订阅成功后每 1 s 回一次，没有新消息（`received` 不变）也回。
    #[test]
    fn heartbeat_every_second_even_without_progress() {
        let mut p = AckPacer::default();
        let sent = run(&mut p, 9, 0.0, &[], 3500.0);
        assert_eq!(
            sent,
            vec![
                (1000.0, ack(9, 0)),
                (2000.0, ack(9, 0)),
                (3000.0, ack(9, 0))
            ]
        );
        // 有消息时心跳带当前计数
        let mut p = AckPacer::default();
        let sent = run(&mut p, 9, 0.0, &[100.0, 150.0], 1000.0);
        assert_eq!(
            sent,
            vec![(400.0, ack(9, 2)), (1000.0, ack(9, 2))],
            "尾包 + 心跳"
        );
    }

    /// 重新订阅：旧状态机停掉后任何时刻都不回（旧订阅号不再出现）；新订阅从 0 计数、用新订阅号。
    #[test]
    fn resubscribe_counts_from_zero_and_old_sub_goes_silent() {
        let mut old = AckPacer::default();
        assert_eq!(old.start(1, 0.0), None);
        for i in 1..=20_i32 {
            let _sent = old.on_applied(f64::from(i));
        }
        old.stop();
        assert!(!old.live());
        assert_eq!(old.on_applied(5000.0), None);
        assert_eq!(old.tail_due(), None);
        assert_eq!(old.on_tail(9000.0), None);
        assert_eq!(old.on_heartbeat(9000.0), None);
        assert_eq!(old.start(1, 9000.0), None, "停了不再起来");
        assert!(!old.live());

        let mut new = AckPacer::default();
        let sent = run(&mut new, 2, 10_000.0, &[10_100.0], 11_000.0);
        assert_eq!(sent, vec![(10_350.0, ack(2, 1)), (11_000.0, ack(2, 1))]);
    }

    /// 订阅号 0（宿主不支持 / 替身）：照计数，但什么时候都不回，也不挂计时。
    #[test]
    fn sub_zero_never_acks() {
        let msgs: Vec<f64> = (1..=40_i32).map(f64::from).collect();
        let mut p = AckPacer::default();
        assert!(run(&mut p, 0, 0.0, &msgs, 5000.0).is_empty());
        assert!(!p.live());
        assert_eq!(p.tail_due(), None);
        assert_eq!(p.on_heartbeat(6000.0), None);
        assert_eq!(p.start(5, 6000.0), None, "订阅号只认第一次");
        assert!(!p.live());
    }

    /// 回包前到的消息照计：攒满一批的 `start` 时立即回；不满一批的由尾包补（最后一条早已过 250 ms 时尽快补）。
    #[test]
    fn messages_before_reply_are_counted() {
        let early: Vec<f64> = (1..=17_i32).map(f64::from).collect();
        let mut p = AckPacer::default();
        let sent = run(&mut p, 4, 100.0, &early, 100.0);
        assert_eq!(sent, vec![(100.0, ack(4, 17))]);

        let mut p = AckPacer::default();
        let sent = run(&mut p, 4, 500.0, &[1.0, 2.0, 3.0], 600.0);
        assert_eq!(
            sent,
            vec![(500.0, ack(4, 3))],
            "尾包早已到点：start 时挂 0 ms 计时"
        );
        // 回包后第一条：距订阅成功不满 250 ms 不回
        let mut p = AckPacer::default();
        assert_eq!(p.start(4, 0.0), None);
        assert_eq!(p.on_applied(249.0), None);
        assert_eq!(p.on_applied(250.0), Some(ack(4, 2)));
    }

    /// ① 坏帧后下一次发出的回执带 `resync`，随后的不带：坏帧这条距上次回执满 250 ms 就当场带出；不满的由尾包带出（≤ 1 s）。
    #[test]
    fn bad_frame_flags_next_ack_only_a08r2() {
        let mut p = AckPacer::default();
        let sent = run_with(&mut p, 5, 0.0, &[300.0, 400.0], &[300.0], 1500.0);
        assert_eq!(
            sent,
            vec![(300.0, rack(5, 1)), (650.0, ack(5, 2)), (1000.0, ack(5, 2))]
        );
        // 坏帧这条不在节流点：不单独发，由尾包在最后一条后 250 ms 带出
        let mut p = AckPacer::default();
        let sent = run_with(&mut p, 5, 0.0, &[100.0, 200.0], &[200.0], 2500.0);
        assert_eq!(
            sent,
            vec![
                (450.0, rack(5, 2)),
                (1000.0, ack(5, 2)),
                (2000.0, ack(5, 2))
            ]
        );
    }

    /// ② 2 s 内两次坏帧只请求一次：请求发出前的合并成一次；请求发出后 2 s 内又丢的，等满 2 s 由下一次回执带出（不丢）。
    #[test]
    fn bad_frames_within_two_seconds_request_once_a08r2() {
        let mut p = AckPacer::default();
        let sent = run_with(&mut p, 5, 0.0, &[100.0, 150.0], &[100.0, 150.0], 1500.0);
        assert_eq!(sent, vec![(400.0, rack(5, 2)), (1000.0, ack(5, 2))]);

        let mut p = AckPacer::default();
        let sent = run_with(&mut p, 5, 0.0, &[300.0, 1500.0], &[300.0, 1500.0], 4500.0);
        assert_eq!(
            sent,
            vec![
                (300.0, rack(5, 1)),
                (1000.0, ack(5, 1)),
                (1500.0, ack(5, 2)),
                (2000.0, ack(5, 2)),
                (3000.0, rack(5, 2)),
                (4000.0, ack(5, 2)),
            ],
            "1500 的坏帧距上次请求不满 2 s：1500 / 2000 的回执不带，满 2 s 后第一次回执（3000 心跳）带"
        );
        for pair in resync_times(&sent).windows(2) {
            assert!(pair[1] - pair[0] >= RESYNC_GAP_MS, "{pair:?}");
        }
    }

    /// 每 500 ms 一条坏帧（300、800、…、19 800），`good` 里的时刻插一条解码成功的帧。
    fn bad_stream_with(good: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let bad: Vec<f64> = (0..40_i32).map(|i| 300.0 + f64::from(i) * 500.0).collect();
        let mut msgs: Vec<f64> = bad.iter().chain(good).copied().collect();
        msgs.sort_by(f64::total_cmp);
        (msgs, bad)
    }

    /// ③ 连续 3 次请求期间没有一帧解码成功：第 4 次起间隔退避到 ≥ 10 s。
    #[test]
    fn three_resyncs_without_decode_back_off_to_ten_seconds_a08r2() {
        let (msgs, bad) = bad_stream_with(&[]);
        let mut p = AckPacer::default();
        let sent = run_with(&mut p, 5, 0.0, &msgs, &bad, 20_000.0);
        assert_eq!(resync_times(&sent), vec![300.0, 2300.0, 4300.0, 14_300.0]);
    }

    /// ④ 任意一帧解码成功后连续计数归零：退避解除，间隔回到 2 s（下限仍按上次请求算）。
    #[test]
    fn decoded_frame_resets_streak_a08r2() {
        let (msgs, bad) = bad_stream_with(&[5100.0]);
        let mut p = AckPacer::default();
        let sent = run_with(&mut p, 5, 0.0, &msgs, &bad, 20_000.0);
        assert_eq!(
            resync_times(&sent),
            vec![300.0, 2300.0, 4300.0, 6300.0, 8300.0, 10_300.0],
            "5100 解码成功：第 4 次在上次后 2 s，再连 3 次后又退避（下一次 ≥ 20 300）"
        );
    }

    /// ⑤ 重新订阅清空待请求：旧订阅停掉后丢过的坏帧不再请求（也不再记），新订阅从干净状态起；新订阅回包前就丢的坏帧
    /// 属于新订阅，首次回执带出。
    #[test]
    fn resubscribe_clears_pending_resync_a08r2() {
        let mut old = AckPacer::default();
        assert_eq!(old.start(1, 0.0), None);
        old.note_bad_frame();
        assert_eq!(old.on_applied(100.0), None, "不满 250 ms，待尾包带出");
        old.stop();
        old.note_bad_frame();
        assert_eq!(old.on_applied(5000.0), None);
        assert_eq!(old.on_tail(9000.0), None);
        assert_eq!(old.on_heartbeat(9000.0), None);
        assert!(!old.resync_pending, "停掉即作废");

        let mut new = AckPacer::default();
        let sent = run(&mut new, 2, 10_000.0, &[10_100.0], 11_000.0);
        assert_eq!(sent, vec![(10_350.0, ack(2, 1)), (11_000.0, ack(2, 1))]);

        let mut new = AckPacer::default();
        let sent = run_with(&mut new, 2, 500.0, &[100.0], &[100.0], 1600.0);
        assert_eq!(sent, vec![(500.0, rack(2, 1)), (1500.0, ack(2, 1))]);
    }

    /// ⑥ 订阅号 0（宿主不支持 / 替身）：坏帧什么都不发，回包前丢的也随 `start(0)` 作废。
    #[test]
    fn sub_zero_bad_frames_send_nothing_a08r2() {
        let msgs: Vec<f64> = (1..=40_i32).map(|i| f64::from(i) * 100.0).collect();
        let bad: Vec<f64> = msgs.iter().copied().step_by(2).collect();
        let mut p = AckPacer::default();
        assert!(run_with(&mut p, 0, 0.0, &msgs, &bad, 10_000.0).is_empty());

        let mut p = AckPacer::default();
        p.note_bad_frame();
        assert_eq!(p.on_applied(1.0), None);
        assert_eq!(p.start(0, 500.0), None);
        assert!(!p.resync_pending);
        p.note_bad_frame();
        assert!(!p.resync_pending, "订阅号 0 后不记");
        assert_eq!(p.on_applied(1000.0), None);
        assert_eq!(p.on_tail(2000.0), None);
        assert_eq!(p.on_heartbeat(2000.0), None);
    }

    /// 订阅号按 JSON 取：有就用，缺失 / 非数 / 负数 / 小数都当 0。
    #[test]
    fn reply_sub_reads_json_and_defaults_to_zero() {
        assert_eq!(reply_sub(&json!({"ok": true, "format": 1, "sub": 42})), 42);
        assert_eq!(reply_sub(&json!({"ok": true, "format": 1})), 0);
        assert_eq!(reply_sub(&json!({"ok": true, "format": 1, "sub": null})), 0);
        assert_eq!(reply_sub(&json!({"ok": true, "format": 1, "sub": "3"})), 0);
        assert_eq!(reply_sub(&json!({"ok": true, "format": 1, "sub": -1})), 0);
        assert_eq!(reply_sub(&json!({"ok": true, "format": 1, "sub": 1.5})), 0);
        assert_eq!(reply_sub(&json!(null)), 0);
    }
}
