//! 主窗二级投影：[`super::MainState`] 的 `settings` / `hs` / `opp` / `game` / `cardsDb` / `cloud`
//! 只声明主窗直接读到的字段。
//!
//! 口径与契约逐字段相同：字段名（`camelCase`）、类型照抄；
//! `Option` 缺键取 `None`，非 `Option` 照旧必填（缺键 / 类型不对即整帧解不出、退回合帧闸门，与契约一样）。帧里其余的键
//! 由 serde 按未知字段跳过（`&Value` 上是 O(1) 的 `visit_unit`，不解码、不分配）——那些字段的反序列化代码（如
//! `opp.deck` / `played` / `hand` 的 `CardVM` 列表、`hs` 的十几个状态子 VM）不再链进主窗包。
//!
//! 与契约的唯一差别同一级投影：这些子树里主窗不读的字段坏了，以前整帧拒收，现在照收（宿主序列化的是同一份契约，
//! 不会产出这种帧）。不派生 `Serialize`（产品代码不序列化整帧；单测要按线上名逐字段核对，才在 `cfg(test)` 下派生，
//! 不带 `skip_serializing_if`，`None` 写成 `null`）。
//!
//! 每个字段的读点（@ 50be8a06）写在字段文档里。防漂移由 `super::tests` 两处守卫：`same_name!` 逐字段同名搬（字段名或
//! 类型与契约不一致即编不过）；`slim_fields_match_the_contract` 按样例快照核线上名、形状与「必填 / 缺省」。
//! 主窗要读这几个子树的新字段：照抄契约字段加在这里（`super::tests` 的 `same_name!` 列表同步补上），文档写上读点。

use hm_contract::skin::SkinSettings;
use hm_contract::types::{
    ArenaOfferVM, ArenaRedraftVM, ArenaSeasonVM, CardsDbStatus, CloudArenaClassesVM, CounterModes,
    HotkeyRegisterFailure, LostMatchesVM, SecretIssueKind, SkinBase, SkinBgFit, SkinBgMode,
    SkinClassScheme, SkinSemanticScheme, UiMode,
};
use serde::Deserialize;

/// 卡组页与卡组库共用的统计缓存。分桶只读宿主展示行，原始桶、指纹和 scope 不进入缓存。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainDeckStats {
    pub active_limit: i64,
    pub w: i64,
    pub l: i64,
    pub total: i64,
    pub rate: i64,
    pub by_name_count: i64,
    pub by_opp_rows: Option<Vec<hm_contract::types::WlBarRowVM>>,
    pub rate_tone: Option<hm_contract::types::WrTone>,
    pub low_sample: Option<bool>,
}

#[derive(Debug, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainDeckStatsBatchReply {
    pub ok: bool,
    pub stats: Vec<MainDeckStats>,
}

/// 分析缓存保留合计曲线、分布、尘、符文与未知牌提示；未展示的备牌区单列统计由宿主持有。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainDeckAnalysis {
    pub curve: Vec<i64>,
    pub types: hm_contract::types::DeckAnalysisTypes,
    pub rarity: hm_contract::types::DeckAnalysisRarity,
    pub dust: i64,
    pub runes: hm_contract::types::DeckRunes,
    pub unknown_cards: Option<i64>,
}

#[cfg(test)]
impl From<hm_contract::ipc::DeckStats> for MainDeckStats {
    fn from(s: hm_contract::ipc::DeckStats) -> Self {
        Self {
            active_limit: s.active_limit,
            w: s.w,
            l: s.l,
            total: s.total,
            rate: s.rate,
            by_name_count: s.by_name_count,
            by_opp_rows: s.by_opp_rows,
            rate_tone: s.rate_tone,
            low_sample: s.low_sample,
        }
    }
}

#[cfg(test)]
impl From<hm_contract::types::DeckAnalysis> for MainDeckAnalysis {
    fn from(a: hm_contract::types::DeckAnalysis) -> Self {
        Self {
            curve: a.curve,
            types: a.types,
            rarity: a.rarity,
            dust: a.dust,
            runes: a.runes,
            unknown_cards: a.unknown_cards,
        }
    }
}

