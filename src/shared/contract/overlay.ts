// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 悬浮层阶段机 AppState.overlay（WASM 批 4 O-00）：场景 / 卡组面板阶段标记 / 面板显隐 / 自动展开 / 留牌舞台与手牌标记的内容

import type { MulliganAdvice } from './records.js';
import type { UiText } from './state.js';

export type OverlayScene = "wait" | "mull" | "mine" | "opp";

export type OverlayPhase = "waiting" | "nodeck";

export type OverlayFoldKey = "secrets" | "fxMine" | "fxOpp" | "poMine" | "poOpp" | "spare" | "myHand";

export type OverlayPanelsVM = { 
/**
 * 卡组面板：选秀期、面板在独立窗（extraWindows）、战棋局都不出
 */
deck: boolean, 
/**
 * 对手面板：同卡组面板，另看 showOpponentPanel
 */
opp: boolean, 
/**
 * 战棋面板：战棋局且 showBgPanel 未关；选秀期 / 面板在独立窗不出
 */
bg: boolean, 
/**
 * 竞技场三选一舞台（卡下评分 / 重抽 / 原因胶囊）：选秀进行中且不在对局
 */
arenaStage: boolean, 
/**
 * 贴屏奥秘候选浮窗的门：普通模式、悬浮层开着、对局中、showSecrets 开着（候选为空时照样不出）
 */
secretCands: boolean, 
/**
 * 留牌贴牌舞台：调度期且候选（去掉幸运币）有 3–4 张
 */
mulliganStage: boolean, 
/**
 * 对手手牌标记层：悬浮层与开关都开着、构筑对局中、对手有手牌
 */
oppHandMarkers: boolean, 
/**
 * 奥秘助手退到卡组面板：专家模式、showSecrets 开着、对手面板关着
 */
secretsInDeck: boolean, };

export type OverlaySoloVM = { 
/**
 * 独立卡组窗的阶段标记（独立窗恒按可预览算）；对手 / 战棋 / 竞技场窗不挂标记
 */
deckPhase?: OverlayPhase, 
/**
 * 独立战棋窗里的战棋面板：战棋局且 showBgPanel 未关
 */
bg: boolean, 
/**
 * 独立竞技场窗里的三选一列表面板：选秀进行中且不在对局
 */
arena: boolean, };

export type MulliganStageCardVM = { cardId: string, 
/**
 * 卡名（悬停提示的标题；卡库查不到时是 cardId）
 */
name: string, 
/**
 * 调度展示牌的 ZONE_POSITION（缺省的排在后面）
 */
pos?: number, 
/**
 * 留牌率 0–100；无留牌数据缺省
 */
keepPct?: number, 
/**
 * 留牌胜率 0–100；只在有留牌率时给
 */
keepWr?: number, 
/**
 * 留牌数据可当建议：非演示、非跨原型聚合、标了可靠、有样本数、不是从非切片总表补回的
 */
trusted: boolean, 
/**
 * 留牌色阶（可信时才给）：keep 为留牌率 ≥55、swap 为 ≤45、其余 mid；keep 的格子挂「推荐」
 */
tone?: MulliganAdvice, 
/**
 * 有留牌数据但不可信：徽章前挂 ○（sample 形状），数值照常显示
 */
lowSample: boolean, 
/**
 * 徽章文案：可信时为建议留 / 建议换 / 均可，不可信时写原因（示例 / 聚合数据 / 样本不足），无数据为无统计
 */
advice: UiText, 
/**
 * 留牌率格的数值（如 55.3%；无数据为 —）
 */
keepText: UiText, 
/**
 * 留牌胜率格的数值（同上）
 */
wrText: UiText, 
/**
 * 格子头行的样本量（样本 1.2k）；没有样本量缺省
 */
sample?: UiText, 
/**
 * 格的整段悬停提示（r14，TS `mulligan.ts` 182：`[c.name || c.cardId, advice.keepTitle].filter(Boolean).join(' · ')`），
 * 渲染层原样写进 `data-tip` / `title`。卡名（空时用 cardId）之后，有留牌率时再接 ` · ` 与「留牌一句」
 *（`mulliganAdvice` 99–112 的 `keepTitle`）：`meta.keep`（留牌率 / 留牌胜率）+ 来源注记（换行接示例数据或云统计
 * 来源句；留牌率与留牌胜率有一项从非切片总表补回时不带切片）+ ` · ` 样本 N（原值，不压缩）。卡名、cardId 与
 * 留牌数据全空时缺省
 */
tip?: UiText, };

