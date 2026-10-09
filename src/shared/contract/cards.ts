// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 卡牌与我方卡组：记牌器、手牌、卡组分析、卡面详情与动态关联

import type { CardMetaVM, DrawOddsVM, HandCostDelta, MetaNotesVM, OwnHandSourceKind } from './deckPanel.js';
import type { WrTone } from './records.js';
import type { UiText } from './state.js';

export type CardVM = { cardId: string, dbfId?: number, name: string, cost: number, rarity?: string, initial: number, remaining: number, 
/**
 * 品质：1 金色 / 2 钻石 / 3 异画（无则普通）
 */
premium?: number, 
/**
 * 抽牌概率（WASM 批 4 O-01）：概率列开着、这张牌还在牌库里且牌库非空时给（我方主列表 / 对手导入卡组行）
 */
drawOdds?: DrawOddsVM, 
/**
 * meta 胜率行（WASM 批 4 O-01）：我方主列表、概率列开着且 `metaStats` 多键命中时给
 */
meta?: CardMetaVM, 
/**
 * 与对手生成 / 衍生物联动（WASM 批 4 O-01，`.linked`）：只标我方主列表还有剩余的行；只写 `Some(true)`
 */
linked?: boolean, 
/**
 * 不进主列表（WASM 批 4 O-01）：「显示已抽」关着时抽光的行；只写 `Some(true)`
 */
hidden?: boolean, 
/**
 * 灰显（WASM 批 4 O-01，`.depleted`）：抽光且剩余可信的行（我方模型未污染 / 备牌区 / 对手模型可信）；只写 `Some(true)`
 */
depleted?: boolean, };

export type CreatedCardVM = { cardId: string, name: string, cost: number, count: number, };

export type SideboardGroupVM = { ownerCardId: string, ownerName: string, cards: Array<CardVM>, };

export type OwnHandCardVM = { cardId: string, name: string, 
/**
 * 当前费用（手牌 COST 标签优先）
 */
cost: number, pos?: number, 
/**
 * 入手回合（TURN 标签；调度期入手为 0）
 */
turn?: number, 
/**
 * 卡库基础费用；仅在与当前费用不同时给出（减费/加费提示）
 */
baseCost?: number, 
/**
 * 非本人牌库正常抽到：发现 / 偷取 / 复制 / 生成 / 卡组码外
 */
gained?: boolean, 
/**
 * 生成该牌的创建者（CREATOR / CREATOR_DBID）
 */
creatorCardId?: string, creatorName?: string, 
/**
 * 已在手中的**游戏回合**数（双方各走一次 = 1 回合；不是 TURN 半回合）
 */
turnsInHand?: number, 
/**
 * 锻造完成
 */
forged?: boolean, 
/**
 * 从对手手上偷来
 */
stolen?: boolean, 
/**
 * 来源档（WASM 批 4 O-01）：标记位图标与键值表「来源」行
 */
sourceKind?: OwnHandSourceKind, 
/**
 * 费用变化档（WASM 批 4 O-01）：有变化时右端写「现费←原费」；无变化时缺省
 */
costDelta?: HandCostDelta, 
/**
 * 入手回合文案（WASM 批 4 O-01）：调度期入手为 `overlay.oppHandStart`，否则 `overlay.turn`（游戏回合）；无 `turn` 时缺省
 */
turnLabel?: UiText, };

export type DeckSource = "auto" | "manual" | "none";

export type DeckRunes = { blood: number, frost: number, unholy: number, };

export type DeckRecord = { w: number, l: number, 
/**
 * 胜率百分数 0–100（TS `matchRateFromWl` 就是 `round(w / decided * 100)`）
 */
rate: number, 
/**
 * `rate` 的色阶（WASM 批 1，卡组页战绩胶囊的形状通道）；宿主恒给
 */
rateTone?: WrTone, };

export type DeckVM = { name: string, source: DeckSource, code?: string, totalRemaining: number, handSize: number, cards: Array<CardVM>, createdCards: Array<CreatedCardVM>, 
/**
 * 牌库中身份未知的牌数（裂魂者敌方复制、隐藏洗入等）
 */
unknownCount: number, 
/**
 * 备牌区（乐队经理 ETC / 千变机甲）分组
 */
sideboards: Array<SideboardGroupVM>, 
/**
 * 调度期我方当前手牌（inGame 且 turn≤1），换牌后实时更新
 */
mulliganHand?: Array<CardLiteVM>, 
/**
 * 我方当前手牌（inGame 且手牌非空时给出；按 pos → cost → 卡名排序）。
 * 悬浮层「手牌」区与高亮目标用它
 */
hand?: Array<OwnHandCardVM>, 
/**
 * 死亡骑士符文槽：卡组内各卡 runeCost 的分量最大值（备牌区一并计入；
 * 合法卡组三系总和 ≤3）。非 DK / 无符文卡时缺省。
 */
runes?: DeckRunes, 
/**
 * 本机同牌表战绩（含卡组码不同的版本）；无对局缺省
 */
record?: DeckRecord, 
/**
 * 我方牌库顶已知牌（挖掘 / 「置于牌库顶」效果），越靠前越先抽到（L4）
 */
topKnown: Array<DeckKnownCardVM>, 
/**
 * 我方牌库底已知牌（挖掘置底等，L4）
 */
bottomKnown: Array<DeckKnownCardVM>, 
/**
 * 我方牌库整体变形 / 送进虚空（B2-16）：逐张剩余与抽牌概率不再可信，渲染层降级
 * （剩余按上界显示、不给概率）。只写 `Some(true)`，本局粘性。
 */
modelTainted?: boolean, 
/**
 * 剩余牌库的联动键（WASM 批 4 O-01）：还有剩余的牌剥去 `CORE_` / `VAN_` 后的 id，按主列表顺序去重；
 * 对手面板手牌的「卡组联动」高亮按它比对。没有剩余牌时缺省
 */
linkKeys?: Array<string>, 
/**
 * 主列表概率列开着（WASM 批 4 O-01）：概率设置开着且模型未污染；只写 `Some(true)`
 */
oddsColumn?: boolean, 
/**
 * 行内胜率引用到的来源注记（WASM 批 4 O-01，见 `CardMetaVM.note`）；没有行引用时缺省
 */
metaNotes?: MetaNotesVM, 
/**
 * 当前卡组是卡组库里的哪一套（r14，`SavedDeck.id`；TS `overlay.ts` `currentDeckIndex` → `deckIndexOf`：先认
 * 卡组码文本相同的第一套，认不出再按牌表指纹认第一套）。悬浮层切换卡组弹层据此给那一行标 `.on`；
 * 没有卡组码、或库里没有同牌表的一套时缺省
 */
libDeckId?: string, };

