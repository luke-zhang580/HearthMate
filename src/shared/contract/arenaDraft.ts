// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 竞技场选秀悬浮层 AppState.arenaDraft（WASM 批 5 O-06）：全屏舞台的评分格 / 原因胶囊 / 重抽建议行与独立竞技场窗的列表行文案

import type { UiText } from './state.js';

export type ArenaDraftStageKind = "offer" | "redraft" | "miss";

export type ArenaDraftListKind = "offer" | "redraft" | "waiting";

export type ArenaStatTone = "impact-pos" | "impact-neg" | "impact-mid" | "is-empty";

export type ArenaDraftStatVM = { 
/**
 * 格标签（`.label`）
 */
label: UiText, 
/**
 * 格数值（`.value`）：宿主已格式化（`1.25` / `-0.40` / `71.0%`），没有值时为 `—`
 */
value: string, 
/**
 * 数值的类名；缺省 = 不挂类名
 */
tone?: ArenaStatTone, };

export type ArenaDraftWidgetVM = { 
/**
 * 卡 id（与 `hs.arenaOffer.cards` 里那张同 id）
 */
cardId: string, 
/**
 * 推荐：`.arena-offer-best` + 「推荐」胶囊
 */
recommended: boolean, 
/**
 * 入组样本少：`.arena-offer-low-data`；有格头行时右侧写 `arena.lowDeckSample`（○ 形状在前）
 */
lowData: boolean, 
/**
 * 整块的悬停提示：名字 · 胜率口径 · 胜率 · 样本 · 打出胜率 · 高胜选率差 · 选后卡组 · 评分 · 卡组修正 · 同族 · 样本少说明 · 整组分
 */
tip: UiText, 
/**
 * 格头行左「样本 2.4k」；本张没有样本量或三张都不出格头行时缺省
 */
sample?: UiText, 
/**
 * 四格（顺序即 DOM 顺序）：抽到影响 / 对套牌影响 / 选取率 / 6+ 胜选取率
 */
stats: Array<ArenaDraftStatVM>, 
/**
 * 整组分格（`.arena-draft-package`）的数值：`52.3 / 47.0`，部分组员有数据时补 ` · 2/3`；不是传说组父卡时缺省
 */
package?: string, };

export type ArenaDraftStageVM = { 
/**
 * 画什么
 */
kind: ArenaDraftStageKind, 
/**
 * kind = offer：三张父卡，从左到右（去掉礼包子卡后的前三张）；其余为空
 */
cards: Array<ArenaDraftWidgetVM>, 
/**
 * kind = offer：三格都出格头行（任一张有样本量或样本少；保持三格行高一致）
 */
withHead: boolean, 
/**
 * kind = offer：舞台下方注记（`.arena-draft-note`）：统计模式 · 样本口径；两项都没有时缺省
 */
note?: UiText, 
/**
 * kind = offer / redraft：重抽建议行（`.arena-draft-redraft`）；没有可标的牌时缺省
 */
redraft?: UiText, 
/**
 * kind = miss：原因胶囊（`.arena-draft-miss`）的全文；读不到候选时带主窗参考榜指引，统计全缺时不带
 */
miss?: UiText, };

export type ArenaDraftRowVM = { 
/**
 * 卡 id（对齐校验用）
 */
cardId: string, 
/**
 * 行右侧：推荐时「推荐」，否则「评分 55.2」；都没有时缺省
 */
right?: UiText, 
/**
 * 胜率格（`.pct`，类名用卡的 `wrTone`）；没有胜率时缺省
 */
pct?: UiText, 
/**
 * 胜率格的悬停提示（舞台整块提示去掉名字那一段）；没有胜率时缺省
 */
tip?: UiText, 
/**
 * 行尾整组分（`.arena-offer-package-score`）：「整组 均 52.3 · 低 47.0」，部分组员有数据时补「 · 2/3」；不是传说组父卡时缺省
 */
package?: UiText, };

export type ArenaDraftRedraftRowVM = { 
/**
 * 卡 id（对齐校验用）
 */
cardId: string, 
/**
 * 行右侧：标了「可考虑替换」时写它（两份只标一份时写「可考虑替换 1 张」）；不在建议之列时缺省
 */
right?: UiText, 
/**
 * 分数格（`.pct`）：`41.0`；无评分时「无数据」
 */
pct: UiText, 
/**
 * 整行提示：胜率 · 样本 · 样本少 · 替换说明；四项都没有时缺省
 */
tip?: UiText, };

export type ArenaDraftRedraftVM = { 
/**
 * 分节副标题（`.arena-redraft-sub`）
 */
sub: UiText, 
/**
 * 整副按分从低到高（与 `hs.arenaRedraft.cards` 同序）
 */
rows: Array<ArenaDraftRedraftRowVM>, };

export type ArenaDraftListVM = { 
/**
 * 画什么
 */
kind: ArenaDraftListKind, 
/**
 * 副标题（`#arena-draft-sub`）：统计模式 · 样本口径；两项都没有时缺省（写空）
 */
sub?: UiText, 
/**
 * kind = waiting：等待卡状态行（五档原因，与舞台原因胶囊同源）
 */
waiting?: UiText, 
/**
 * kind = offer：候选统计全缺时列表顶上的说明（`.arena-draft-miss-note`）；有统计时缺省
 */
statsMiss?: UiText, 
/**
 * kind = offer：候选行，与 `hs.arenaOffer.cards` 同序一一对应；其余为空
 */
rows: Array<ArenaDraftRowVM>, 
/**
 * 重抽参考分节：kind = redraft 恒有；kind = offer 时重抽中才有
 */
redraft?: ArenaDraftRedraftVM, };

export type ArenaDraftVM = { 
/**
 * 全屏悬浮层的三选一舞台
 */
stage: ArenaDraftStageVM, 
/**
 * 独立竞技场窗的列表面板
 */
list: ArenaDraftListVM, };