/// 竞技场列表只保留显示字段；轮次归并键、原始牌集和卡组码仍由宿主持有。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainArenaRun {
    pub id: String,
    pub start_ts: i64,
    pub hero_card_id: Option<String>,
    pub hero_name: Option<String>,
    pub picks: Vec<hm_contract::types::ArenaOfferCard>,
    pub redrafting: Option<bool>,
    pub mode: Option<hm_contract::types::ArenaMode>,
    pub done: Option<bool>,
    pub wins: i64,
    pub losses: i64,
    pub score: Option<f64>,
    pub stats_mode: Option<hm_contract::types::ArenaStatsMode>,
    pub ref_cards: Option<Vec<hm_contract::ipc::ArenaRefCard>>,
    pub sideboards: Option<Vec<hm_contract::ipc::ArenaRunSideboardRow>>,
    pub offer: Option<hm_contract::types::ArenaOfferVM>,
    pub tone: Option<hm_contract::ipc::ArenaRecordTone>,
    pub curve: Option<Vec<i64>>,
    pub display_count: Option<i64>,
    pub ref_klass: Option<String>,
    pub high_win_rank: Option<i64>,
}

#[cfg(test)]
impl From<hm_contract::ipc::ArenaRunRow> for MainArenaRun {
    fn from(r: hm_contract::ipc::ArenaRunRow) -> Self {
        Self {
            id: r.id,
            start_ts: r.start_ts,
            hero_card_id: r.hero_card_id,
            hero_name: r.hero_name,
            picks: r.picks,
            redrafting: r.redrafting,
            mode: r.mode,
            done: r.done,
            wins: r.wins,
            losses: r.losses,
            score: r.score,
            stats_mode: r.stats_mode,
            ref_cards: r.ref_cards,
            sideboards: r.sideboards,
            offer: r.offer,
            tone: r.tone,
            curve: r.curve,
            display_count: r.display_count,
            ref_klass: r.ref_klass,
            high_win_rank: r.high_win_rank,
        }
    }
}

/// 侧栏只读取宿主判定的档位与胶囊文案；原始健康行和分组已由宿主派生为状态页 VM。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainHealth {
    pub kind: hm_contract::types::StatusHealthKind,
    pub pill: hm_contract::types::StatusPillVM,
}

/// 主窗状态：保留完整页面、首启旅程与竞技场上下文，只精简未读取的健康中间结果。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainStatus {
    pub health: MainHealth,
    pub arena_context: bool,
    pub page: Option<hm_contract::types::StatusPageVM>,
    pub onboarding: Option<hm_contract::types::OnboardingVM>,
}

/// 战绩摘要的主窗投影：原始分桶已由宿主派生成图表 / 分享 VM，页面只读这些展示字段。
/// `bg` / `bgDuo` 只解局数、页面不读，随树读取器 `tree_de::match_summary` 的必填 / 可缺省口径保留。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainMatchSummary {
    pub w: i64,
    pub l: i64,
    pub tied: i64,
    pub total: i64,
    pub facets: hm_contract::types::MatchSummaryFacets,
    pub first_ts: Option<i64>,
    pub last_ts: Option<i64>,
    pub streak: Option<hm_contract::types::StreakVM>,
    pub bg: MainSummaryBg,
    pub bg_duo: Option<MainSummaryBg>,
    pub scope: Option<hm_contract::types::MatchSummaryScope>,
    pub mulligan: Option<hm_contract::types::MulliganSummary>,
    pub share_card: Option<hm_contract::types::MatchShareCardVM>,
    pub rank_series: Option<hm_contract::types::MatchRankSeriesVM>,
    pub bg_rating_series: Option<hm_contract::types::MatchBgRatingSeriesVM>,
    pub month_trend: Option<hm_contract::types::MatchMonthTrendVM>,
    pub filter_options: Option<hm_contract::types::MatchSummaryFacets>,
    pub bg_only_metrics: Option<hm_contract::types::MatchBgOnlyMetricsVM>,
    pub bar_rows: Option<hm_contract::match_views::MatchBarRowsVM>,
    pub bg_stats: Option<hm_contract::match_views::MatchBgStatsVM>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainSummaryBg {
    pub games: i64,
}

#[cfg(test)]
impl From<hm_contract::types::MatchSummary> for MainMatchSummary {
    fn from(s: hm_contract::types::MatchSummary) -> Self {
        Self {
            w: s.w,
            l: s.l,
            tied: s.tied,
            total: s.total,
            facets: s.facets,
            first_ts: s.first_ts,
            last_ts: s.last_ts,
            streak: s.streak,
            bg: MainSummaryBg { games: s.bg.games },
            bg_duo: s.bg_duo.map(|bg| MainSummaryBg { games: bg.games }),
            scope: s.scope,
            mulligan: s.mulligan,
            share_card: s.share_card,
            rank_series: s.rank_series,
            bg_rating_series: s.bg_rating_series,
            month_trend: s.month_trend,
            filter_options: s.filter_options,
            bg_only_metrics: s.bg_only_metrics,
            bar_rows: s.bar_rows,
            bg_stats: s.bg_stats,
        }
    }
}

