// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// IPC 返回形状（宿主自己拼的那些；返回裸契约类型的命令直接用上面各模块的类型）

import type { MatchRecord, MatchSide, MatchSummaryBucket } from './records.js';

export type IpcResult = { ok: boolean, error: string | null, };

export type IpcApplied = { ok: boolean, error: string | null, applyErrors?: Array<string>, };

export type IpcSavedPath = { ok: boolean, path?: string, error?: string, };

export type IpcOpenResult = { ok: boolean, error?: string, };

export type MatchPageRow = MatchRecord & { recordKey?: string, archived?: boolean };

export type MatchPageReply = { 
/**
 * 当前范围内命中筛选的总条数
 */
total: number, records: Array<MatchPageRow>, 
/**
 * 归档局数；**只在不含归档时出现**——「加载更早」据此判断后面还有没有东西可翻
 */
archived?: number, };

export type SearchCardRow = { cardId: string, name: string, cost: number, 
/**
 * 宿主每行都给；渲染层旧声明是可选，保持可选
 */
dbfId?: number, rarity?: string, cardClass?: string, type?: string, };

export type SearchCardsReply = { cards: Array<SearchCardRow>, 
/**
 * 宿主按上限截断了结果（还有更多匹配）
 */
truncated: boolean, };

export type HeroDbfReply = { ok: boolean, error: string | null, dbfId?: number, };

export type ReplayCardVM = { cardId: string, name: string, 
/**
 * 随从攻击（场上 / 阵容才有）
 */
atk?: number, 
/**
 * 随从剩余生命（HEALTH − DAMAGE）
 */
health?: number, };

export type ReplaySideVM = { 
/**
 * 英雄剩余生命（HEALTH − DAMAGE，不含护甲）；缺标签时缺省
 */
heroHp?: number, heroArmor?: number, 
/**
 * 手牌张数
 */
hand: number, 
/**
 * 牌库张数
 */
deck: number, 
/**
 * 法力水晶（RESOURCES）
 */
manaMax?: number, 
/**
 * 回合末场上随从（入场序）
 */
board: Array<ReplayCardVM>, 
/**
 * 本回合打出的牌（按打出顺序；只在行动方一侧有值）
 */
played: Array<ReplayCardVM>, };

export type ReplayBgVM = { 
/**
 * 剩余生命（不含护甲）
 */
health?: number, armor?: number, techLevel?: number, 
/**
 * 当时的排行榜名次
 */
place?: number, 
/**
 * 本轮战斗开始时的我方阵容
 */
board: Array<ReplayCardVM>, 
/**
 * 本轮交手的对手英雄名
 */
opponent?: string, };

export type ReplayTurnVM = { 
/**
 * 日志 TURN（构筑是半回合计数；战棋是本轮战斗的 TURN）
 */
turn: number, 
/**
 * 游戏回合（双方各走一次 = 1；战棋 = 第几轮）
 */
round: number, 
/**
 * 本回合行动方（战棋恒 `me`）
 */
side: MatchSide, me: ReplaySideVM, opp: ReplaySideVM, 
/**
 * 战棋专有部分；构筑缺省
 */
bg?: ReplayBgVM, };

export type MatchReplayVM = { bgMode: boolean, turns: Array<ReplayTurnVM>, gameType?: string, 
/**
 * `WON` / `LOST` / `TIED`；片段里没有结算时缺省
 */
result?: string, 
/**
 * 战棋最终名次
 */
bgPlace?: number, 
/**
 * 片段保存时超出上限被截断（后半局缺失）
 */
truncated?: boolean, 
/**
 * 快照数到了上限，之后的回合没有列出
 */
turnsCapped?: boolean, 
/**
 * 重放的日志行数
 */
lines: number, 
/**
 * 文字战报（本地逐回合叙述，不含 AI；按界面语言）
 */
report: Array<string>, };

export type MetaDeckVM = { deckCode: string, 
/**
 * 大写职业码（与 `MatchRecord.myClass` 同口径，如 `DEATHKNIGHT`）
 */
klass: string, 
/**
 * 上游原型 id；缺省为 0
 */
archetypeId: number, 
/**
 * 上游原型名（英文短名，如 `dragon-warrior`）；缺省为空串
 */
archetypeName: string, 
/**
 * 胜率 0–100
 */
winrate: number, 
/**
 * 场次
 */
games: number, };

export type MetaDecksVM = { decks: Array<MetaDeckVM>, 
/**
 * `standard` / `wild`
 */
format: string, 
/**
 * 段位切片（云统计设置里的构筑段位）
 */
rank: string, 
/**
 * 时间窗切片（云统计设置里的构筑时间窗）
 */
time: string, 
/**
 * 数据源自报的更新时间（epoch ms）
 */
updatedAt?: number, 
/**
 * 本地抓取 / 缓存落盘时间（epoch ms）
 */
fetchedAt: number, 
/**
 * 网络失败、用的是过期缓存
 */
stale: boolean, 
/**
 * 数据来源标注（恒 `firestone`，界面按它写出处与「未获授权、仅供个人使用」）
 */
source: string, };

export type ArchiveSummaryReply = { 
/**
 * 全部归档局数（含战棋；与「含归档」范围同口径按键去重，IR-C-07）
 */
total: number, 
/**
 * 按月胜负，键 `YYYY-MM` 升序：只算非战棋局（IR-H2-04③，战棋按名次统计、不计胜负）
 */
months: Record<string, MatchSummaryBucket>, 
/**
 * 非战棋归档局数（`months` 各桶 `total` 之和）
 */
nonBgTotal: number, 
/**
 * 战棋归档局数（`total − nonBgTotal`，单人与 Duo 合计）
 */
bgTotal: number, 
/**
 * `months` 里最早的月份；没有非战棋归档时缺省
 */
firstMonth?: string, 
/**
 * `months` 里最晚的月份；没有非战棋归档时缺省
 */
lastMonth?: string, };
