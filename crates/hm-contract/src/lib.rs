//! # hm-contract
//!
//! HearthMate 的**渲染契约**：宿主（`hm-app`）与渲染层之间跨 IPC 的全部形状——`state` 帧
//! `AppState` 及其子 VM、设置 `AppSettings`、战绩 / 竞技场 / 卡组库记录、卡面详情（[`types`]），
//! 以及宿主自己拼的 IPC 回包（[`ipc`]）。ts-rs 派生只在 `ts-export` feature 下给 hm-app `tests/ts_contract.rs` 的
//! 内存渲染用例用，仓库里不再有生成的 TS。
//!
//! 2026-09-24 从 `hm-core` 抽出（WASM 重写批 0，台账 `ir2/raw/C.md` §4.4 / §5.1）：将来的
//! `hm-ui`（Leptos → wasm32）只依赖本 crate，与宿主共用同一份 Rust 类型。所以这里只放**纯类型**：
//!
//! - 依赖只有 serde / serde_json / indexmap，ts-rs 由 `ts-export` feature 门控；不得引入 regex、
//!   icu 或任何 IO——本 crate 要能编到 wasm32；
//! - 类型上的方法只留 `Default`、serde 名往返（`names` 模块里的 `as_str` / `from_key`）与不含业务
//!   计算的构造辅助（`IpcResult::success` 一类）；带业务计算的派生留在 `hm-core`
//!   （如 `hm_core::ipc::archive_summary_from_index`）。
//! - 例外是几份**纯规则、无 IO** 的模块：[`deck_rules`]（WASM 批 2，M-05：组卡器的合法性、份数上限、
//!   职业表、曲线分桶；不带 ICU——卡名比较器由调用方注入），以及批 3 设置页（M-08）的 [`counters_ui`]
//!   （计数器三态表与待确认层）、[`hotkey`]（热键捕获与加速键口径）、[`prev_settings`]（「恢复上一个」快照槽位）。
//!   它们要同时给 `hm-ui` 与宿主调，而 `hm-ui` 只依赖本 crate。宿主经 `hm_core::{deck_rules, counters_ui, hotkey,
//!   prev_settings}` 重导出使用。
//! - 同理的 [`skin`]（WASM 批 3，M-08）：皮肤引擎（颜色解析 / 对比度 / 高级层校验 / 简单层派生 /
//!   `--hm-*` 令牌表 / 预设）与宿主出的 `SkinFrameVM`。设置页编辑器（`hm-ui`）预览与宿主 `set-setting` /
//!   `skin-import` 的校验共用这一份；不带 regex，TS 正则的口径手写等价扫描。宿主经 `hm_core::skin` 重导出。
//! - [`bg_panel`]（WASM 批 5，O-05）的两条随从池筛选规则（生效种族 / 种族比对）：筛选的选中值是视图状态、留在
//!   `hm-ui`，判定口径放这里与契约同处。
//! - [`settings_guard`]：设置写入两侧共用的判定（密钥占位、悬浮层可写键白名单、`OverlayAnchor::is_valid`、安装目录
//!   形状）与代理地址形状的共享测试向量，宿主入口校验与界面即时校验调同一份。
//!
//! 旧路径不变：`hm-core` 在原位置全量重导出，`hm_core::types::X` / `hm_core::ipc::X` 照旧可用。
//! 契约的翻译口径（camelCase、`Option` + `skip_serializing_if`、字面量枚举 rename、`IndexMap` 保序）
//! 见 [`types`] 模块头。

#![deny(unsafe_code)]
#![deny(missing_debug_implementations)]

mod macros;

/// 共用展示原语。
pub mod presentation;

/// 战棋领域的基础契约。
pub mod bg;

/// 留牌建议、记录与统计契约。
pub mod mulligan;

/// 专用计数器标识与可见性契约。
pub mod counters;

/// 渲染契约的顶层聚合与旧类型路径的兼容入口。
pub mod types;

/// IPC 返回形状（契约的一部分；D-1 / S7）。
pub mod ipc;

/// 契约枚举的线上字面量往返（`as_str` / `from_key`）：孤儿规则要求 inherent impl 与类型同 crate。
mod names;

/// 组卡器规则（M-05）：纯函数、无 IO、可编到 wasm32；`hm-ui` 直接调，宿主经 `hm_core::deck_rules` 调同一份。
pub mod deck_rules;

/// 悬浮层阶段机 `AppState.overlay`（WASM 批 4 O-00）：场景 / 阶段标记 / 面板显隐 / 自动展开的形状；宿主经
/// `hm_core::overlay_vm` 判定并重导出。
pub mod overlay;

/// 设置页「计数器」组的纯规则（M-08 ①，WASM 批 3）：三态表、待确认层、五小节与「已改动」计数；`hm-ui` 直接调，
/// 宿主 `set-ui-mode` 的计数器补丁经 `hm_core::counters_ui` 调同一份。
pub mod counters_ui;