/// 实时卡组页与卡组库读取的卡组事实；手牌详情、牌库顺序与悬浮层联动不进入主窗。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainDeck {
    pub name: String,
    pub source: hm_contract::types::DeckSource,
    pub code: Option<String>,
    pub total_remaining: i64,
    pub hand_size: i64,
    pub cards: Vec<MainCard>,
    pub created_cards: Vec<hm_contract::types::CreatedCardVM>,
    pub unknown_count: i64,
    pub sideboards: Vec<MainSideboard>,
    pub record: Option<hm_contract::types::DeckRecord>,
}

/// 主窗牌表行；抽牌概率、联动和环境行内统计由悬浮层独立消费。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainCard {
    pub card_id: String,
    pub name: String,
    pub cost: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<String>,
    pub initial: i64,
    pub remaining: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub premium: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainSideboard {
    pub owner_card_id: String,
    pub owner_name: String,
    pub cards: Vec<MainCard>,
}

/// 主窗直接读取的设置；通用设置表单仍读取 `MainState::settings_json` 的完整线上映射。
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainSettings {
    pub overlay_enabled: bool,
    pub overlay_preview: bool,
    pub overlay_opacity: f64,
    pub counter_modes: CounterModes,
    pub show_session: bool,
    pub http_overlay_enabled: bool,
    pub http_overlay_port: i64,
    pub cloud_stats_enabled: bool,
    pub memory_reader_enabled: bool,
    pub streamer_mode: bool,
    pub skin_preset: String,
    pub skin_base: SkinBase,
    pub skin_bg_mode: SkinBgMode,
    pub skin_bg_color: String,
    pub skin_bg_image: String,
    pub skin_bg_mask: f64,
    pub skin_bg_blur: f64,
    pub skin_bg_fit: SkinBgFit,
    pub skin_accent: String,
    pub skin_class_scheme: SkinClassScheme,
    pub skin_semantic_scheme: SkinSemanticScheme,
    pub skin_advanced_json: String,
    pub onboarding_done: bool,
    pub ui_mode: UiMode,
    pub prev_settings_snapshot: String,
    pub last_seen_version: String,
}

impl Default for MainSettings {
    fn default() -> Self {
        let skin = SkinSettings::default();
        Self {
            overlay_enabled: true,
            overlay_preview: false,
            overlay_opacity: 0.94,
            counter_modes: hm_contract::types::default_counter_modes(),
            show_session: true,
            http_overlay_enabled: false,
            http_overlay_port: 9666,
            cloud_stats_enabled: true,
            memory_reader_enabled: true,
            streamer_mode: false,
            skin_preset: skin.skin_preset,
            skin_base: skin.skin_base,
            skin_bg_mode: skin.skin_bg_mode,
            skin_bg_color: skin.skin_bg_color,
            skin_bg_image: skin.skin_bg_image,
            skin_bg_mask: skin.skin_bg_mask,
            skin_bg_blur: skin.skin_bg_blur,
            skin_bg_fit: skin.skin_bg_fit,
            skin_accent: skin.skin_accent,
            skin_class_scheme: skin.skin_class_scheme,
            skin_semantic_scheme: skin.skin_semantic_scheme,
            skin_advanced_json: skin.skin_advanced_json,
            onboarding_done: false,
            ui_mode: UiMode::Normal,
            prev_settings_snapshot: "{}".to_owned(),
            last_seen_version: String::new(),
        }
    }
}

impl From<&MainSettings> for SkinSettings {
    fn from(s: &MainSettings) -> Self {
        Self {
            skin_preset: s.skin_preset.clone(),
            skin_base: s.skin_base,
            skin_bg_mode: s.skin_bg_mode,
            skin_bg_color: s.skin_bg_color.clone(),
            skin_bg_image: s.skin_bg_image.clone(),
            skin_bg_mask: s.skin_bg_mask,
            skin_bg_blur: s.skin_bg_blur,
            skin_bg_fit: s.skin_bg_fit,
            skin_accent: s.skin_accent.clone(),
            skin_class_scheme: s.skin_class_scheme,
            skin_semantic_scheme: s.skin_semantic_scheme,
            skin_advanced_json: s.skin_advanced_json.clone(),
        }
    }
}

