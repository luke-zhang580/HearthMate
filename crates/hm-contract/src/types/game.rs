//! 对局态：酒馆战棋视图模型、先后手与不支持的模式、对局视图模型、发现、连胜与会话回顾。

use super::*;

/* ═════════════════════════ 酒馆战棋 ═════════════════════════ */

contract! {
    /// 酒馆战棋面板；非战棋对局为 null。
    pub struct BgVM {
        pub heroes: Vec<BgHeroVM>,
        /// 上次战斗开始时我方场上随从快照
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_combat_board: Option<BgBoardSnapVM>,
        /// Duo 队友与对方队友的冻结盘面
        #[serde(skip_serializing_if = "Option::is_none")]
        pub duo_boards: Option<BgDuoBoardsVM>,
        /// 本局异常（开局进入 PLAY/SETASIDE 的异常实体）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub anomaly: Option<BgCardRefVM>,
        /// 我方已获得饰品
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_trinkets: Option<Vec<BgCardRefVM>>,
        /// 本局已见随从种族集合（渐进近似）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub seen_races: Option<Vec<String>>,
        /// 本局可用部落（内存侧车 GameState.AvailableRaces；日志侧不提供，侧车关闭时缺省）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub available_races: Option<Vec<String>>,
        /// 差一张三连（场+手，不含商店）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub triples_near: Option<Vec<BgCardRefVM>>,
        /// 当前金币（RESOURCES，仅战棋）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gold: Option<i64>,
        /// 下回合金币净调整：`BACON_PLAYER_EXTRA_GOLD_NEXT_TURN` − `BACON_PLAYER_OVERDRAWN_GOLD_NEXT_TURN`（两个都没有时缺省）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gold_next: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub blood_gem_atk: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub blood_gem_health: Option<i64>,
        /// 本地玩家神祇总身材（非加成）；日志尚未提供时缺省。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub deity_atk: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub deity_health: Option<i64>,
        /// 本局英雄有效生命曲线（按回合）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hp_curve: Option<Vec<BgHpCurvePointVM>>,
        /// 酒馆商店随从：商店阶段座位新进 PLAY 的随从；内存侧车读到商店时以内存为准
        #[serde(skip_serializing_if = "Option::is_none")]
        pub shop: Option<Vec<CardLiteVM>>,
        /// Observed tavern positions in board order, available only during recruit.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub shop_slots: Option<Vec<crate::bg::BgShopSlotVM>>,
        /// 官方榜命中的对手 MMR；未命中或缺网缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_mmr: Option<Vec<BgOppMmrVM>>,
        /// 英雄选择阶段的候选英雄（叠云端 avgPlace/top4/top1）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_picks: Option<Vec<BgHeroPickVM>>,
        /// 饰品 / 黑暗赠礼选择时刻的候选与统计；选择窗口关闭即缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub offer: Option<BgOfferVM>,
        /// Duo 局（名次是队伍名次、前二为胜）；单人局缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_duo: Option<bool>,
    }
}

/* ═════════════════════════ 对局 / 发现 / 会话 ═════════════════════════ */

/// `GameVM.coinPlay` / `MatchRecord.coinPlay`：开局先后手。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoinPlay {
    /// 后手（拿到硬币）
    #[serde(rename = "coin")]
    Coin,
    /// 先手
    #[serde(rename = "play")]
    Play,
}

/// `GameVM.unsupportedMode`：日志无法完整跟踪的模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnsupportedMode {
    #[serde(rename = "mercenaries")]
    Mercenaries,
    /// 构筑双人模式（`GT_HEARTHSTONE_DUOS_*`，37.0 预埋；只做兜底：不记战绩、告警行提示）
    #[serde(rename = "duos")]
    Duos,
}

