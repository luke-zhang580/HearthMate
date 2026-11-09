//! 对局回放（逐回合双方与战棋快照）与环境卡组列表。

use super::*;

/* ═════════════════════════ 回放与环境卡组 ═════════════════════════ */
//
// 两条新 IPC 的返回体，不进 `AppState`：
// - `get-match-replay`：本机保存的 Power.log 片段（`<userData>/replays/`）经 hm-core 重放出的
//   逐回合快照 + 文字战报（`hm_core::replay`）；
// - `get-meta-decks`：Firestone 公开统计里的环境卡组（云统计开关下）。

contract! {
    /// 回放快照里的一张牌（打出的牌 / 场上随从 / 战棋阵容）。
    pub struct ReplayCardVM {
        pub card_id: String,
        pub name: String,
        /// 随从攻击（场上 / 阵容才有）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub atk: Option<i64>,
        /// 随从剩余生命（HEALTH − DAMAGE）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
    }
}

contract! {
    /// 回放：一方在某回合结束时的状态（构筑）。
    pub struct ReplaySideVM {
        /// 英雄剩余生命（HEALTH − DAMAGE，不含护甲）；缺标签时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_hp: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_armor: Option<i64>,
        /// 手牌张数
        pub hand: i64,
        /// 牌库张数
        pub deck: i64,
        /// 法力水晶（RESOURCES）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mana_max: Option<i64>,
        /// 回合末场上随从（入场序）
        pub board: Vec<ReplayCardVM>,
        /// 本回合打出的牌（按打出顺序；只在行动方一侧有值）
        pub played: Vec<ReplayCardVM>,
    }
}

contract! {
    /// 回放：战棋一轮（商店 + 战斗）结束时的我方状态。
    pub struct ReplayBgVM {
        /// 剩余生命（不含护甲）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub armor: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tech_level: Option<i64>,
        /// 当时的排行榜名次
        #[serde(skip_serializing_if = "Option::is_none")]
        pub place: Option<i64>,
        /// 本轮战斗开始时的我方阵容
        pub board: Vec<ReplayCardVM>,
        /// 本轮交手的对手英雄名
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opponent: Option<String>,
    }
}

contract! {
    /// 回放的一个快照：构筑是一个日志回合（半回合）结束时，战棋是一轮结束时。
    pub struct ReplayTurnVM {
        /// 日志 TURN（构筑是半回合计数；战棋是本轮战斗的 TURN）
        pub turn: i64,
        /// 游戏回合（双方各走一次 = 1；战棋 = 第几轮）
        pub round: i64,
        /// 本回合行动方（战棋恒 `me`）
        pub side: MatchSide,
        pub me: ReplaySideVM,
        pub opp: ReplaySideVM,
        /// 战棋专有部分；构筑缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg: Option<ReplayBgVM>,
    }
}

contract! {
    /// `get-match-replay` 的回放体：本机保存的 Power.log 片段经 hm-core 重放得出。
    pub struct MatchReplayVM {
        pub bg_mode: bool,
        pub turns: Vec<ReplayTurnVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub game_type: Option<String>,
        /// `WON` / `LOST` / `TIED`；片段里没有结算时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub result: Option<String>,
        /// 战棋最终名次
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_place: Option<i64>,
        /// 片段保存时超出上限被截断（后半局缺失）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub truncated: Option<bool>,
        /// 快照数到了上限，之后的回合没有列出
        #[serde(skip_serializing_if = "Option::is_none")]
        pub turns_capped: Option<bool>,
        /// 重放的日志行数
        pub lines: i64,
        /// 文字战报（本地逐回合叙述，不含 AI；按界面语言）
        pub report: Vec<String>,
    }
}

contract! {
    /// 环境卡组一条（`get-meta-decks`；Firestone 公开统计）。
    pub struct MetaDeckVM {
        pub deck_code: String,
        /// 大写职业码（与 `MatchRecord.myClass` 同口径，如 `DEATHKNIGHT`）
        pub klass: String,
        /// 上游原型 id；缺省为 0
        pub archetype_id: i64,
        /// 上游原型名（英文短名，如 `dragon-warrior`）；缺省为空串
        pub archetype_name: String,
        /// 胜率 0–100
        pub winrate: f64,
        /// 场次
        pub games: i64,
    }
}

contract! {
    /// `get-meta-decks` 的返回体（`ok: true` 时的 `data`）。
    pub struct MetaDecksVM {
        pub decks: Vec<MetaDeckVM>,
        /// `standard` / `wild`
        pub format: String,
        /// 段位切片（云统计设置里的构筑段位）
        pub rank: String,
        /// 时间窗切片（云统计设置里的构筑时间窗）
        pub time: String,
        /// 数据源自报的更新时间（epoch ms）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub updated_at: Option<i64>,
        /// 本地抓取 / 缓存落盘时间（epoch ms）
        pub fetched_at: i64,
        /// 网络失败、用的是过期缓存
        pub stale: bool,
        /// 数据来源标注（恒 `firestone`，界面按它写出处与「未获授权、仅供个人使用」）
        pub source: String,
    }
}
