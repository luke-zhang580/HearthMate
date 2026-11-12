//! 顶层状态帧 `AppState`、它的低频分片键，以及分片里的 meta 卡牌表现与云统计。

use super::*;

/* ═════════════════════════ AppState ═════════════════════════ */

contract! {
    /// 本地 meta 卡牌表现的一条（`AppState.metaStats` 的值形状）。
    pub struct MetaStatEntry {
        /// 胜率 0–100
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr: Option<f64>,
        /// 调度留牌率 0–100
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_keep: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_wr: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_n: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_keep_n: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_wr_n: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_reliable: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_keep_reliable: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_wr_reliable: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_sliced: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_keep_sliced: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_wr_sliced: Option<bool>,
    }
}

/// 单条 meta 指标的来源（`AppState.metaStatsSources` 的字段值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetaStatSource {
    /// 内置演示样本
    #[serde(rename = "sample")]
    Sample,
    #[serde(rename = "local")]
    Local,
    #[serde(rename = "cloud")]
    Cloud,
}

contract! {
    /// 逐卡逐指标来源（`AppState.metaStatsSources` 的值形状）。
    pub struct MetaStatSourceEntry {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr: Option<MetaStatSource>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_keep: Option<MetaStatSource>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_wr: Option<MetaStatSource>,
    }
}

contract! {
    /// 原型环境胜率（`AppState.cloud.archetypes` 的值形状）。
    pub struct CloudArchetypeStat {
        /// 环境胜率 0–100
        pub wr: f64,
        pub n: i64,
    }
}

/// `AppState.cloud.constructed.source` 的线上字面量为 `Firestone`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CloudSource {
    #[default]
    #[serde(rename = "Firestone")]
    Firestone,
}

contract! {
    /// 构筑云统计摘要（`AppState.cloud.constructed`）。
    pub struct CloudConstructedVM {
        pub source: CloudSource,
        pub format: String,
        pub rank: String,
        pub time: String,
        /// 数据源自报更新时间
        #[serde(skip_serializing_if = "Option::is_none")]
        pub updated_at: Option<i64>,
        /// 本地抓取/缓存时间，与数据源更新时间分开展示
        #[serde(skip_serializing_if = "Option::is_none")]
        pub fetched_at: Option<i64>,
        pub aggregate: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetype_id: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetype_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub matched_cards: Option<i64>,
        /// 命中单一原型后实际用上的先后手切片；未切或缺嵌套时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub coin_play: Option<CoinPlay>,
        /// Firestone 小写职业键，如 mage / deathknight
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opponent_class: Option<String>,
    }
}

contract! {
    /// 竞技场职业梯队的一行（`AppState.cloud.arenaClasses.*[]`）。
    pub struct CloudArenaClassRow {
        pub player_class: String,
        pub games: i64,
        pub wins: i64,
        /// 胜率 0–100
        pub wr: f64,
        /// `wr` 的色阶（职业梯队的胜率与细条）
        pub wr_tone: WrTone,
    }
}

contract! {
    /// 竞技场职业梯队（云端 overview）；按胜率降序。
    pub struct CloudArenaClassesVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub underground: Option<Vec<CloudArenaClassRow>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub normal: Option<Vec<CloudArenaClassRow>>,
    }
}

contract! {
    /// Firestone 公开云端统计摘要（`AppState.cloud`）；未启用或无数据时为 null。
    pub struct CloudVM {
        /// 任一云端点降级（网络/结构校验失败）：UI 挂「数据源异常」徽标
        #[serde(skip_serializing_if = "Option::is_none")]
        pub degraded: Option<bool>,
        /// 本地原型库标注的补丁与上游当前补丁主版本不一致
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetypes_stale: Option<bool>,
        /// 本地原型库标注的补丁号（如 `36.2`）；只在 archetypesStale 为真时下发
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetypes_patch: Option<String>,
        /// 原型名 → 环境胜率
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetypes: Option<IndexMap<String, CloudArchetypeStat>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub constructed: Option<CloudConstructedVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_classes: Option<CloudArenaClassesVM>,
    }
}