export type MulliganStageVM = { 
/**
 * 候选 3–4 格：去掉幸运币，按 ZONE_POSITION、费用、卡名排序，多的截到 4
 */
cards: Array<MulliganStageCardVM>, 
/**
 * 有一格有样本量：每格都出头行（没有样本量的格子头行留空，各格保持对齐）
 */
withHead: boolean, };

export type OppHandMarkerBadge = "stolen" | "forged" | "gift" | "created";

export type OppHandMarkerChipVM = { 
/**
 * 左端入手回合：起手或回合标签未落地写调度标记，其余写游戏回合
 */
turn: UiText, 
/**
 * 来源角标；拥挤态的已知牌不出（来源进悬停提示）
 */
badge?: OppHandMarkerBadge, 
/**
 * 已预备角标（拥挤态不出）；只写 true
 */
prepared?: boolean, 
/**
 * 身份已知（cardId 与卡名都有）时的费用宝石；未知牌缺省
 */
cost?: number, 
/**
 * 卡名缩写：身份已知且不拥挤时给，按全宽字记 1、其余记 0.5 的宽度预算 4 裁剪，裁过补省略号
 */
name?: string, 
/**
 * 增益角标的计数（拥挤态不出）
 */
buffs?: number, 
/**
 * 久持（在手满 4 个游戏回合）：只压一档字色；只写 true
 */
aged?: boolean, 
/**
 * 入手的游戏回合（r14）：与 `turn` 胶囊文字里的数同一个（悬停键值表「入手回合」行用它，不必从 `turn` 的变量里
 * 抠）；调度期（起手、或回合标签还没落地）缺省
 */
round?: number, };

export type OppHandMarkersVM = { 
/**
 * 手牌拥挤（≥7 张）：已知牌只留回合与宝石、未知牌只留回合与来源，其余进悬停提示
 */
compact: boolean, 
/**
 * 逐张胶囊，顺序同 `opp.hand`（已按 ZONE_POSITION 排好）
 */
chips: Array<OppHandMarkerChipVM>, };

export type OverlayVM = { 
/**
 * 本帧场景（§6.4）：局外 wait；局内 turn ≤ 1 为 mull，否则按 myTurn 分 mine / opp
 */
scene: OverlayScene, 
/**
 * 本局标识（matchStartedAt|inGame）：变了就是新一局，渲染层清空本局已自动展开集、折叠态回默认
 */
matchKey: string, 
/**
 * 结算画面：对局刚结束（胜负已出）、炉石仍停在 GAMEPLAY——保留这一局的牌表与结果行
 */
settling: boolean, 
/**
 * 全屏层卡组面板的阶段标记（只在预览开着时挂）
 */
phase?: OverlayPhase, 
/**
 * 全屏层各面板 / 贴屏部件的显隐
 */
panels: OverlayPanelsVM, 
/**
 * 独立面板窗里的口径
 */
solo: OverlaySoloVM, 
/**
 * 本帧场景与设置要自动展开的折叠键（未扣本局已展开的）：渲染层只对本局尚未自动展开过的键置展开并登记
 */
autoExpand: Array<OverlayFoldKey>, 
/**
 * 留牌贴牌舞台的逐格评分（O-04）：panels.mulliganStage 为真时给；要读 meta，由宿主帧装配叠上
 */
mulligan?: MulliganStageVM, 
/**
 * 对手手牌标记层的逐张胶囊（O-07d）：panels.oppHandMarkers 为真时给
 */
handMarkers?: OppHandMarkersVM, };
