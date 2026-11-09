//! # hm-core
//!
//! HearthMate 的追踪与规则计算层，不依赖 Tauri 或网络；规则文件读取是文件 IO 入口。
//! 输入为日志文本与 [`CardsDb`] 查询，输出为解析事件、追踪状态和视图模型。
//! 渲染契约定义在 `hm-contract`；[`types`] 与 [`game_type`] 目前仍提供重导出。
//!
//! - [`log`] 解析各类游戏日志，向 [`tracker`] 与 [`bg`] 提供观测。
//! - [`cards_db`] 描述卡库查询，生产实现位于 `hm-data`；[`collate`] 规定卡名与键的定序。
//! - [`rules`] 解释规则表与过滤条件，供追踪与查询使用。
//! - [`deckstring`]、[`markers`]、[`counters`] 与 [`card_id`] 提供编解码、标记、计数和标识处理。
//! - [`overlay_vm`]、[`overlay_stage`]、[`opp_panel`] 与 [`deck_panel`] 生成悬浮层显示所需的纯投影。
//!
//! IPC 字段按契约类型上的序列化属性输出；需要稳定键序的映射使用 `IndexMap`。
//! 可空字段与可缺省字段由各字段属性分别约定，不将所有 `Option` 一概省略。

#![deny(unsafe_code)]
#![deny(missing_debug_implementations)]

/// 卡牌机制标记与「可能牌池」裁剪。
pub mod markers;

/// cardId 归一化。
pub mod card_id;

/// 酒馆战棋追踪（**不含**战斗模拟，用户已定案不移植）。
pub mod bg;

/// 卡库查询接口：`hm-core` 对卡库的唯一需求面。
pub mod cards_db;

/// 定序器：卡名按 ICU `zh-Hans-CN` 拼音，键按码点。
pub mod collate;

/// 共享计数器定义与三态可见性。
pub mod counters;

/// 卡组码编解码。
pub mod deckstring;

/// `PowerEvent` 等解析器出口事件。
pub mod events;

/// 日志行解析、时间换算与追加读取算法。
pub mod log;

/// 规则表、过滤条件、奥秘与候选池查询。
pub mod rules;

/// 对局状态机与视图模型组装。
pub mod tracker;

/// 渲染契约：定义在 [`hm_contract::types`]（纯类型 crate），
/// 这里全量重导出，`hm_core::types::X` 旧路径照旧可用。
pub mod types {
    pub use hm_contract::types::*;
}

/// IPC 返回形状的宿主侧派生构造；形状本身在 [`hm_contract::ipc`]。
pub mod ipc;

/// 战绩、对阵矩阵与云统计共用的纯统计计算。
pub mod match_stats;

/// 跨 crate 共用的小纯函数（SHA-256、公历换算）。
pub mod util;

/// 宿主错误的类别：按 `io::ErrorKind` 与 Windows 系统错误码判定（契约 `ErrKind`）。
pub mod err_kind;

/// 对局类型 / 赛制字面量与判定谓词（`isBattlegroundsType` 等）：定义在 [`hm_contract::game_type`]（`hm-ui` 直接调），
/// 这里重导出给宿主。
pub use hm_contract::game_type;

/// 日志 TURN 与游戏回合的共用纯换算。
pub mod game_turn;

/// 对局快照字段的共用纯计算，不依赖宿主设置或面板。
pub mod game_view;

/// 天梯段位徽章转为可读段位；`hm-domain` 状态页与 `hm-data` 战绩摘要共用。
pub mod rank;

/// 本机 Power.log 片段 → 逐回合快照 + 文字战报。
pub mod replay;

/// 悬浮层阶段机：场景 / 卡组面板阶段标记 / 面板显隐 / 自动展开 → `AppState.overlay`
/// （契约形状在 `hm_contract::overlay`，这里重导出）。
pub mod overlay_vm;

/// 悬浮层贴屏部件的内容：留牌舞台逐格评分、对手手牌标记胶囊、主播遮罩窗口
/// （契约形状在 `hm_contract::overlay_stage`，这里重导出）。
pub mod overlay_stage;

/// 构筑对手面板的宿主投影：原型云端胜率、标题、区块显隐与预览（宿主帧装配调）。
/// 契约形状在 `hm_contract::opp_panel`；对局快照字段计算定义在 [`game_view`]。
pub mod opp_panel;

/// 悬浮层构筑·卡组面板：抽牌概率 / 「显示已抽」过滤 / 两向联动键 / meta 胜率多键回查与来源注记 /
/// 牌库已知牌与手牌标签 → `CardVM` / `DeckVM` 等末尾字段，告警行与底栏胶囊 → `AppState.deckPanel`
///（契约形状在 `hm_contract::deck_panel`，这里重导出）。
pub mod deck_panel;

/// 测试替身（`MapCardsDb` / `NullCardsDb`）；只在测试或 `test-support` feature 下编译。
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use cards_db::CardsDb;
