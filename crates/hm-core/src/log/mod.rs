//! 日志解析：Power.log / Decks.log / Arena.log / LoadingScreen.log 与 tail 纯算法。
//!
//! # 接口与回归边界
//!
//! - **事件出口**：[`power::PowerLogParser::handle_line_into`](crate::log::power::PowerLogParser::handle_line_into) 把一行产生的事件依序追加到
//!   调用方的 `Vec<PowerEvent>`。解析器不在派发中调用 tracker；消费者随后处理这些事件。
//!   [`power::PowerLogParser::parse_error_report`](crate::log::power::PowerLogParser::parse_error_report) 记录无法识别的日志行。
//! - **IO 分离**：[`tail`](crate::log::tail) 接受字节或 `Read + Seek` 输入；轮询、目录扫描与文件句柄生命周期
//!   由宿主负责。
//! - **时间帧**：缺省偏移为 UTC；宿主可注入 [`time::LocalOffset`](crate::log::time::LocalOffset)。日志中的本地时刻与
//!   epoch 锚点先在同一墙钟帧内拼接，再换回 epoch，具体约束见 [`time`](crate::log::time)。
//! - **整数标签**：常规标签经有界十进制前缀解析后取 `i64`，缺失或解析失败时按调用处
//!   约定取零或缺值；严格数值路径单独拒绝不完整整数，不混用两种口径。
//! - **行解析**：时间段与标签正则显式限定所需 ASCII 字符类；[`time::split_log_line`](crate::log::time::split_log_line)
//!   先消费时间段后的分隔空白，再拒绝剩余正文中的四种行终止符。分隔空白中的字符
//!   不等同于正文中的字符。
//! - **回归覆盖**：`crates/hm-golden/tests/power_events.rs` 对已有夹具逐事件核对形状与顺序；
//!   手写解析器另与局部正则参考实现对拍。它们覆盖固定输入，不能推出所有日志行为等价。

pub mod arena;
pub mod decks;
pub mod loading;
pub mod power;
pub mod tail;
pub mod time;