export type DeckAnalysisTypes = { minion: number, spell: number, weapon: number, location: number, };

export type DeckAnalysisRarity = { common: number, rare: number, epic: number, legendary: number, };

export type DeckAnalysisSideboard = { cards: number, curve: Array<number>, dust: number, };

export type DeckAnalysis = { 
/**
 * 法力曲线：0–6 费各一桶，索引 7 为 7+ 费；主卡组 + 备牌区合计，未知卡不计入
 */
curve: Array<number>, types: DeckAnalysisTypes, rarity: DeckAnalysisRarity, 
/**
 * 合成尘总成本（CORE / EVENT 计 0）
 */
dust: number, runes: DeckRunes, 
/**
 * 卡牌库查不到的张数（不进曲线 / 类型 / 尘）
 */
unknownCards?: number, 
/**
 * 备牌区单列（UI 可区分显示）；无备牌区时缺省
 */
sideboard?: DeckAnalysisSideboard, };

export type DeckKnownSource = "reveal" | "joust" | "copied" | "shuffledByMe" | "dredge";

export type DeckPosition = DeckPositionNamed | number;

export type DeckPositionNamed = "top" | "bottom";

export type DeckKnownCardVM = { cardId: string, name: string, cost: number, type?: string, rarity?: string, attack?: number, health?: number, mechanics?: Array<string>, pos?: number, source: DeckKnownSource, position?: DeckPosition, 
/**
 * 已知来源文案（WASM 批 4 O-01）：`overlay.deckKnown.<source>`
 */
sourceText?: UiText, 
/**
 * 牌库位置文案（WASM 批 4 O-01）：牌库顶 / 牌库底 / 第 N 张；位置不可知时缺省
 */
positionText?: UiText, };

export type CardLiteVM = { cardId: string, name: string, cost: number, type?: string, rarity?: string, attack?: number, health?: number, mechanics?: Array<string>, 
/**
 * 调度展示牌 ZONE_POSITION；贴牌舞台按此对齐，缺省则按费用排
 */
pos?: number, };

export type DynamicRelatedKind = "sideboard" | "affected" | "drawpool" | "oracle" | "genpool";

export type OracleKind = "tess" | "mixtape" | "held3" | "fizzle" | "macaw";

export type AffectKind = "costReduce" | "buff";

export type PoolSource = "collectible" | "deck" | "hand" | "died" | "oppDied" | "oppDeck" | "oppClass" | "played" | "oppPlayed" | "discarded";

export type DynamicRelatedBranchVM = { label: string, cards: Array<CardLiteVM>, 
/**
 * 本分支的取材来源（标题与空态跟着分支走，IR-A2-07）
 */
poolSource?: PoolSource, };

export type DynamicRelatedVM = { kind: DynamicRelatedKind, oracleKind?: OracleKind, 
/**
 * 减费 / 牌库加成：有值时弹层用专用标题
 */
affectKind?: AffectKind, cards: Array<CardLiteVM>, unknownCount?: number, poolSource?: PoolSource, branches?: Array<DynamicRelatedBranchVM>, };

export type CardDetailVM = { 
/**
 * TS：`CardLiteVM | null` ——**显式 null**（不是缺省），所以序列化时不跳过
 */
card: CardLiteVM | null, 
/**
 * 会产生这张牌的母卡（本卡为衍生物时）
 */
parents: Array<CardLiteVM>, 
/**
 * 本卡产生的衍生物 / 相关卡
 */
related: Array<CardLiteVM>, 
/**
 * 官网金色卡图
 */
goldImage?: string, 
/**
 * 当前品质官网插画 URL（金色/钻石/异画）
 */
premiumImage?: string, 
/**
 * 对局动态关联：备牌区内容 / 受影响的牌。
 *
 * TS 是 `DynamicRelatedVM | null` **且可选**——`Option<Option<_>>` 会把
 * 「缺省」与「显式 null」区分开，但 serde 默认把两者都反序列化成 `None`，
 * 这里按单层 `Option` 处理：缺省与 null 在渲染层同义（都走「无动态关联」）。
 */
dynamic?: DynamicRelatedVM | null, };

export type TrackedMechanic = "TAUNT" | "DEATHRATTLE" | "DIVINE_SHIELD" | "POISONOUS" | "LIFESTEAL" | "RUSH" | "CHARGE" | "STEALTH" | "SECRET" | "REBORN" | "WINDFURY" | "DISCOVER" | "OVERLOAD" | "COMBO" | "OUTCAST" | "FORGE" | "TRADEABLE" | "TITAN";
