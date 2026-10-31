//! 留牌建议、调度记录及统计契约；实时舞台和战绩页共用。

use serde::{Deserialize, Serialize};

use crate::macros::contract;

/// `MatchMulliganCard.advice`：调度那一刻云端留牌数据给出的建议。
///
/// 口径与悬浮层留牌徽章同源（`src/shared/overlay/panel.ts` 的 `mullKeepTone` /
/// `mullKeepAdviceTrusted`）：留牌率 ≥55 建议留、≤45 建议换、其余中性；数据不可信（演示样本 /
/// 跨原型聚合 / 未标可靠 / 无样本数 / 非切片补回）时不给建议。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum MulliganAdvice {
    #[serde(rename = "keep")]
    Keep,
    #[serde(rename = "swap")]
    Swap,
    #[serde(rename = "mid")]
    Mid,
}

contract! {
    /// 调度记录里的一张牌（WP-4B，F1-02）。
    pub struct MatchMulliganCard {
        pub card_id: String,
        /// 写入战绩时解析好的卡名（同 `MatchPlayedCard.name`）
        pub name: String,
        /// 只在 `initial` 里填：调度时的云端建议；没有可信建议时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub advice: Option<MulliganAdvice>,
    }
}

contract! {
    /// 我方调度记录（WP-4B，F1-02）：`MatchRecord.mulligan`。
    ///
    /// 列表都不含幸运币（后手由 `coin` 表达）；同名多张各占一项。
    pub struct MatchMulligan {
        /// 调度前的起手，按发牌顺序
        pub initial: Vec<MatchMulliganCard>,
        /// 换掉的牌（`initial` 的子序列）
        pub replaced: Vec<MatchMulliganCard>,
        /// 调度后的手牌：留下的起手 + 换入的牌
        #[serde(rename = "final")]
        pub final_hand: Vec<MatchMulliganCard>,
        /// 后手（拿到幸运币）
        pub coin: bool,
    }
}

contract! {
    /// 留牌统计里的一张牌（WP-4B，F1-02）。
    ///
    /// 「次数」按起手里的每一张算（起手两张同名是两次决策）；「胜率」按局算：
    /// 这一局至少留下一张即算「留下的局」，出现在起手却一张没留算「换掉的局」。平局不进分母。
    pub struct MulliganCardStat {
        pub card_id: String,
        pub name: String,
        /// 在起手里出现的张次
        pub offered: i64,
        /// 留下的张次
        pub kept: i64,
        /// 留下的局里赢的局数
        pub kept_wins: i64,
        /// 留下且分出胜负的局数
        pub kept_decided: i64,
        /// 换掉的局里赢的局数
        pub replaced_wins: i64,
        /// 换掉且分出胜负的局数
        pub replaced_decided: i64,
        /// 有「建议留 / 建议换」的决策张次（中性不计）
        pub advice_n: i64,
        /// 其中与建议一致的张次
        pub advice_agree: i64,
        /// `kept_decided` 达到样本下限（`MulliganSummary.minSample`）；否则界面灰显「样本不足」
        pub reliable: bool,
        /// 留牌率 `kept / offered`，0–100 整数（r10 补缺，TS `mulligan.ts` 的 `pctOrNull`；`get-match-summary`
        /// 回包附上，下同）；分母为 0 时缺省（写「—」）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub keep_rate: Option<i64>,
        /// 留下时胜率 `keptWins / keptDecided`；分母为 0 时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub kept_wr: Option<i64>,
        /// 换掉时胜率 `replacedWins / replacedDecided`；分母为 0 时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub replaced_wr: Option<i64>,
        /// 与建议一致率 `adviceAgree / adviceN`；没有建议（`adviceN = 0`）时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub advice_rate: Option<i64>,
    }
}

contract! {
    /// 留牌统计的一组：一套卡组 × 一个对阵职业（WP-4B，F1-02）。
    pub struct MulliganGroupStat {
        /// 卡组键：牌表指纹（与 `MatchSummary.byDeckList` 同键）；没有卡组码的对局归 `_`
        pub deck_key: String,
        /// 该卡组最近一局的卡组名
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub deck_name: Option<String>,
        /// 该卡组最近一局的我方职业
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_class: Option<String>,
        /// 对阵职业；缺省 = 全部对手（同卡组各职业的合计行）；职业未知记 `_`
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_class: Option<String>,
        /// 带调度记录的局数
        pub games: i64,
        pub wins: i64,
        /// 分出胜负的局数
        pub decided: i64,
        /// 全组有建议的决策张次 / 与建议一致的张次
        pub advice_n: i64,
        pub advice_agree: i64,
        /// `decided` 达到样本下限
        pub reliable: bool,
        /// 按起手张次降序
        pub cards: Vec<MulliganCardStat>,
        /// 胜率 `wins / decided`，0–100 整数（r10 补缺，TS `renderGroupLine`；`get-match-summary` 回包附上）；
        /// 没有分出胜负的局时缺省（写「—」）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub win_rate: Option<i64>,
        /// 全组与建议一致率 `adviceAgree / adviceN`；没有建议时缺省（写「没有可对比的云端建议」）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub advice_rate: Option<i64>,
    }
}

contract! {
    /// 留牌统计（WP-4B，F1-02）：`MatchSummary.mulligan`。
    pub struct MulliganSummary {
        /// 筛选范围内带调度记录的局数
        pub games: i64,
        /// 样本下限（局，分出胜负的）：低于它的行 `reliable = false`
        pub min_sample: i64,
        /// 按局数降序；同一卡组的「全部对手」行排在该卡组各职业行之前
        pub groups: Vec<MulliganGroupStat>,
    }
}

contract! {
    /// 单局「留牌对比」里的一张起手（WASM 批 2；TS `src/shared/matchInsights.ts` 的 `mulliganDecisions`）。
    pub struct MulliganDecisionVM {
        pub card_id: String,
        pub name: String,
        /// 留下（同名多张时前面的先记为换掉，换掉的张数与 `replaced` 一致）
        pub kept: bool,
        /// 调度时的云端建议；没有可信建议时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub advice: Option<MulliganAdvice>,
        /// 与建议一致：建议留且留下 / 建议换且换掉；中性或无建议时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub agree: Option<bool>,
    }
}

contract! {
    /// 单局「留牌对比」（WASM 批 2；TS `matchInsights.ts` 的 `mulliganDecisions` / `mulliganDrawn` /
    /// `mulliganAdviceAgreement`）：`get-match-detail` 的明细（`MatchDetailReply.mulliganView`）由宿主从
    /// `MatchRecord.mulligan` 派生附上；起手为空（旧记录 / 战棋）时整项缺省。
    pub struct MatchMulliganViewVM {
        /// 起手逐张，按发牌顺序
        pub decisions: Vec<MulliganDecisionVM>,
        /// 换入的牌：调度后手牌减去留下的起手（多重集差，保序）
        pub drawn: Vec<MatchMulliganCard>,
        /// 与建议一致的张次
        pub advice_agree: i64,
        /// 有「建议留 / 建议换」的张次（中性不计）；0 时不写这一句
        pub advice_n: i64,
    }
}