/// 云端总览中只有竞技场职业榜和降级状态在主窗读取；构筑统计按需 IPC 查询。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainCloud {
    pub degraded: Option<bool>,
    pub arena_classes: Option<CloudArenaClassesVM>,
}

/// `hs` 的主窗精简结构（契约 `HsVM` 47 个字段里的 14 个）。状态页的运行状态行已改读宿主 `status.page`，
/// 不再读 `hs` 的子 VM。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainHs {
    /// 壳的版本号（`app/shell.rs:368`）、关于页回落版本（`pages/status_page/about.rs:36`）、设置页「本版本新增」
    /// （`pages/settings/mod.rs:145`）
    pub app_version: Option<String>,
    /// 设置页安装目录行的行内错误（`pages/settings/mod.rs:144` → `actions.rs:949`）
    pub hs_path_rejected: Option<String>,
    /// 壳的更新横幅（`app/shell.rs:692`）
    pub update_available: Option<String>,
    /// 设置页更新检查行的可用态（`pages/settings/mod.rs:143`）
    pub update_source_configured: bool,
    /// 页面不读（设置页热键行只认 `hotkey_register_failures`）；随契约 `HsVM` 与树读取器 `tree_de::main_frame` 保留
    pub hotkey_register_error: Option<String>,
    /// 状态页 HTTP 浏览器源地址（`pages/status_page.rs:274`）、设置页同一行（`pages/settings/mod.rs:146`）
    pub http_overlay_ready: Option<bool>,
    /// 竞技场页本赛季摘要（`pages/arena.rs:142`）
    pub arena_season: Option<ArenaSeasonVM>,
    /// 竞技场页三选一评分（`pages/arena.rs:140`）
    pub arena_offer: Option<ArenaOfferVM>,
    /// 组卡器「标准过滤表可能已过期」（`pages/builder.rs:1178`）
    pub card_sets_degraded: Option<bool>,
    /// 竞技场页重抽排序（`pages/arena.rs:141`）
    pub arena_redraft: Option<ArenaRedraftVM>,
    /// 设置页热键行内错误（`pages/settings/hotkey.rs:104`）
    pub hotkey_register_failures: Option<Vec<HotkeyRegisterFailure>>,
    /// 壳的「刚才那局战绩没能保存」toast（C8，`app/lost_matches.rs`）
    pub lost_matches: Option<LostMatchesVM>,
    /// 首启旧版加密凭据提示（外审 M7，`pages/status_page/sidebar.rs` 的 `install_legacy_secret_notice`）
    pub obs_secret_issue: Option<SecretIssueKind>,
    /// 同上，Twitch OAuth 令牌
    pub twitch_secret_issue: Option<SecretIssueKind>,
}

/// `opp` 的主窗精简结构（契约 `OppVM` 16 个字段里的 2 个）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainOpp {
    /// 设置页主播模式乐观脱敏：开启前取原名（`pages/settings/actions.rs:606`），就地换成占位 / 失败还原
    /// （`actions.rs:636`）
    pub name: Option<String>,
    /// 卡组页对手卡组导入态（`pages/deck.rs:77`）
    pub deck_imported: bool,
}

/// `game` 的主窗精简结构（契约 `GameVM` 31 个字段里的 6 个）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainGame {
    /// 卡组页「对局中」（`pages/deck.rs:69`）
    pub in_game: bool,
    /// 卡组页卡组名回退的模式名（`pages/deck.rs:65`）
    pub game_type: Option<String>,
    /// 卡组页（`pages/deck.rs:68`）
    pub format_type: Option<String>,
    /// 卡组页（`pages/deck.rs:67`）、组卡器职业下拉初值（`pages/builder.rs:178`）
    pub my_class: Option<String>,
    /// 卡组页结算画面（`pages/deck.rs:69`）、战绩页对局结束重拉（`pages/matches/fetch.rs:88`）
    pub result: Option<String>,
    /// 卡组页竞技场局（`pages/deck.rs:66`）
    pub is_arena: Option<bool>,
}

/// `cardsDb` 的主窗精简结构：复盘缓存读取已发布快照的 revision；卡组页 / 卡组库的分析缓存卡库代次
/// （`pages/deck.rs:61-75`、`pages/decklib.rs:71-81`），`locale` 另进组卡器搜索语言键（`pages/builder/model.rs:525`）。
/// 卡库下载 / 出错的状态行由宿主 `status.page` 给，主窗不读其余字段。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainCardsDb {
    #[serde(default)]
    pub revision: u64,
    pub status: CardsDbStatus,
    pub locale: String,
    pub count: i64,
    pub build: Option<i64>,
}
