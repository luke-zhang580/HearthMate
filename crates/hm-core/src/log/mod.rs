//! 日志解析：Power.log / Decks.log / Arena.log / LoadingScreen.log 与 tail 纯算法。
//!
//! 本模块是 TS 侧 `src/main/hs/**` 的逐函数机械翻译。W1-parser 交付。
//!
//! # 与 TS 的对应表
//!
//! | Rust | TS | 说明 |
//! | --- | --- | --- |
//! | [`time`] | `hs/logTime.ts` | `RE_LOG_LINE`、日内毫秒 / ticks、锚定折叠、[`time::LogDayCursor`] |
//! | [`power`] | `hs/powerLog.ts` | [`power::PowerLogParser`]：实体 Map + 标签状态机 → [`crate::events::PowerEvent`] |
//! | [`decks`] | `hs/decksLog.ts` | [`decks::DecksLogParser`]：排队 / 编辑 / 收藏列表三类卡组块 |
//! | [`arena`] | `hs/arenaLog.ts` | [`arena::ArenaLogParser`]：轮抽事件 + 多日前向推进的时间锚 |
//! | [`loading`] | `hs/loadingScreen.ts` | [`loading::LoadingScreenParser`]：`currMode` 场景跟踪 |
//! | [`tail`] | `hs/logWatcher.ts`（纯算法部分） | 跨文件按日志时间归并、反扫 / 正扫标记、分块计划、BOM / CRLF / 超长行 |
//! | [`config`] | `hs/logConfig.ts`（纯函数部分） | `log.config` 最小行内编辑（保留未知 section） |
//!
//! # 取舍
//!
//! - **事件出口**：TS 的 `PowerLogParser.onEvent` 是回调，Rust 改成
//!   [`power::PowerLogParser::handle_line`] 返回 `Vec<PowerEvent>`。
//!   理由：回调要么是 `Box<dyn FnMut>`（每次派发一次动态分发，且与 `&mut self`
//!   同时可变借用解析器内部状态，需要把整棵状态机拆成 `RefCell`），要么是泛型参数
//!   （`PowerLogParser<S>` 会污染 tracker / hm-app 的全部签名）。返回向量没有这两笔开销，
//!   且同一行内的事件顺序（TS 靠同步回调保证）天然由 `Vec` 保序。
//!   下游需要流式时自行 `for ev in parser.handle_line(line)`。
//! - **派发隔离**：TS 的 `dispatch()` 为每个事件包 `try/catch`（`dispatchErrorCount`），
//!   是因为下游消费者（tracker）在回调里抛错会中断整行派发。Rust 没有回调，
//!   下游异常不可能回流进解析器，该计数器保留但恒为 0，见
//!   [`power::PowerLogParser::parse_error_report`]。
//! - **IO 分离**：[`tail`] 全部以 `&[u8]` 或 `impl Read + Seek` 为入参，无 `std::fs` 依赖；
//!   轮询、目录扫描、fd 生命周期留在 `hm-app::watcher`（规格 §3）。
//!
//! # 已知语义差异
//!
//! 1. **时区**：`hs/logTime` 与 `hs/arenaLog` 的折日用 `new Date(y, m, d)`（本地时区），
//!    `hm-core` 不引日历 crate，一律按 UTC 折日。金标导出进程钉死 `TZ=UTC`，对拍一致；
//!    真机本地时区口径由 `hm-app` 在传入锚点前并入偏移量（波次 2 接线）。见 [`time`] 头注释。
//! 2. **`parseInt` 的 NaN**：TS 里 `parseInt(tags.get('CONTROLLER') ?? '0', 10)` 在标签值非数字时
//!    得到 `NaN`，序列化成 JSON 的 `null`；Rust 的 `i64` 表达不了 NaN，统一落 `0`。
//!    只有畸形日志才触发，金标 421 例无一命中。
//! 3. **正则字符类**：JS 的 `\d` `\w` `\b` 是 ASCII 语义，Rust `regex` 默认按 Unicode 解释；
//!    JS 的 `.` 还排除 `\r`，Rust 的只排除 `\n`。两者都已逐条改写（显式 ASCII 类、
//!    `(?-u:\b)`、[`time::JS_DOT`]），**行为无差异**——`.` 那一条是金标 421 例里唯一
//!    照得出来的（`powerLogRealFormat` 用例专门验「CRLF 没剥干净的行必须整条丢掉」）。
//! 4. 除以上三条外，**无**其它已知差异：事件形状、发出时机与顺序逐行对照 TS 翻译，
//!    由 `crates/hm-golden/tests/power_events.rs` 的 421 例逐事件对拍锁住（421/421）。

pub mod arena;
pub mod config;
pub mod decks;
pub mod loading;
pub mod power;
pub mod tail;
pub mod time;
