//! 回放驱动（`?frames=N`，批 4「帧应用 p95 ≤ 2 ms ⚑」与每帧 DOM 变更数的实测入口）：复用 `perf::start` 的计时与
//! `#hm-perf` 打点，`apply` 把下一条回放帧写进 `ctx.state`（不经合帧器：[`Cursor`] 在计时窗口外累积出整帧）。
//!
//! 回放帧来源依次是：
//! 1. `fixtures/overlay-replay.ndjson`（w4-d2 产出，已按宿主装饰；NDJSON 一行一帧，W8 起由单行 JSON 数组拆行而来，
//!    每行就是原数组元素的 `JSON.stringify` 文本、帧序与帧内键序都不变——键序是生成器的 serde 字段序 / IndexMap
//!    插入序，带语义，不能按字母重排。第 0 行是完整 AppState 帧，其余每行只带相对上一帧变了的顶层键，[`Cursor`]
//!    按顶层键覆盖累积成整帧，循环回第 0 帧时重置。不能改喂 `state::FrameMerger`：合帧器只沿用 7 个低频分片键，热键
//!    缺了不沿用上一帧——w4-d2 报告 §3.4）；
//! 2. 没有 / 读不出 / 没有帧时拿样例快照 `samples/appstate.sample.json` 做两帧交替（改 `game.turn` 与第一张牌的
//!    `remaining`），至少有一行文本与一个计数器在变。
//!
//! 帧号 `seq` 每帧递增（下游按帧到达做事的 Memo / Effect 照常触发）。模式（`?mode=`）：`fine`（缺省）在计时窗口外
//! 解好下一帧、窗口内只写信号；`json` 在窗口内从 JSON 文本解码（`&Value` 后端，与宿主帧同一条路）；`rebuild` 对正式实现
//! 没有意义（没有整表重建的路径），按 `fine` 跑。`frames=0` 时不建 `#hm-perf`（静态页 DOM 与 TS 构建逐节点对拍）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use leptos::prelude::Set;
use serde_json::{Map, Value};

use super::frame::OverlayState;
use crate::boot::{Mode, Params, Ready};
use crate::bridge;
use crate::perf::{self, FrameHooks};
use crate::state::{decode_frame, FrameSignal};

const REPLAY_URL: &str = "./fixtures/overlay-replay.ndjson";
const SAMPLE_URL: &str = "./samples/appstate.sample.json";

/// 回放帧文件（NDJSON）→ 帧序列：每个非空行必须是一个 JSON 对象（有一行不是的整份不用），至少一帧。空白行跳过，
/// `\r\n` 行尾与末行缺换行照读。旧的单行数组格式不再认（整行是数组不是对象），落到样例快照。
pub(crate) fn replay_frames(text: &str) -> Option<Vec<Value>> {
    let frames = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| match serde_json::from_str::<Value>(line).ok()? {
            frame @ Value::Object(_) => Some(frame),
            _ => None,
        })
        .collect::<Option<Vec<Value>>>()?;
    (!frames.is_empty()).then_some(frames)
}

/// 样例快照 → 两帧交替：第二帧 `game.turn + 1`、第一张牌的 `remaining` 少一张（已为 0 时多一张）。
pub(crate) fn sample_pair(sample: Value) -> Vec<Value> {
    let mut second = sample.clone();
    if let Some(turn) = second.pointer_mut("/game/turn") {
        *turn = Value::from(turn.as_i64().unwrap_or(0) + 1);
    }
    if let Some(remaining) = second.pointer_mut("/deck/cards/0/remaining") {
        let n = remaining.as_i64().unwrap_or(0);
        *remaining = Value::from(if n > 0 { n - 1 } else { n + 1 });
    }
    vec![sample, second]
}

/// 帧序列的游标：按序循环，`seq` 从第一帧的 `seq` 起每帧 +1。第 0 项是完整帧、其余是部分帧（只带变了的顶层键），
/// 逐帧按顶层键覆盖累积出整帧（全是完整帧时累积结果就是该帧本身）。
#[derive(Debug, Default)]
pub(crate) struct Cursor {
    frames: Vec<Value>,
    next: usize,
    seq: i64,
    /// 累积出的整帧
    acc: Map<String, Value>,
}

