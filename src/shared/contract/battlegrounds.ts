// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 酒馆战棋：英雄行、阵容、面板与随从池

import type { CardLiteVM } from './cards.js';

export type BgBoardCardVM = { cardId: string, name: string, 
/**
 * 费用（必填；战绩快照里同名字段是可选）
 */
cost: number, atk?: number, health?: number, };

export type BgBoardSnapVM = { turn: number, cards: Array<BgBoardCardVM>, };

export type BgDuoBoardVM = { heroCardId?: string, heroName?: string, board: BgBoardSnapVM, };

export type BgCardRefVM = { cardId: string, name: string, };

export type BgDuoBoardsVM = { myTeammate?: BgDuoBoardVM, oppTeammate?: BgDuoBoardVM, };

export type BgHpCurvePointVM = { turn: number, mine: number, opp?: number, };

export type BgOppMmrVM = { name: string, rating: number, rank?: number, 
/**
 * B9：只按 `#` 前昵称匹配上，UI 必须标「疑似」
 */
approx?: boolean, };

export type BgTierUpVM = { tier: number, turn: number, };

export type BgHeroPickVM = { heroCardId: string, name: string, 
/**
 * Firestone 公开统计：场均名次（可选）
 */
avgPlace?: number, 
/**
 * Firestone 公开统计：前四率百分比 0–100（可选）
 */
top4Pct?: number, 
/**
 * Firestone 公开统计：冠军率百分比 0–100（可选）
 */
top1Pct?: number, 
/**
 * Firestone 公开统计样本量
 */
cloudN?: number, };

export type BgHeroVM = { heroCardId: string, name: string, 
/**
 * 展示用剩余生命（HEALTH − DAMAGE，不含护甲）
 */
health: number, armor: number, techLevel?: number, place?: number, 
/**
 * 当前本地玩家；用于重摆时选择正确英雄/等级/生命
 */
isMine?: boolean, isNextOpponent?: boolean, isLastCombatOpponent?: boolean, lastBoard?: Array<BgBoardCardVM>, 
/**
 * 与该英雄的交手阵容历史（最近若干次）
 */
boards?: Array<BgBoardSnapVM>, 
/**
 * 该英雄已获得的饰品（若日志可见）
 */
trinkets?: Array<BgCardRefVM>, 
/**
 * 酒馆升级时机（等级升高时的回合）
 */
tierUps?: Array<BgTierUpVM>, avgPlace?: number, top4Pct?: number, top1Pct?: number, cloudN?: number, 
/**
 * Duo：我方队友那一行（IR-B-07）
 */
isTeammate?: boolean, };

export type BgOfferKind = "trinket" | "darkGift";

export type BgOfferCandidateVM = { cardId: string, name: string, 
/**
 * 统计口径 id：饰品 = 饰品 cardId；黑暗赠礼 = 礼品法术 cardId（识别不出时缺省）
 */
statId?: string, 
/**
 * 黑暗赠礼：礼品名（识别不出时缺省）
 */
giftName?: string, 
/**
 * Firestone 公开统计：选取后的平均名次（云统计开关下才有）
 */
cloudAvgPlace?: number, 
/**
 * Firestone 公开统计：选取率百分比 0–100
 */
cloudPickPct?: number, 
/**
 * Firestone 公开统计样本量
 */
cloudN?: number, 
/**
 * 本机战绩（同模式）：它出现在候选里的次数
 */
myOffered?: number, 
/**
 * 本机战绩（同模式）：选了它的次数
 */
myPicked?: number, 
/**
 * 本机战绩（同模式）：选了它的那几局的平均名次（有名次的局才计）
 */
myAvgPlace?: number, };

export type BgOfferVM = { kind: BgOfferKind, candidates: Array<BgOfferCandidateVM>, };

export type BgVM = { heroes: Array<BgHeroVM>, 
/**
 * 上次战斗开始时我方场上随从快照
 */
myCombatBoard?: BgBoardSnapVM, 
/**
 * Duo 队友与对方队友的冻结盘面
 */
duoBoards?: BgDuoBoardsVM, 
/**
 * 本局异常（开局进入 PLAY/SETASIDE 的异常实体）
 */
anomaly?: BgCardRefVM, 
/**
 * 我方已获得饰品
 */
myTrinkets?: Array<BgCardRefVM>, 
/**
 * 本局已见随从种族集合（渐进近似）
 */
seenRaces?: Array<string>, 
/**
 * 本局可用部落（内存侧车 GameState.AvailableRaces；B3-07 起日志侧不再给，侧车关闭时缺省）
 */
availableRaces?: Array<string>, 
/**
 * 差一张三连（场+手，不含商店）
 */
triplesNear?: Array<BgCardRefVM>, 
/**
 * 当前金币（RESOURCES，仅战棋）
 */
gold?: number, 
/**
 * 下回合金币净调整：`BACON_PLAYER_EXTRA_GOLD_NEXT_TURN` − `BACON_PLAYER_OVERDRAWN_GOLD_NEXT_TURN`（B3-16；两个都没有时缺省）
 */
goldNext?: number, bloodGemAtk?: number, bloodGemHealth?: number, 
/**
 * 本局英雄有效生命曲线（按回合）
 */
hpCurve?: Array<BgHpCurvePointVM>, 
/**
 * 酒馆商店随从：商店阶段座位新进 PLAY 的随从；内存侧车读到商店时以内存为准
 */
shop?: Array<CardLiteVM>, 
/**
 * 官方榜命中的对手 MMR；未命中或缺网缺省
 */
oppMmr?: Array<BgOppMmrVM>, 
/**
 * 英雄选择阶段的候选英雄（叠云端 avgPlace/top4/top1）
 */
heroPicks?: Array<BgHeroPickVM>, 
/**
 * WP-4C（F1-07）：饰品 / 黑暗赠礼选择时刻的候选与统计；选择窗口关闭即缺省
 */
offer?: BgOfferVM, 
/**
 * Duo 局（名次是队伍名次、前二为胜，IR-B-07）；单人局缺省
 */
isDuo?: boolean, };

export type BgPoolMinionVM = { cardId: string, name: string, races: Array<string>, 
/**
 * B1：**我方当前占用**的份数（金卡算 3），不是「本局见过的份数」
 */
seen?: number, 
/**
 * 份数表未知（表外等级）或口径不可信（见 remainingDoubt）时缺省
 */
remaining?: number, };

export type BgPoolTierVM = { tier: number, minions: Array<BgPoolMinionVM>, };

export type BgPoolRemainingDoubt = "duo";

export type BgPoolVM = { tiers: Array<BgPoolTierVM>, remainingDoubt?: BgPoolRemainingDoubt, };