contract! {
    /// 宿主推给渲染层的整帧状态。
    ///
    /// 可空字段使用 `Option<X>` 且不跳过序列化：键存在、值可为 `null`。
    /// 渲染层合并状态分片时须区分键缺省与显式空值。
    pub struct AppState {
        /// 单调递增序号：渲染端据此丢弃乱序到达的旧快照
        pub seq: i64,
        pub arena_revision: i64,
        /// 战绩存储发生追加/补全时递增；包括启动 catchup，不依赖 game.result 边沿
        pub matches_revision: i64,
        /// 卡组库变化时通知主窗重新读取列表。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_lib_revision: Option<u64>,
        pub lang: String,
        pub i18n: IndexMap<String, String>,
        pub settings: AppSettings,
        pub hs: HsVM,
        pub cards_db: CardsDbVM,
        pub deck: Option<DeckVM>,
        pub opp: OppVM,
        pub game: GameVM,
        pub secrets: Option<SecretVM>,
        pub grave: Option<GraveVM>,
        /// 场上随从入场序；无随从时 null
        pub board: Option<BoardVM>,
        pub counters: Option<CountersVM>,
        pub effects: Option<EffectsVM>,
        /// 发现/三选；无进行中的选择时为 null
        pub discover: Option<DiscoverVM>,
        /// 今日会话；无战绩时仍给出 0-0
        pub session: Option<SessionRecapVM>,
        pub bg: Option<BgVM>,
        pub bg_pool: Option<BgPoolVM>,
        /// 本地 meta 卡牌表现（胜率 / 调度留牌）；无数据时为 null
        pub meta_stats: Option<IndexMap<String, MetaStatEntry>>,
        /// 逐卡逐指标来源
        pub meta_stats_sources: Option<IndexMap<String, MetaStatSourceEntry>>,
        /// metaStats 来自内置演示样本时为 true
        pub meta_stats_sample: bool,
        /// Firestone 公开云端统计摘要；未启用或无数据时为 null
        pub cloud: Option<CloudVM>,
        /// 主窗壳的宿主 VM（健康汇总 / 竞技场上下文）；宿主每帧恒给，热帧里（不是分片）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub status: Option<StatusVM>,
        /// 悬浮层阶段机（场景 / 阶段标记 / 面板显隐 / 自动展开）；宿主每帧恒给，热帧里
        #[serde(skip_serializing_if = "Option::is_none")]
        pub overlay: Option<crate::overlay::OverlayVM>,
        /// 悬浮层计数徽章：两侧要画的徽章，我方在前、各侧按计数器表顺序；宿主每帧恒给（关掉计数器 / 无数据时为空表）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub counter_badges: Option<Vec<crate::badges::CounterBadgeVM>>,
        /// 皮肤：主窗 / 悬浮层各自的令牌表与宿主属性，宿主按皮肤设置算好；低频分片（不进热帧）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub skin: Option<crate::skin::SkinFrameVM>,
        /// 竞技场选秀悬浮层：舞台 / 独立竞技场窗要画的文案与色调；只在选秀界面进行中且不在对局时给，悬浮层类窗口专属（主窗帧不带）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_draft: Option<crate::arena_draft::ArenaDraftVM>,
        /// 对手面板：头部 chip 与提示（含云端环境胜率）、手牌分区计数、区块显隐、奥秘助手标题与演示数据；宿主每帧恒给，只发悬浮层类窗口
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_panel: Option<crate::opp_panel::OppPanelVM>,
        /// 悬浮层构筑·卡组面板的面板级口径（告警行 / 底栏「今日」与思考胶囊）；宿主每帧恒给，热帧里、只发悬浮层类窗口
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_panel: Option<crate::deck_panel::DeckPanelVM>,
        /// 战棋面板：环境行 / 英雄行 / 候选 / 上次战斗 / 今日战棋 / 置顶 / 随从池派生；有战棋 VM 时宿主每帧给，只发悬浮层类窗口
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_panel: Option<crate::bg_panel::BgPanelVM>,
    }
}

/// 低频分片键；宿主发布与渲染层合并状态时共用此集合。
///
/// `skin`：宿主出的 `SkinFrameVM` 只随皮肤设置变化，按皮肤输入指纹记版本，不进热帧。
pub const STATE_SHARD_KEYS: [&str; 7] = [
    "settings",
    "metaStats",
    "metaStatsSources",
    "metaStatsSample",
    "cloud",
    "bgPool",
    "skin",
];