/// 全局热键的捕获与加速键口径（M-08 ②，WASM 批 3；IR2-C-02 / IR2-J-12）：`KeyboardEvent` → `global-hotkey` 可解析的
/// 加速键、落盘值归一、同一组合判定；`hm-ui` 直接调，宿主设置净化 / 注册前经 `hm_core::hotkey` 调同一份。
pub mod hotkey;

/// 「恢复上一个 / 恢复上次设置」快照槽位（M-08 ③，WASM 批 3；IR2-G-25）：`prevSettingsSnapshot` 两类快照的读写与恢复补丁、
/// `restore-prev-settings` 命令的契约；宿主命令 / `set-ui-mode` 与 `hm-ui` 设置页调同一份。
pub mod prev_settings;

/// 悬浮层计数徽章的契约（WASM 批 4 O-03，`AppState.counterBadges`）；宿主经 `hm_core::counters::badges` 产出。
pub mod badges;

/// 战绩页 / 卡组库卡片的展示投影（WASM 批 2 补缺，r10）：四宫格行、战棋统计卡、原型对阵格、名次色档。
pub mod match_views;

/// 战绩列表的全范围排序与稳定游标顺序，宿主和 WASM 使用同一规则。
pub mod match_sort;

/// 设置页宿主元数据（M-08，WASM 批 3）：行 / 控件 / 依赖规则 / 普通模式排布的契约类型，外加 `hm-ui` 设置页
/// 直接调的依赖求值 / 档位判定等纯函数（无 IO，同 [`deck_rules`] 的例外）。宿主 `hm-app::settings::ui_schema`
/// 填表、经 `get-settings-ui-schema` 下发；`hm-core` 经 `hm_core::settings_ui` 重导出。
pub mod settings_ui;

/// 皮肤引擎（M-08，WASM 批 3）：纯函数、无 IO、可编到 wasm32；`hm-ui` 直接调，宿主经 `hm_core::skin` 调同一份。
pub mod skin;

/// 竞技场选秀悬浮层的契约（WASM 批 5 O-06，`AppState.arenaDraft`）：舞台三张父卡的评分格 / 原因胶囊 / 重抽建议行、
/// 独立竞技场窗列表的行文案；宿主经 `hm_data::arena::draft_view` 产出，`hm-core` 经 `hm_core::arena_draft` 重导出。
pub mod arena_draft;

/// 悬浮层贴屏部件的内容契约（WASM 批 4 O-04 / O-07d）：留牌舞台逐格评分与对手手牌标记胶囊
/// （`OverlayVM.mulligan` / `.handMarkers`）；宿主经 `hm_core::overlay_stage` 产出并重导出。
pub mod overlay_stage;

/// 构筑对手面板 / 奥秘 / 墓地 / 持续物 / 场面标记的宿主口径（WASM 批 4 O-02）：对局态 VM 上语义字段引用的枚举
/// （手牌来源 / 入手回合 / 墓地机制池 / 场面关键词）与 `AppState.oppPanel` 的形状；宿主经 `hm_core::opp_panel` 判定并重导出。
pub mod opp_panel;

/// 悬浮层构筑·卡组面板的契约（WASM 批 4 O-01）：抽牌概率 / meta 胜率行 / 来源注记 / 手牌来源与费用档、面板级的告警行
/// 与底栏胶囊（`AppState.deckPanel`）；宿主经 `hm_core::deck_panel` 判定并重导出。
pub mod deck_panel;

/// 悬浮层战棋面板 `AppState.bgPanel` 与置顶命令 `bg-pin` 的契约（WASM 批 5 O-05），外加 `hm-ui` 随从池筛选直接调的两条
/// 纯规则；宿主经 `hm_core::bg::panel` 判定并重导出。
pub mod bg_panel;

/// JS 内建语义口径的纯函数（r13，NEW-r10-panels-03 起）：`toFixed`、`Math.round`、`String(number)`、`trim` 的空白集、
/// `decodeURIComponent` 等各一份实现；宿主经 `hm_core::jsfmt` 重导出，`hm-ui` 的 wasm 目标只调不走 Rust 浮点格式化的
/// 那几个（W-7）。
pub mod jsfmt;

/// cardId 集合前缀归一与多键互查（D-17 唯一实现，r15 从 `hm_core::card_id` 移来）：宿主经 `hm_core::card_id` 重导出，
/// `hm-ui` 卡牌大图 meta 行直接调，取代它此前逐行平移的副本。
pub mod card_id;

/// 设置写入两侧共用的判定与代理地址形状的共享测试向量：宿主入口校验（hm-domain `settings_rules`）与界面即时校验
/// （hm-ui 设置页、悬浮层）调同一份。
pub mod settings_guard;

/// 手动代理地址判定 `ProxyMode::manual_url_valid`（设置页即时校验与宿主清洗共用，hm-data 经 `hm_core::types` 调）。
mod proxy_url;
