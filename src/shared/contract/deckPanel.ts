// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 悬浮层构筑·卡组面板（WASM 批 4 O-01）：抽牌概率 / meta 胜率行与来源注记 / 手牌来源与费用档 / 告警行与底栏胶囊

import type { StatusTone, UiText } from './state.js';

export type DrawWithinVM = { 
/**
 * 抽数（2 / 3）
 */
draws: number, 
/**
 * 接下来这么多抽里至少摸到一张的概率，一位小数百分比（如 `86.2%`）
 */
pct: string, };

export type DrawOddsVM = { 
/**
 * pct 列文案：下一抽正好摸到它的概率，一位小数百分比（如 `6.7%`）
 */
pct: string, 
/**
 * 悬停的累计档（2 抽内、3 抽内）
 */
within: Array<DrawWithinVM>, };

export type MetaNoteKind = "sample" | "cloud" | "cloudUnsliced";

export type CardMetaVM = { 
/**
 * 正文：`meta.wr`（`{wr}` 整数原样、否则一位小数），宿主判样本不可信时后接 ` · ` + `state.lowSample`；
 * 竞技场对局里表外 / 样本不足（宿主清掉了构筑胜率）时是 `meta.wrArenaLowSample`
 */
line: UiText, 
/**
 * 来源注记（竞技场样本不足行不挂）
 */
note?: MetaNoteKind, 
/**
 * 样本数（> 0 才给）
 */
sampleN?: number, };

export type MetaNotesVM = { 
/**
 * `meta.sampleTag`
 */
sample?: UiText, 
/**
 * `meta.cloudSource`（命中单一原型时 `meta.cloudSourceArchetype`），带切片
 */
cloud?: UiText, 
/**
 * 同上，不带切片
 */
cloudUnsliced?: UiText, };

export type OwnHandSourceKind = "drawn" | "gained" | "created" | "stolen";

export type HandCostDelta = "down" | "up";

export type PanelAlertVM = { 
/**
 * 六态里的色档（卡组面板只出 `err` / `warn` / `unknown`）
 */
tone: StatusTone, text: UiText, };

export type SessionPillRowVM = { 
/**
 * 键的文案键
 */
labelKey: string, 
/**
 * 键文案是带 `{n}` 占位的行内短句（`session.bgAvg` 一类）：渲染时去掉 `{n}` 与句尾的 `×` 再修剪
 *（TS `overlayHud.ts` 的 `tLabel`，复用既有文案键、不另开「键」用的文案）；缺省按 `t(labelKey)`
 */
labelTemplate?: boolean, 
/**
 * 值（宿主已格式化：名次 / 次数原样，率为整数百分比，段位差带正号）
 */
value: string, };

export type SessionPillVM = { 
/**
 * 面文案：有非战棋局（或一局没打）写 `session.today`（W-L 只数非战棋）；当天只打了战棋写
 * `session.todayBg` / `session.todayDuo`（场均一位小数、前四 / 前二率整数百分比，缺数写「—」）
 */
face: UiText, 
/**
 * 悬停键值表（标题即面文案）；空表 = 不挂键值表
 */
rows: Array<SessionPillRowVM>, };

export type DeckPanelVM = { 
/**
 * 告警行：已按紧要程度排好（err > warn > unknown，同档保持出处顺序）；渲染层上行第一条、其余计入「+n」，
 * 全部文案以 ` · ` 连成悬停提示。空表 = 收起告警行
 */
alerts: Array<PanelAlertVM>, 
/**
 * 底栏「今日」胶囊；设置关掉或今日会话缺省时不给
 */
session?: SessionPillVM, 
/**
 * 底栏思考时间胶囊（`counter.think`，`{my}` / `{opp}` 为 `m:ss`）；设置关掉、局外无结算或局外双 0 时不给
 */
think?: UiText, 
/**
 * 回合行的「回合 N」（r14，TS `deck.ts` `renderTurnLine` 的 `turn` 档：`overlay.turn`，`{n}` = 游戏回合，日志
 * TURN 半回合已折算）：没有结算结果、对局中且 TURN > 0 时才给（TS `turnLineMode` 为 `turn`）；结算态与局外缺省
 */
turnNo?: UiText, };
