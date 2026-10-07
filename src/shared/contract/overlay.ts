// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 悬浮层阶段机 AppState.overlay（WASM 批 4 O-00）：场景 / 卡组面板阶段标记 / 面板显隐 / 自动展开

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
autoExpand: Array<OverlayFoldKey>, };