impl Cursor {
    pub(crate) fn new(frames: Vec<Value>) -> Self {
        let seq = frames
            .first()
            .and_then(|f| f.get("seq"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        Self {
            frames,
            next: 0,
            seq,
            acc: Map::new(),
        }
    }

    /// 下一帧（累积后的整帧，`seq` 已改写成递增的帧号）；空序列时 `None`。整帧克隆发生在 `prepare`（计时窗口外）。
    pub(crate) fn advance(&mut self) -> Option<Value> {
        let n = self.frames.len();
        let i = self.next % n.max(1);
        let Value::Object(part) = self.frames.get(i)? else {
            return None;
        };
        if i == 0 {
            // 循环回第 0 项（完整帧）：重置累积
            self.acc.clear();
        }
        for (k, v) in part {
            self.acc.insert(k.clone(), v.clone());
        }
        self.next = (i + 1) % n;
        self.seq += 1;
        self.acc.insert("seq".to_owned(), Value::from(self.seq));
        Some(Value::Object(self.acc.clone()))
    }
}

/// 计时窗口外备好的下一帧。
enum Prepared {
    None,
    Decoded(Arc<OverlayState>),
    Text(String),
}

struct Replay {
    cursor: Cursor,
    mode: Mode,
    next: Prepared,
}

impl Replay {
    fn prepare(&mut self) {
        let Some(frame) = self.cursor.advance() else {
            self.next = Prepared::None;
            return;
        };
        self.next = match self.mode {
            Mode::Json => Prepared::Text(frame.to_string()),
            Mode::Fine | Mode::Rebuild => match decode_frame::<OverlayState>(&frame) {
                Ok(state) => Prepared::Decoded(Arc::new(state)),
                Err(err) => {
                    leptos::logging::warn!("[hm-ui] 回放帧不符合契约：{err}");
                    Prepared::None
                }
            },
        };
    }

    fn take(&mut self) -> Option<Arc<OverlayState>> {
        match std::mem::replace(&mut self.next, Prepared::None) {
            Prepared::None => None,
            Prepared::Decoded(state) => Some(state),
            Prepared::Text(text) => serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| decode_frame::<OverlayState>(&v).ok())
                .map(Arc::new),
        }
    }
}

async fn load_frames() -> Option<Vec<Value>> {
    if let Ok(text) = bridge::fetch_text_async(REPLAY_URL).await {
        if let Some(frames) = replay_frames(&text) {
            return Some(frames);
        }
        // 读到了却解不出（比如还是旧的单行数组、或被 SPA 回退成了 HTML）：照旧落样例快照，但留一条告警，
        // 免得量到的是样例两帧交替还当成回放帧（`hm-browser measure` 把 console warning 列进场景的 errors）
        leptos::logging::warn!(
            "[hm-ui] {REPLAY_URL} 不是 NDJSON 回放帧（一行一个 JSON 对象），改用样例快照两帧交替"
        );
    }
    let text = bridge::fetch_text_async(SAMPLE_URL).await.ok()?;
    let sample = serde_json::from_str::<Value>(&text).ok()?;
    sample.is_object().then(|| sample_pair(sample))
}

/// `?frames=N`（N > 0）时启动回放驱动：先读回放帧，读到了再交给 `perf::start`（就绪闸门照旧等样式表 / 图标 / 首帧）。
pub(crate) fn start(params: &Params, ready: Rc<Ready>, state: FrameSignal<OverlayState>) {
    if params.frames == 0 {
        return;
    }
    let params = params.clone();
    leptos::task::spawn_local(async move {
        let Some(frames) = load_frames().await else {
            leptos::logging::warn!(
                "[hm-ui] 没有可回放的帧（{REPLAY_URL} / {SAMPLE_URL}），帧驱动不启动"
            );
            return;
        };
        let replay = Rc::new(RefCell::new(Replay {
            cursor: Cursor::new(frames),
            mode: params.mode,
            next: Prepared::None,
        }));
        let prepare: Box<dyn FnMut()> = {
            let replay = Rc::clone(&replay);
            Box::new(move || replay.borrow_mut().prepare())
        };
        let apply: Box<dyn FnMut()> = Box::new(move || {
            let next = replay.borrow_mut().take();
            if let Some(next) = next {
                state.set(Some(next));
            }
        });
        perf::start(&params, ready, FrameHooks { prepare, apply });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    const SAMPLE: &str = include_str!("../../../hm-core/tests/fixtures/appstate.sample.json");

    /// NDJSON：一行一帧、每行是对象，至少一帧；有一行坏的整份不用。
    #[test]
    fn replay_file_is_ndjson_one_object_frame_per_line() {
        assert_eq!(replay_frames(""), None);
        assert_eq!(replay_frames("\n \n"), None);
        assert_eq!(replay_frames("[]"), None);
        assert_eq!(replay_frames("1\n2\n"), None);
        assert_eq!(replay_frames("not json"), None);
        assert_eq!(
            replay_frames("{\"seq\":1}\nnot json\n"),
            None,
            "有一行坏的整份不用"
        );
        assert_eq!(
            replay_frames("{\"seq\":1,\n\"a\":2}\n"),
            None,
            "一帧不许跨行"
        );
        assert_eq!(
            replay_frames(r#"[{"seq":1},{"seq":2}]"#),
            None,
            "旧的单行数组格式不再认"
        );
        assert_eq!(
            replay_frames("{\"seq\":1}\n{\"seq\":2}\n").map(|f| f.len()),
            Some(2)
        );
        assert_eq!(
            replay_frames("{\"seq\":1}\r\n\r\n{\"seq\":2,\"b\":1,\"a\":0}"),
            Some(vec![json!({"seq": 1}), json!({"seq": 2, "b": 1, "a": 0})]),
            "\\r\\n 行尾、空白行、末行缺换行照读"
        );
    }

    /// 样例两帧交替：第二帧回合 +1、第一张牌少一张，两帧都解得进投影。
    #[test]
    fn sample_pair_changes_turn_and_first_card() {
        let sample: Value = serde_json::from_str(SAMPLE).expect("样例");
        let pair = sample_pair(sample.clone());
        assert_eq!(pair.len(), 2);
        assert_eq!(pair[0], sample);
        let t0 = sample["game"]["turn"].as_i64().expect("回合");
        assert_eq!(pair[1]["game"]["turn"], json!(t0 + 1));
        let r0 = sample["deck"]["cards"][0]["remaining"]
            .as_i64()
            .expect("剩余");
        let r1 = pair[1]["deck"]["cards"][0]["remaining"]
            .as_i64()
            .expect("剩余");
        assert_ne!(r0, r1);
        for f in &pair {
            OverlayState::deserialize(f).expect("回放帧合契约");
        }
    }

    #[test]
    fn cursor_cycles_and_renumbers_seq() {
        let mut c = Cursor::new(vec![json!({"seq": 10, "a": 1}), json!({"seq": 3, "a": 2})]);
        let f1 = c.advance().expect("帧");
        let f2 = c.advance().expect("帧");
        let f3 = c.advance().expect("帧");
        assert_eq!((f1["seq"].clone(), f1["a"].clone()), (json!(11), json!(1)));
        assert_eq!((f2["seq"].clone(), f2["a"].clone()), (json!(12), json!(2)));
        assert_eq!((f3["seq"].clone(), f3["a"].clone()), (json!(13), json!(1)));
        assert!(Cursor::new(Vec::new()).advance().is_none());
    }

    /// 部分帧（w4-d2 回放格式）：按顶层键覆盖累积，循环回第 0 项时重置。
    #[test]
    fn cursor_accumulates_partial_frames_and_resets_on_wrap() {
        let mut c = Cursor::new(vec![
            json!({"seq": 1, "a": 1, "b": 1}),
            json!({"b": 2}),
            json!({"a": null}),
        ]);
        assert_eq!(c.advance(), Some(json!({"seq": 2, "a": 1, "b": 1})));
        assert_eq!(c.advance(), Some(json!({"seq": 3, "a": 1, "b": 2})));
        assert_eq!(c.advance(), Some(json!({"seq": 4, "a": null, "b": 2})));
        assert_eq!(
            c.advance(),
            Some(json!({"seq": 5, "a": 1, "b": 1})),
            "循环回完整帧"
        );
    }

    /// 仓库里的回放帧（w4-d2，首帧完整 + 部分帧）：累积后每一帧都解得进投影——否则 perf 量到的是解码失败后的空转。
    /// 文件形态（W8）：一行一帧、没有空行、以换行结尾（重生成时 diff 按帧逐行可审）。
    #[test]
    fn repo_replay_fixture_accumulates_into_decodable_frames() {
        const FIXTURE: &str = include_str!("../../fixtures/overlay-replay.ndjson");
        let frames = replay_frames(FIXTURE).expect("回放帧文件");
        let n = frames.len();
        assert_eq!(n, FIXTURE.lines().count(), "一行一帧，不该有空行");
        assert!(
            FIXTURE.ends_with('\n') && !FIXTURE.contains('\r'),
            "LF 行尾、末行带换行"
        );
        let mut c = Cursor::new(frames);
        for i in 0..=n {
            let frame = c.advance().expect("帧");
            if let Err(err) = OverlayState::deserialize(&frame) {
                panic!("第 {i} 帧累积后解不进投影：{err}");
            }
        }
    }
}
