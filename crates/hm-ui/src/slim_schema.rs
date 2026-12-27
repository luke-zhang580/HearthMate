//! 二级投影的定义与已有树读取器共用字段声明。
//!
//! 调用仍位于原类型/读取模块，保留可见性与 decoder 的名称解析。
//! derive-only 投影只生成定义，既有 ObjDe/derive 入口不变；手写 null 包装也不改。
//! 字段文档、serde 属性、类型与读取策略一并记录，独立契约对拍不从此表生成期望。

pub(crate) const fn default_one() -> f64 {
    1.0
}

pub(crate) const fn default_true() -> bool {
    true
}

macro_rules! slim_fields {
    (@define [] [$($attrs:tt)*] [$vis:vis struct $ty:ident] {$($rows:tt)*}) => {
        $crate::slim_schema::slim_fields!(@defs [$($attrs)*] [$vis struct $ty] [] $($rows)*);
    };
    (@defs [$($attrs:tt)*] [$vis:vis struct $ty:ident] [$($fields:tt)*]) => {
        $($attrs)* $vis struct $ty { $($fields)* }
    };
    (@defs [$($attrs:tt)*] [$vis:vis struct $ty:ident] [$($fields:tt)*]
        $(#[$fa:meta])* $fv:vis $f:ident: $ft:ty => [$($read:tt)*]; $($rest:tt)*) => {
        $crate::slim_schema::slim_fields!(@defs [$($attrs)*] [$vis struct $ty]
            [$($fields)* $(#[$fa])* $fv $f: $ft,] $($rest)*);
    };
    (@defs [$($attrs:tt)*] [$vis:vis struct $ty:ident] [$($fields:tt)*]
        shared [$shared:path] { $($(#[$fa:meta])* $fv:vis $f:ident: $ft:ty;)* } $($rest:tt)*) => {
        $crate::slim_schema::slim_fields!(@defs [$($attrs)*] [$vis struct $ty]
            [$($fields)* $($(#[$fa])* $fv $f: $ft,)*] $($rest)*);
    };
    (@reader [$($head:tt)*] [$($attrs:tt)*] [$vis:vis struct $ty:ident] {$($rows:tt)*}) => {
        $crate::slim_schema::slim_fields!(@reads [$($head)*] [] $($rows)*);
    };
    (@reads [$($head:tt)*] [$($rows:tt)*]) => {
        $crate::value_de::struct_readers! { $($head)* { $($rows)* } }
    };
    (@reads [$($head:tt)*] [$($rows:tt)*]
        $(#[$fa:meta])* $fv:vis $f:ident: $ft:ty => [$mode:ident $($read:tt)*]; $($rest:tt)*) => {
        $crate::slim_schema::slim_fields!(@reads [$($head)*]
            [$($rows)* $mode $f $($read)*,] $($rest)*);
    };
    (@reads [$($head:tt)*] [$($rows:tt)*]
        shared [$shared:path] { $($(#[$fa:meta])* $fv:vis $f:ident: $ft:ty;)* } $($rest:tt)*) => {
        $crate::slim_schema::slim_fields!(@reads [$($head)*]
            [$($rows)* ($($f),*) = $shared,] $($rest)*);
    };
}

macro_rules! slim_schema {
    (MainDeckStats, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// 卡组页与卡组库共用的统计缓存。分桶只读宿主展示行，原始桶、指纹和 scope 不进入缓存。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainDeckStats]
            {
            pub active_limit: i64 => [req];
            pub w: i64 => [req];
            pub l: i64 => [req];
            pub total: i64 => [req];
            pub rate: i64 => [req];
            pub by_name_count: i64 => [req];
            pub by_opp_rows: Option<Vec<hm_contract::types::WlBarRowVM>> => [opt: super::match_summary::wl_rows];
            pub rate_tone: hm_contract::types::WrTone => [req: enums::wr_tone];
            }
        );
    };
    (MainDeckStatsBatchReply, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                #[derive(Debug, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainDeckStatsBatchReply]
            {
            pub ok: bool => [req];
            pub stats: Vec<MainDeckStats> => [req: |v| seq_with(v, deck_stats)];
            }
        );
    };
    (MainDeckAnalysis, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// 分析缓存保留合计曲线、分布、尘、符文与未知牌提示；未展示的备牌区单列统计由宿主持有。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainDeckAnalysis]
            {
            pub curve: Vec<i64> => [derive];
            pub types: hm_contract::types::DeckAnalysisTypes => [derive];
            pub rarity: hm_contract::types::DeckAnalysisRarity => [derive];
            pub dust: i64 => [derive];
            pub runes: hm_contract::types::DeckRunes => [derive];
            pub unknown_cards: i64 => [derive];
            }
        );
    };
    (MainArenaRun, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// 竞技场列表只保留显示字段；轮次归并键、原始牌集和卡组码仍由宿主持有。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainArenaRun]
            {
            pub id: String => [req];
            pub start_ts: i64 => [req];
            pub hero_card_id: Option<String> => [opt];
            pub hero_name: Option<String> => [opt];
            pub picks: Vec<hm_contract::types::ArenaOfferCard> => [req: super::cards::arena_offer_cards];
            pub redrafting: Option<bool> => [opt];
            pub mode: Option<hm_contract::types::ArenaMode> => [opt: enums::arena_mode];
            pub done: Option<bool> => [opt];
            pub wins: i64 => [req];
            pub losses: i64 => [req];
            pub score: Option<f64> => [opt];
            pub stats_mode: Option<hm_contract::types::ArenaStatsMode> => [opt: enums::arena_stats_mode];
            pub ref_cards: Option<Vec<hm_contract::ipc::ArenaRefCard>> => [opt: |v| seq_with(v, arena_ref_card)];
            pub sideboards: Option<Vec<hm_contract::ipc::ArenaRunSideboardRow>> => [opt: |v| seq_with(v, arena_sideboard)];
            pub offer: Option<hm_contract::types::ArenaOfferVM> => [opt: super::cards::arena_offer];
            pub tone: Option<hm_contract::ipc::ArenaRecordTone> => [opt: enums::arena_record_tone];
            pub curve: Vec<i64> => [req];
            pub display_count: i64 => [req];
            pub ref_klass: Option<String> => [opt];
            pub high_win_rank: Option<i64> => [opt];
            }
        );
    };
    (MainHealth, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// 侧栏只读取宿主判定的档位与胶囊文案；原始健康行和分组已由宿主派生为状态页 VM。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainHealth]
            {
            pub kind: hm_contract::types::StatusHealthKind => [req: enums::status_health_kind];
            pub pill: hm_contract::types::StatusPillVM => [req: status_pill];
            }
        );
    };
    (MainStatus, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// 主窗状态：保留完整页面、首启旅程与竞技场上下文，只精简未读取的健康中间结果。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainStatus]
            {
            pub health: MainHealth => [req: health];
            pub arena_context: bool => [req];
            pub page: hm_contract::types::StatusPageVM => [req: status_page];
            pub onboarding: hm_contract::types::OnboardingVM => [req: onboarding];
            }
        );
    };
    (MainMatchSummary, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// 战绩摘要的主窗投影：原始分桶（含战棋 `bg` / `bgDuo`）已由宿主派生成图表 / 分享 VM，页面只读这些展示字段。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainMatchSummary]
            {
            pub w: i64 => [req];
            pub l: i64 => [req];
            pub tied: i64 => [req];
            pub total: i64 => [req];
            pub facets: hm_contract::types::MatchSummaryFacets => [req: facets];
            pub first_ts: Option<i64> => [opt];
            pub last_ts: Option<i64> => [opt];
            pub streak: Option<hm_contract::types::StreakVM> => [opt: streak];
            pub scope: hm_contract::types::MatchSummaryScope => [req: enums::match_summary_scope];
            pub mulligan: Option<hm_contract::types::MulliganSummary> => [opt: mulligan];
            pub share_card: Option<hm_contract::types::MatchShareCardVM> => [opt: share_card];
            pub rank_series: Option<hm_contract::types::MatchRankSeriesVM> => [opt: rank_series];
            pub bg_rating_series: Option<hm_contract::types::MatchBgRatingSeriesVM> => [opt: rating_series];
            pub month_trend: Option<hm_contract::types::MatchMonthTrendVM> => [opt: month_trend];
            pub filter_options: Option<hm_contract::types::MatchSummaryFacets> => [opt: facets];
            pub bg_only_metrics: Option<hm_contract::types::MatchBgOnlyMetricsVM> => [opt: bg_only_metrics];
            pub bar_rows: Option<hm_contract::match_views::MatchBarRowsVM> => [opt: bar_rows];
            pub bg_stats: Option<hm_contract::match_views::MatchBgStatsVM> => [opt: bg_stats];
            }
        );
    };
    (MainDeck, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// 实时卡组页与卡组库读取的卡组事实；手牌详情、牌库顺序与悬浮层联动不进入主窗。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainDeck]
            {
            pub name: String => [req];
            pub source: hm_contract::types::DeckSource => [req: enums::deck_source];
            pub code: Option<String> => [opt];
            pub total_remaining: i64 => [req];
            pub hand_size: i64 => [req];
            pub cards: Vec<MainCard> => [req: main_cards];
            pub created_cards: Vec<hm_contract::types::CreatedCardVM> => [req: super::cards::created_cards];
            pub unknown_count: i64 => [req];
            pub sideboards: Vec<MainSideboard> => [req: |v| seq_with(v, main_sideboard)];
            pub record: Option<hm_contract::types::DeckRecord> => [opt: deck_record];
            }
        );
    };
    (MainCard, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// 主窗牌表行；抽牌概率、联动和环境行内统计由悬浮层独立消费。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainCard]
            {
            pub card_id: String => [req];
            pub name: String => [req];
            pub cost: i64 => [req];
            #[serde(skip_serializing_if = "Option::is_none")]
            pub rarity: Option<String> => [opt];
            pub initial: i64 => [req];
            pub remaining: i64 => [req];
            #[serde(skip_serializing_if = "Option::is_none")]
            pub premium: Option<i64> => [opt];
            }
        );
    };
    (MainSideboard, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainSideboard]
            {
            pub owner_card_id: String => [req];
            pub owner_name: String => [req];
            pub cards: Vec<MainCard> => [req: main_cards];
            }
        );
    };
    (MainSettings, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// 主窗直接读取的设置；通用设置表单仍读取 `MainState::settings_json` 的完整线上映射。
                #[derive(Debug, Clone, PartialEq, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainSettings]
            {
            pub overlay_enabled: bool => [req];
            pub overlay_preview: bool => [req];
            pub overlay_opacity: f64 => [req];
            pub counter_modes: CounterModes => [req: counter_modes];
            pub show_session: bool => [req];
            pub http_overlay_enabled: bool => [req];
            pub http_overlay_port: i64 => [req];
            pub cloud_stats_enabled: bool => [req];
            pub memory_reader_enabled: bool => [req];
            pub streamer_mode: bool => [req];
            pub skin_preset: String => [req];
            pub skin_base: SkinBase => [req: enums::skin_base];
            pub skin_bg_mode: SkinBgMode => [req: enums::skin_bg_mode];
            pub skin_bg_color: String => [req];
            pub skin_bg_image: String => [req];
            pub skin_bg_mask: f64 => [req];
            pub skin_bg_blur: f64 => [req];
            pub skin_bg_fit: SkinBgFit => [req: enums::skin_bg_fit];
            pub skin_accent: String => [req];
            pub skin_class_scheme: SkinClassScheme => [req: enums::skin_class_scheme];
            pub skin_semantic_scheme: SkinSemanticScheme => [req: enums::skin_semantic_scheme];
            pub skin_advanced_json: String => [req];
            pub onboarding_done: bool => [req];
            pub ui_mode: UiMode => [req: enums::ui_mode];
            pub prev_settings_snapshot: String => [req];
            pub last_seen_version: String => [req];
            }
        );
    };
    (MainCloud, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// 云端总览中只有竞技场职业榜和降级状态在主窗读取；构筑统计按需 IPC 查询。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainCloud]
            {
            pub degraded: Option<bool> => [opt];
            pub arena_classes: Option<CloudArenaClassesVM> => [opt: class_ladders];
            }
        );
    };
    (MainHs, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `hs` 的主窗精简结构（契约 `HsVM` 里主窗读的字段）。状态页的运行状态行已改读宿主 `status.page`，
                /// 不再读 `hs` 的子 VM。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainHs]
            {
            /// 壳的版本号（`app/shell.rs:368`）、关于页回落版本（`pages/status_page/about.rs:36`）、设置页「本版本新增」
            /// （`pages/settings/mod.rs:145`）
            pub app_version: Option<String> => [opt];
            /// 设置页安装目录行的行内错误（`pages/settings/mod.rs:144` → `actions.rs:949`）
            pub hs_path_rejected: Option<String> => [opt];
            /// 壳的更新横幅（`app/shell.rs:692`）
            pub update_available: Option<String> => [opt];
            /// 设置页更新检查行的可用态（`pages/settings/mod.rs:143`）
            pub update_source_configured: bool => [req];
            /// 状态页 HTTP 浏览器源地址（`pages/status_page.rs:274`）、设置页同一行（`pages/settings/mod.rs:146`）
            pub http_overlay_ready: Option<bool> => [opt];
            /// 设置页浏览器源地址一行的失败原因（`pages/settings/mod.rs` 的 `http_overlay_cell`）
            pub http_overlay_error: Option<HttpOverlayErrorVM> => [opt: http_overlay_error];
            /// 竞技场页本赛季摘要（`pages/arena.rs:142`）
            pub arena_season: Option<ArenaSeasonVM> => [opt: super::arena::season];
            /// 竞技场页三选一评分（`pages/arena.rs:140`）
            pub arena_offer: Option<ArenaOfferVM> => [opt: super::cards::arena_offer];
            /// 组卡器「标准过滤表可能已过期」（`pages/builder.rs:1178`）
            pub card_sets_degraded: Option<bool> => [opt];
            /// 竞技场页重抽排序（`pages/arena.rs:141`）
            pub arena_redraft: Option<ArenaRedraftVM> => [opt: super::arena::redraft];
            /// 设置页热键行内错误（`pages/settings/hotkey.rs:104`）
            pub hotkey_register_failures: Option<Vec<HotkeyRegisterFailure>> => [opt: |v| seq_with(v, hotkey_failure)];
            /// 壳的「刚才那局战绩没能保存」toast（见 `app/lost_matches.rs`）
            pub lost_matches: Option<LostMatchesVM> => [opt: lost_matches];
            }
        );
    };
    (MainOpp, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `opp` 的主窗精简结构（契约 `OppVM` 里主窗读的字段）。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainOpp]
            {
            /// 设置页主播模式乐观脱敏：开启前取原名（`pages/settings/actions.rs:606`），就地换成占位 / 失败还原
            /// （`actions.rs:636`）
            pub name: Option<String> => [opt];
            /// 卡组页对手卡组导入态（`pages/deck.rs:77`）
            pub deck_imported: bool => [req];
            }
        );
    };
    (MainGame, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `game` 的主窗精简结构（契约 `GameVM` 里主窗读的字段）。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainGame]
            {
            /// 卡组页「对局中」（`pages/deck.rs:69`）
            pub in_game: bool => [req];
            /// 卡组页卡组名回退的模式名（`pages/deck.rs:65`）
            pub game_type: Option<String> => [opt];
            /// 卡组页（`pages/deck.rs:68`）
            pub format_type: Option<String> => [opt];
            /// 卡组页（`pages/deck.rs:67`）、组卡器职业下拉初值（`pages/builder.rs:178`）
            pub my_class: Option<String> => [opt];
            /// 卡组页结算画面（`pages/deck.rs:69`）、战绩页对局结束重拉（`pages/matches/fetch.rs:88`）
            pub result: Option<String> => [opt];
            /// 卡组页竞技场局（`pages/deck.rs:66`）
            pub is_arena: Option<bool> => [opt];
            }
        );
    };
    (MainCardsDb, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `cardsDb` 的主窗精简结构：复盘缓存读取已发布快照的 revision；卡组页 / 卡组库的分析缓存卡库代次
                /// （`pages/deck.rs:61-75`、`pages/decklib.rs:71-81`），`locale` 另进组卡器搜索语言键（`pages/builder/model.rs:525`）。
                /// 卡库下载 / 出错的状态行由宿主 `status.page` 给，主窗不读其余字段。
                #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
                #[cfg_attr(test, derive(serde::Serialize))]
                #[serde(rename_all = "camelCase")]
            ]
            [pub struct MainCardsDb]
            {
            #[serde(default)]
            pub revision: u64 => [opt];
            pub status: CardsDbStatus => [req: enums::cards_db_status];
            pub locale: String => [req];
            pub count: i64 => [req];
            pub build: Option<i64> => [opt];
            }
        );
    };
    (OvlSettings, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `settings` 的悬浮层精简结构（契约 `AppSettings` 里悬浮层读的字段）。
                #[derive(Debug, Clone, PartialEq)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlSettings]
            {
            /// 锁定态：`ctx`（`frame.locked`）、`hotkey`、`phase`
            pub click_through_locked: bool => [req];
            #[cfg_attr(test, serde(default = "hm_contract::hotkey::default_pool_hold"))]
            pub pool_scroll_binding: String => [default_or: hm_contract::hotkey::default_pool_hold];
            /// 37.2 拼装浮窗排序口径：`pool_tooltip`
            #[cfg_attr(test, serde(default))]
            pub assemble_pool_sort: hm_contract::types::AssemblePoolSort => [default_or_with: (super::enums::assemble_pool_sort, hm_contract::types::AssemblePoolSort::default)];
            /// 留牌确认后驻留时长：`stage/mulligan`
            #[cfg_attr(test, serde(default))]
            pub mulligan_linger_mode: hm_contract::types::MulliganLingerMode => [default_or_with: (super::enums::mulligan_linger_mode, hm_contract::types::MulliganLingerMode::default)];
            /// 竞技场侧栏常显当前候选：`arena/list`
            #[cfg_attr(test, serde(default = "crate::slim_schema::default_true"))]
            pub arena_show_current_options: bool => [default_or: crate::slim_schema::default_true];
            /// 战场上叠加随从登场顺序徽章：`stage/play_order`
            #[cfg_attr(test, serde(default = "crate::slim_schema::default_true"))]
            pub show_board_play_order: bool => [default_or: crate::slim_schema::default_true];
            /// 手牌攻防增益/减益提示：`deck/hand`、`opp/hand`
            #[cfg_attr(test, serde(default = "crate::slim_schema::default_true"))]
            pub overlay_show_stats_change: bool => [default_or: crate::slim_schema::default_true];
            /// 疫病 / 抽到时施放牌浮置牌库顶部：`deck/rows`
            #[cfg_attr(test, serde(default = "crate::slim_schema::default_true"))]
            pub overlay_show_plagues_on_top: bool => [default_or: crate::slim_schema::default_true];
            /// 我方手牌按区域顺序排列还是按费用排序：`deck/hand`
            #[cfg_attr(test, serde(default = "crate::slim_schema::default_true"))]
            pub sort_hand_by_zone_order: bool => [default_or: crate::slim_schema::default_true];
            /// 竞技场对手推测传说卡牌包展示方式：`opp/lists`、`opp`
            #[cfg_attr(test, serde(default))]
            pub opp_show_arena_legendary_buckets: hm_contract::types::OppArenaLegendaryBucketsMode => [default_or_with: (super::enums::opp_arena_legendary_buckets_mode, hm_contract::types::OppArenaLegendaryBucketsMode::default)];
            /// 计数器布局：`badges`、`tools_pop`
            #[cfg_attr(test, serde(default))]
            pub overlay_counters_layout: hm_contract::types::OverlayCountersLayout => [default_or_with: (super::enums::overlay_counters_layout, hm_contract::types::OverlayCountersLayout::default)];
            /// 独立计数器中枢缩放倍率：`badges`、`tools_pop`
            #[cfg_attr(test, serde(default = "crate::slim_schema::default_one"))]
            pub overlay_counters_hub_scale: f64 => [default_or: crate::slim_schema::default_one];
            /// 独立面板窗开关：`chime`（谁放回合提示音）、`phase`
            pub extra_windows: bool => [req];
            /// 等待卡的热键提示：`deck/waiting`
            pub hotkey_toggle_overlay: String => [req];
            /// 主播遮罩：`streamer`
            pub overlay_enabled: bool => [req];
            /// 字号：`layout`、`phase`、`tools_pop`、`arena/stage`、`stage/{mulligan, hand_markers}`
            pub overlay_font_scale: f64 => [req];
            /// 等待卡的提示次数：`deck/waiting`
            pub overlay_hints_seen: i64 => [req];
            /// 「调整」弹层：`tools_pop`
            pub overlay_opacity: f64 => [req];
            /// 落位：`layout`、`arena/stage`
            pub overlay_pos_arena: OverlayPixelPos => [req: overlay_pixel_pos];
            #[cfg_attr(test, serde(default = "hm_contract::types::OverlayPixelPos::unset"))]
            pub overlay_pos_arena_deck: OverlayPixelPos => [default_or_with: (overlay_pixel_pos, hm_contract::types::OverlayPixelPos::unset)];
            /// 独立双列计数器中枢落位：`badges`、`drag`
            #[cfg_attr(test, serde(default = "hm_contract::types::OverlayPixelPos::unset"))]
            pub overlay_pos_counters_hub: OverlayPixelPos => [default_or_with: (overlay_pixel_pos, hm_contract::types::OverlayPixelPos::unset)];
            /// 贴屏奥秘候选浮窗落位：`layout`、`drag`
            #[cfg_attr(test, serde(default = "hm_contract::types::OverlayPixelPos::unset"))]
            pub overlay_pos_secret_cands: OverlayPixelPos => [default_or_with: (overlay_pixel_pos, hm_contract::types::OverlayPixelPos::unset)];
            /// 局内发现贴牌舞台落位：`stage/discover`、`drag`
            #[cfg_attr(test, serde(default = "hm_contract::types::OverlayPixelPos::unset"))]
            pub overlay_pos_discover: OverlayPixelPos => [default_or_with: (overlay_pixel_pos, hm_contract::types::OverlayPixelPos::unset)];
            /// 落位：`layout`
            pub overlay_pos_bg: OverlayPixelPos => [req: overlay_pixel_pos];
            /// 落位：`layout`
            pub overlay_pos_deck: OverlayPixelPos => [req: overlay_pixel_pos];
            /// 落位：`layout`、`stage/mulligan`
            pub overlay_pos_mulligan: OverlayPixelPos => [req: overlay_pixel_pos];
            /// 落位：`layout`
            pub overlay_pos_opp: OverlayPixelPos => [req: overlay_pixel_pos];
            /// 落位：`layout`、`stage/hand_markers`
            pub overlay_pos_opp_hand_markers: OverlayPixelPos => [req: overlay_pixel_pos];
            /// 主播遮罩位置：`streamer`
            pub overlay_pos_streamer_mask: OverlayRatioPos => [req: overlay_ratio_pos];
            /// 主播遮罩（战棋）位置：`streamer`
            pub overlay_pos_streamer_mask_bg: OverlayRatioPos => [req: overlay_ratio_pos];
            /// 预览模式：`layout`、`phase`、`streamer`
            pub overlay_preview: bool => [req];
            /// 缩放：`layout`、`phase`、`arena/stage`、`stage/{mulligan, hand_markers}`
            pub overlay_scale: f64 => [req];
            /// 卡组面板尺寸：`layout`、`tools_pop`、`deck/header`
            pub overlay_size_deck: OverlaySize => [req: overlay_size];
            /// 对手面板尺寸：`layout`、`tools_pop`、`opp/header`
            pub overlay_size_opp: OverlaySize => [req: overlay_size];
            /// 发现区块：`hud/discover`
            pub show_discover: bool => [req];
            /// 回合秒表：`deck/turn`
            pub show_timer: bool => [req];
            /// 主播遮罩：`streamer`
            pub streamer_mask_always: bool => [req];
            /// 主播遮罩：`streamer`
            pub streamer_mode: bool => [req];
            /// 回合提示音：`chime`
            pub turn_sound: bool => [req];
            /// 回合提示音音量：`chime`
            pub turn_sound_volume: f64 => [req];
            /// 专家模式：`ctx`（`frame.expert`）
            pub ui_mode: UiMode => [req: super::enums::ui_mode];
            }
        );
    };
    (OvlHs, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `hs` 的悬浮层精简结构（契约 `HsVM` 里悬浮层读的字段）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlHs]
            {
            /// 等待卡的状态行：`deck/waiting`
            pub scene: Option<String> => [opt];
            /// 等待卡的状态行：`deck/waiting`
            pub process_running: bool => [req];
            /// 独立卡组窗就绪（谁放回合提示音）：`chime`
            pub extra_deck_window_ready: Option<bool> => [opt];
            /// 内存读卡悬停卡：`zoom`
            pub mem_reader: Option<OvlMemReader> => [opt: mem_reader];
            /// 有无炉石窗口矩形：`stage/hand_markers`
            pub hs_window: Option<OvlHsWindow> => [opt: hs_window];
            /// 独立竞技场窗三选一候选卡表：`arena/list`（只读 `cards`，见 [`OvlArenaOffer`]）
            pub arena_offer: Option<OvlArenaOffer> => [opt: arena_offer];
            /// 独立竞技场窗重抽参考卡表：`arena/list`（只读 `cards`，见 [`OvlArenaRedraft`]）
            pub arena_redraft: Option<OvlArenaRedraft> => [opt: arena_redraft];
            }
        );
    };
    (OvlMemReader, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `hs.memReader` 的悬浮层精简结构（悬停卡与竞技场当前可见候选）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlMemReader]
            {
            /// 炉石窗口当前悬停卡：`zoom`（内存读卡悬停协同高亮）
            pub hover_card_id: Option<String> => [opt];
            pub arena_choices: Option<Vec<String>> => [opt];
            pub arena_package_popup: Option<Vec<String>> => [opt];
            pub hover_context: Option<hm_contract::types::CardQueryContext> => [opt: card_query_context];
            pub hover_anchor: Option<[f64; 2]> => [opt];
            }
        );
    };
    (OvlHsWindow, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `hs.hsWindow` 的悬浮层精简结构：悬浮层只看有无（`stage/hand_markers`），不读任何字段。对象照收、`null` / 缺键为
                /// `None`，与契约 `Option<HsWindowVM>` 的「有无」相同。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlHsWindow]
            {

            }
        );
    };
    (OvlGame, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `game` 的悬浮层精简结构（契约 `GameVM` 里悬浮层读的字段）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlGame]
            {
            /// 对局中：`chime`、`hotkey`、`layout`、`streamer`、`deck/turn`、`hud/hp`
            pub in_game: bool => [req];
            /// 当前 / 上回合动态牌池的失效边界：`zoom`
            pub turn: i64 => [req];
            /// 我方回合：`chime`、`deck/turn`
            pub my_turn: bool => [req];
            /// 卡组面板标题回退的模式名：`deck/header`
            pub game_type: Option<String> => [opt];
            /// `deck/header`
            pub format_type: Option<String> => [opt];
            /// `deck/header`
            pub my_class: Option<String> => [opt];
            /// 结算结果：`deck/turn`
            pub result: Option<String> => [opt];
            /// 回合秒表：`deck/turn`
            pub turn_started_at: Option<i64> => [opt];
            /// 先后手：`deck/header`
            pub coin_play: Option<CoinPlay> => [opt: super::enums::coin_play];
            /// 血量胶囊：`hud/hp`（以下 16 项同）
            pub my_hero_hp: Option<i64> => [opt];
            pub my_hero_max_hp: Option<i64> => [opt];
            pub my_hero_armor: Option<i64> => [opt];
            pub opp_hero_hp: Option<i64> => [opt];
            pub opp_hero_max_hp: Option<i64> => [opt];
            pub opp_hero_armor: Option<i64> => [opt];
            pub my_hero_keywords: Option<Vec<hm_contract::types::UiText>> => [opt: ui_texts];
            pub opp_hero_keywords: Option<Vec<hm_contract::types::UiText>> => [opt: ui_texts];
            pub my_mana: Option<i64> => [opt];
            pub opp_mana: Option<i64> => [opt];
            pub my_mana_max: Option<i64> => [opt];
            pub opp_mana_max: Option<i64> => [opt];
            pub my_hero_atk: Option<i64> => [opt];
            pub opp_hero_atk: Option<i64> => [opt];
            pub my_spell_power: Option<i64> => [opt];
            pub opp_spell_power: Option<i64> => [opt];
            /// 法术伤害倍数（2^k，k ≥ 1 才给）：`hud/hp`
            pub my_spell_power_double: Option<i64> => [opt];
            pub opp_spell_power_double: Option<i64> => [opt];
            /// 回合秒表：`deck/turn`；热键：`hotkey`；卡牌详情的查询上下文：`zoom`
            pub match_started_at: Option<i64> => [opt];
            /// 竞技场局：`deck/header`
            pub is_arena: Option<bool> => [opt];
            /// 主播遮罩到点：`streamer`
            pub streamer_mask_until: Option<i64> => [opt];
            }
        );
    };
    (OvlOpp, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `opp` 的悬浮层精简结构（契约 `OppVM` 里悬浮层读的字段）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlOpp]
            {
            /// 根与职业点的 `data-klass`：`opp`
            pub klass: Option<String> => [opt];
            /// 血量胶囊的手牌数：`hud/hp`
            pub hand_size: i64 => [req];
            /// 血量胶囊的牌库数：`hud/hp`
            pub deck_count: i64 => [req];
            /// 已打出：`opp/lists`、`opp`
            pub played: Vec<OppCardVM> => [req: super::cards::played_cards];
            /// 衍生：`opp/lists`、`opp`
            pub summoned: Vec<OppSummonedVM> => [req: super::cards::summoned_cards];
            /// 手牌：`opp/hand`、`opp`、`stage/hand_markers`
            pub hand: Vec<OppHandCardVM> => [req: super::cards::opp_hands];
            /// 导入卡组行：`opp/guess`、`opp`
            pub deck: Vec<CardVM> => [req: super::cards::cards];
            /// `opp/guess`、`opp`
            pub deck_imported: bool => [req];
            /// 导入卡组行的可信态：`opp/guess`
            pub deck_model_reliable: bool => [req];
            /// 原型推测行：`opp/guess`、`opp`
            pub guess: Option<Vec<OppGuessCardVM>> => [opt: super::cards::guess_cards];
            /// 牌库已知牌：`opp/lists`、`opp`
            pub deck_known: Vec<DeckKnownCardVM> => [req: super::cards::deck_known_cards];
            /// 竞技场卡包提示：`opp/lists`、`opp`
            pub arena_package_hints: Option<Vec<ArenaPackageHintVM>> => [opt: super::cards::arena_packages];
            /// 竞技场云端推测传说卡牌包：`opp/lists`、`opp`
            #[cfg_attr(test, serde(default))]
            pub arena_legendary_buckets: Option<Vec<ArenaLegendaryBucketVM>> => [opt: super::cards::arena_legendary_buckets];
            /// 导入卡组行的概率列：`opp/guess`
            #[cfg_attr(test, serde(default))]
            pub odds_column: Option<bool> => [opt];
            }
        );
    };
    (OvlDeck, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `deck` 的悬浮层精简结构（包含底栏的牌库与手牌汇总）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlDeck]
            {
            /// 卡组面板标题：`deck/header`
            pub name: String => [req];
            /// 底栏剩余张数：`deck/footer`
            pub total_remaining: i64 => [req];
            /// 底栏和手牌分区的当前手牌总数。
            pub hand_size: i64 => [req];
            pub hand: Option<Vec<hm_contract::types::OwnHandCardVM>> => [opt: super::cards::own_hand_cards];
            /// 主列表：`deck`、`deck/rows`、`deck/footer`
            pub cards: Vec<CardVM> => [req: super::cards::cards];
            /// 衍生行：`deck`、`deck/rows`
            pub created_cards: Vec<CreatedCardVM> => [req: super::cards::created_cards];
            /// 未知行：`deck`、`deck/rows`
            pub unknown_count: i64 => [req];
            /// 备牌区：`deck`、`deck/rows`
            pub sideboards: Vec<SideboardGroupVM> => [req: super::cards::sideboards];
            /// DK 符文：`deck/header`
            pub runes: Option<DeckRunes> => [opt: deck_runes];
            /// 战绩 chip：`deck/header`
            pub record: Option<DeckRecord> => [opt: deck_record];
            /// 牌库顶已知：`deck`、`deck/known`
            pub top_known: Vec<DeckKnownCardVM> => [req: super::cards::deck_known_cards];
            /// 牌库底已知：`deck`、`deck/known`
            pub bottom_known: Vec<DeckKnownCardVM> => [req: super::cards::deck_known_cards];
            /// 模型失真（撤概率列）：`deck/rows`
            pub model_tainted: Option<bool> => [opt];
            /// 概率列：`deck/rows`
            pub odds_column: Option<bool> => [opt];
            /// meta 提示：`deck/rows`
            pub meta_notes: Option<MetaNotesVM> => [opt: meta_notes];
            /// 选卡组弹层「当前那套」：`tools_pop`
            #[cfg_attr(test, serde(default))]
            pub lib_deck_id: Option<String> => [opt];
            }
        );
    };
    (OvlBg, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `bg` 的悬浮层精简结构（契约 `BgVM` 里悬浮层读的字段；战棋面板其余内容读宿主 `BgPanelVM`）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlBg]
            {
            /// 英雄表：`bg`、`bg/heroes`（见 [`OvlBgHero`]）
            pub heroes: Vec<OvlBgHero> => [req: bg_heroes];
            /// 畸变：`bg/env`
            pub anomaly: Option<BgCardRefVM> => [opt: bg_card_ref];
            /// 我方饰品：`bg/env`
            pub my_trinkets: Option<Vec<BgCardRefVM>> => [opt: bg_card_refs];
            /// 将成三连：`bg/env`
            pub triples_near: Option<Vec<BgCardRefVM>> => [opt: bg_card_refs];
            /// 上一场战斗我方盘面：`bg/combat`
            pub my_combat_board: Option<BgBoardSnapVM> => [opt: bg_board_snap];
            /// 双打两队盘面：`bg/combat`
            pub duo_boards: Option<BgDuoBoardsVM> => [opt: bg_duo_boards];
            }
        );
    };
    (OvlArenaOffer, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `hs.arenaOffer` 的悬浮层精简结构：独立竞技场窗只读三选一候选卡表（`arena/list`）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlArenaOffer]
            {
            pub cards: Vec<OvlOfferCard> => [req: ovl_offer_cards];
            }
        );
    };
    (OvlOfferCard, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `hs.arenaOffer.cards[]` 的悬浮层精简结构（契约 `ArenaOfferCard` 里 `arena/list` 候选行读的字段）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlOfferCard]
            {
            pub card_id: String => [req];
            pub name: String => [req];
            pub cost: i64 => [req];
            pub rarity: Option<String> => [opt];
            pub wr: Option<f64> => [opt];
            pub wr_tone: Option<WrTone> => [opt: super::enums::wr_tone];
            pub recommended: Option<bool> => [opt];
            pub is_package_card: Option<bool> => [opt];
            }
        );
    };
    (OvlArenaRedraft, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `hs.arenaRedraft` 的悬浮层精简结构：独立竞技场窗只读重抽参考卡表（`arena/list`）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlArenaRedraft]
            {
            pub cards: Vec<OvlRedraftCard> => [req: ovl_redraft_cards];
            }
        );
    };
    (OvlRedraftCard, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `hs.arenaRedraft.cards[]` 的悬浮层精简结构（契约 `ArenaRedraftCardVM` 里 `arena/list` 重抽行读的字段）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlRedraftCard]
            {
            pub card_id: String => [req];
            pub name: String => [req];
            pub cost: i64 => [req];
            pub replace_count: Option<i64> => [opt];
            pub rarity: Option<String> => [opt];
            pub wr_tone: Option<hm_contract::types::WrTone> => [opt: super::enums::wr_tone];
            pub unredraftable: Option<bool> => [opt];
            }
        );
    };
    (OvlBgHero, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `bg.heroes[]` 的悬浮层精简结构（契约 `BgHeroVM` 里英雄行 / 盘面提示在宿主 `BgPanelVM` 之外还读的几项：
                /// `bg`、`bg/heroes`）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlBgHero]
            {
            pub hero_card_id: String => [req];
            pub name: String => [req];
            pub tech_level: Option<i64> => [opt];
            pub place: Option<i64> => [opt];
            pub is_mine: Option<bool> => [opt];
            pub is_next_opponent: Option<bool> => [opt];
            pub last_board: Option<Vec<BgBoardCardVM>> => [opt: bg_board_cards];
            pub boards: Option<Vec<BgBoardSnapVM>> => [opt: bg_board_snaps];
            pub is_teammate: Option<bool> => [opt];
            }
        );
    };
    (OvlBoard, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `board` 的悬浮层精简结构（随从入场序：`hud/play_order`）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlBoard]
            {
            pub mine: Vec<OvlBoardMinion> => [req: board_minions];
            pub opp: Vec<OvlBoardMinion> => [req: board_minions];
            }
        );
    };
    (OvlBoardMinion, $mode:ident [$($args:tt)*]) => {
        $crate::slim_schema::slim_fields!(@$mode [$($args)*]
            [
                /// `board.mine[]` / `board.opp[]` 的悬浮层精简结构（契约 `BoardMinionVM` 里随从入场序读的字段：关键词读宿主拼好的
                /// 文案、身材读 `atkHp`，逐项布尔不读：`hud/play_order`）。
                #[derive(Debug, Clone, PartialEq, Default)]
                #[cfg_attr(test, derive(serde::Serialize, Deserialize))]
                #[cfg_attr(test, serde(rename_all = "camelCase"))]
            ]
            [pub struct OvlBoardMinion]
            {
            pub entity_id: i64 => [req];
            pub assemble: Option<hm_contract::types::AssembleComponentVM> => [opt: super::cards::assemble_component];
            shared [card_head] {
                pub card_id: String;
                pub name: String;
                pub cost: i64;
            }
            pub play_index: i64 => [req];
            pub titan_used: Option<i64> => [opt];
            /// 技能总数（古神 4；缺省按泰坦 3）
            #[cfg_attr(test, serde(default))]
            pub titan_max: Option<i64> => [opt];
            #[cfg_attr(test, serde(default))]
            pub atk_hp: Option<String> => [opt];
            #[cfg_attr(test, serde(default))]
            pub keywords: Option<Vec<hm_contract::types::UiText>> => [opt: super::overlay_frame::ui_texts];
            }
        );
    };
}

pub(crate) use {slim_fields, slim_schema};