contract! {
    /// 对局总览。
    pub struct GameVM {
        pub in_game: bool,
        pub turn: i64,
        pub my_turn: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub game_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub format_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_class: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub result: Option<String>,
        /// 当前回合开始墙钟时间（epoch ms）；catchup / 非对局时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub turn_started_at: Option<i64>,
        /// 思考秒数（可能是小数，故 f64）
        pub my_think_sec: f64,
        pub opp_think_sec: f64,
        /// 开局先后手；调度窗口未看全手牌时缺省，不猜
        #[serde(skip_serializing_if = "Option::is_none")]
        pub coin_play: Option<CoinPlay>,
        /// STEP=BEGIN_MULLIGAN 期间为 true；进入 MAIN_* 回合后清除
        #[serde(skip_serializing_if = "Option::is_none")]
        pub during_mulligan: Option<bool>,
        /// The local player has submitted their opening-hand choice.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mulligan_submitted: Option<bool>,
        /// 本局 pending 事件缓冲曾溢出丢最旧
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pending_overflow: Option<bool>,
        /// 本局 localPlayer 至今未解析
        #[serde(skip_serializing_if = "Option::is_none")]
        pub local_unresolved: Option<bool>,
        /// 日志无法完整跟踪的模式；有值时 UI 只提示、不造假面板
        #[serde(skip_serializing_if = "Option::is_none")]
        pub unsupported_mode: Option<UnsupportedMode>,
        /// 构筑英雄剩余生命（HEALTH−DAMAGE）；战棋或缺标签缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero_hp: Option<i64>,
        /// 构筑英雄当前生命上限（HEALTH），包含增减上限效果；未知时缺省，不猜 30。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero_max_hp: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero_armor: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero_hp: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero_max_hp: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero_armor: Option<i64>,
        /// Keywords currently granted to the active heroes (including assembled passives).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_hero_keywords: Option<Vec<UiText>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_hero_keywords: Option<Vec<UiText>>,
        /// 构筑剩余法力（RESOURCES − RESOURCES_USED）；战棋走金币，不填
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_mana: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_mana: Option<i64>,
        /// 本回合法力水晶数（RESOURCES）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_mana_max: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_mana_max: Option<i64>,
        /// 构筑英雄当前攻击（武器 + 增益）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero_atk: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero_atk: Option<i64>,
        /// 当前法术伤害（CURRENT_SPELLPOWER）；法伤翻倍层数不知道时不给
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_spell_power: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_spell_power: Option<i64>,
        /// 法术伤害翻倍的倍数（2^`SPELLPOWER_DOUBLE`，翻倍时才给）：乘的是整次法术伤害，与合计分开显示
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_spell_power_double: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_spell_power_double: Option<i64>,
        /// 本局开始墙钟（epoch ms）；catchup / 非对局时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub match_started_at: Option<i64>,
        /// 本局打出序列已超长被截断。
        ///
        /// 用 `Option<bool>` 表达「缺省 / true」，写入方只许写 `Some(true)`。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub play_timeline_truncated: Option<bool>,
        /// 当前是竞技场局（`GT_ARENA` / `GT_UNDERGROUND_ARENA`，渲染层 `isArenaGameType` 的宿主版，
        /// 卡组名为空时按它回退到 `gt.<gameType>`）。帧装配时由 `hm-app` 叠上，只写 `Some(true)`，否则缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_arena: Option<bool>,
        /// 主播遮罩主贴片（默认档）的收起时刻（epoch ms，宿主墙钟）：主播模式开着且对局中才给。
        /// 起点取本局开始与对局中途打开主播模式两者较晚的那个，加 20 秒；渲染层 now 小于它即在窗口内，
        /// 到点自己挂定时器收起（常驻档与预览不看它）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub streamer_mask_until: Option<i64>,
    }
}

contract! {
    /// The gift paired with one specific minion in a Dark Gift choice.
    pub struct DiscoverGiftVM {
        pub entity_id: i64,
        pub card_id: String,
        pub name: String,
        pub cost: i64,
    }
}

contract! {
    /// 发现/选择助手的一个候选。
    pub struct DiscoverCardVM {
        /// Entity shown in this row. The gift option keeps its own entity ID.
        pub entity_id: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub dark_gift: Option<DiscoverGiftVM>,
        /// 1 = trigger half, 2 = effect half; absent for ordinary choices.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub assemble_half: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub assemble_selected: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub assemble_hovered: Option<bool>,
        /// Actual assembled text, or the offered half only; never a predicted combination.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub assemble: Option<AssembleComponentVM>,
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        /// This card appeared in Firestone's observed Arena Discover samples.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub in_arena_pool: Option<bool>,
        /// Build number attached to the Discover sample, independent of drawn win rate.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub arena_discover_sample_patch: Option<i64>,
        /// Drawn win rate, 0–100, for the current game mode.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_n: Option<i64>,
        /// Arena drawn win rate minus the matching class baseline, in percentage points.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub arena_drawn_delta: Option<f64>,
        /// The Arena rate uses the same mode's all-class table.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub arena_drawn_global: Option<bool>,
        /// 当前对局状态下该发现候选的主动条件已满足时的原因文案。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub condition_ready: Option<crate::presentation::UiText>,
        /// 与当前模式基准胜率的百分点差值（正负号展示）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub wr_delta: Option<f64>,
    }
}

contract! {
    /// 发现/三选面板。
    pub struct DiscoverVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub source_name: Option<String>,
        pub cards: Vec<DiscoverCardVM>,
    }
}

/// `SessionRecapVM.streak.result` / `MatchSummary.streak.result`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StreakResult {
    #[default]
    #[serde(rename = "WON")]
    Won,
    #[serde(rename = "LOST")]
    Lost,
}

contract! {
    /// 连胜 / 连败（`SessionRecapVM.streak` / `MatchSummary.streak` 的内联对象）。
    pub struct StreakVM {
        pub result: StreakResult,
        pub count: i64,
    }
}

contract! {
    /// 今日会话摘要。
    pub struct SessionRecapVM {
        // wins / losses / tied / streak 只算非战棋局（战棋前四不算胜）；战棋看 bg* / bgDuo*。
        // 当天只打了战棋时三者全 0，界面走空态、只显示战棋指标。
        pub wins: i64,
        pub losses: i64,
        pub tied: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub streak: Option<StreakVM>,
        pub bg_games: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_avg_place: Option<f64>,
        /// 今日名次墙：下标 0=第1名 次数，长度最多 8
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_places: Option<Vec<i64>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_top1: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_top4: Option<i64>,
        /// 今日首末局官方/内存段位差；缺样本缺省。可正可负，故有符号
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_rating_delta: Option<i64>,
        /// 上面的 bg* 只算单人局；Duo（名次 1–4、独立的 Duo 分）另起一桶，没有 Duo 局时全部缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo_games: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo_avg_place: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo_top1: Option<i64>,
        /// Duo 以前二为胜
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo_top2: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo_rating_delta: Option<i64>,
        /// 今日 Duo 名次墙，下标 0 = 第 1 名，长度 4；没有 Duo 局时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bg_duo_places: Option<Vec<i64>>,
    }
}
