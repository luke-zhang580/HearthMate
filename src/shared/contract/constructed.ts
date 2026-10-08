// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 构筑对局：对手、奥秘、墓地、场面、计数器、持续物、发现、对局与今日会话

import type { CardLiteVM, CardVM, DeckKnownCardVM, TrackedMechanic } from './cards.js';
import type { PanelAlertVM } from './deckPanel.js';
import type { CounterSide } from './ipc.js';
import type { SpecialCounterId } from './settings.js';
import type { CloudArchetypeStat, UiText } from './state.js';

export type OppCardVM = { cardId: string, name: string, cost: number, count: number, 
/**
 * 品质：1 金色 / 2 钻石 / 3 异画（无则普通）
 */
premium?: number, };

export type PossibleCardVM = { cardId: string, name: string, cost: number, };

export type OppHandOrigin = "start" | "drawn" | "created";

export type CardBuffVM = { cardId: string, name: string, };

export type OppHandSource = "start" | "drawn" | "created" | "stolen";

export type OppHandTurnKind = "start" | "turn";

export type OppHandTurnLabelVM = { 
/**
 * 起手 / 某回合入手
 */
kind: OppHandTurnKind, 
/**
 * 入手的游戏回合（TURN 半回合已折算）；起手牌缺省
 */
round?: number, };

export type OppHandCardVM = { turn: number, origin: OppHandOrigin, 
/**
 * 实际手牌左右位置（ZONE_POSITION，1 起）
 */
pos?: number, cardId?: string, name?: string, cost?: number, 
/**
 * 生成该牌的创建者卡牌 id（来自日志 CREATOR）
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
 * 从我方偷到对手手牌
 */
stolen?: boolean, 
/**
 * 创建者 RELATED / token 池：未知生成牌的可能身份
 */
possibleCards?: Array<PossibleCardVM>, 
/**
 * 噩梦礼品（DARK_GIFTS）池或本身是礼品
 */
gift?: boolean, 
/**
 * 已揭示手牌的机制标记（嘲讽/亡语等）；文案键见 shared/cardMarkers MARKER_I18N
 */
markers?: Array<TrackedMechanic>, 
/**
 * ATTACHED 附魔（对手手牌上的 buff）
 */
buffs?: Array<CardBuffVM>, 
/**
 * Firestone 具名生成池（CONCOCTIONS / 动物伙伴等）
 */
poolKey?: string, 
/**
 * 对手把这张牌「预备」过（PREPARE_REVEALED，B2-20）：下回合它会减费
 */
prepared?: boolean, 
/**
 * 来源四分类：从我方偷走的优先于 origin
 */
sourceKind?: OppHandSource, 
/**
 * 身份已知：cardId 与卡名都有（卡库查不到名字的按未知画）；只写 true
 */
known?: boolean, 
/**
 * 久持：已在手满 4 个游戏回合；只写 true
 */
aged?: boolean, 
/**
 * 入手回合标签：起手牌写「起手」，其余给游戏回合（TURN 半回合已折算）
 */
turnLabel?: OppHandTurnLabelVM, };

export type OppSummonedVM = { cardId: string, name: string, cost: number, count: number, 
/**
 * 创建者卡牌 id（有 CREATOR 时）
 */
creatorCardId?: string, 
/**
 * 创建者卡名（如「由 兽群呼唤 生成」），拿不到时为空
 */
creatorName?: string, 
/**
 * 创建者可能生成的牌（不只标「衍生物」）
 */
possibleCards?: Array<PossibleCardVM>, gift?: boolean, markers?: Array<TrackedMechanic>, };

export type OppArchetypeVM = { name: string, matchedCount: number, 
/**
 * 置信度 0–1
 */
confidence?: number, ambiguous?: boolean, 
/**
 * 逐张推测用到的本机历史局数（WP-4A / F1-09）；0 局（只按原型核心牌先验）时缺省
 */
historyGames?: number, 
/**
 * 云端胜率表（`CloudVM.archetypes`）的键：Firestone 原型名 slug（IR-G3-01）。
 * 渲染层按它查环境胜率，不拿本地化显示名去查；云端没有对应时缺省
 */
cloudKey?: string, 
/**
 * 云端环境胜率：有 cloudKey 只按键查，没有才按名字三级回退（WASM 批 4 O-02，宿主帧装配叠上）；云统计关着 / 查不到时缺省
 */
cloudWr?: CloudArchetypeStat, };

export type OppGuessCardVM = { cardId: string, name: string, cost: number, type?: string, rarity?: string, attack?: number, health?: number, mechanics?: Array<string>, pos?: number, seen: boolean, 
/**
 * 推测概率 0–1（原型核心牌先验 + 本机历史该原型对手的出现频率；**推测**，不是确定结论）。
 * 已见的牌不给
 */
prob?: number, 
/**
 * 原型核心牌（否则是本机历史学到的常见牌）
 */
core?: boolean, 
/**
 * 按基础费用，对手下回合法力不够打出（未计减费 / 过载）
 */
unplayable?: boolean, 
/**
 * 推测概率的上屏文案（WASM 批 4 O-01，与 `CardVM.drawOdds` 同一份一位小数百分比）：未见、有 `prob`、
 * 且这一段是推测（未导入卡组、至少一张给了 `prob`）时给
 */
probPct?: string, };

export type OppHistoryVM = { wins: number, losses: number, };

export type ArenaPackageHintVM = { 
/**
 * 传说组面卡（选秀三选一里的那张传说）
 */
face: CardLiteVM, 
/**
 * 本局对手已打出的同组牌（触发这条提示的那几张）
 */
played: Array<CardLiteVM>, 
/**
 * 同组里对手还没打出的牌
 */
rest: Array<CardLiteVM>, };

export type OppVM = { klass?: string, name?: string, handSize: number, deckCount: number, played: Array<OppCardVM>, 
/**
 * 衍生/召唤进场的牌（非从手牌打出：token/复活/从牌库拉出）
 */
summoned: Array<OppSummonedVM>, hand: Array<OppHandCardVM>, mulliganCount: number, 
/**
 * 导入的对手卡组剩余推算；未导入时为空数组
 */
deck: Array<CardVM>, deckImported: boolean, 
/**
 * 未知身份离库挂账为零时，remaining/deckCount 才可解释为下一抽概率。
 */
deckModelReliable: boolean, 
/**
 * 本地原型匹配结果（疑似套路）
 */
archetype?: OppArchetypeVM, 
/**
 * 未导入对手卡组时：命中原型的核心卡（已见/未见）
 */
guess?: Array<OppGuessCardVM>, 
/**
 * 与该对手历史交手战绩（精确 BattleTag）；0-0 时不填
 */
history?: OppHistoryVM, 
/**
 * 对手牌库中身份已知的牌（L3）：揭示 / 斗蛐蛐 / 复制 / 我方洗入。
 */
deckKnown: Array<DeckKnownCardVM>, 
/**
 * 竞技场对局：对手打出了本机「传说 → 组卡」表里某组的牌时，列出同组其余的牌。
 * 由 hm-app 按本机表叠加（同 `history`）；非竞技场 / 没有命中时缺省
 */
arenaPackageHints?: Array<ArenaPackageHintVM>, 
/**
 * 导入卡组行的概率列开着（r14，同 `DeckVM.oddsColumn`；TS `opp.ts` 的 `oddsOn = overlayDrawOdds &&
 * deckModelReliable`）：概率设置开着且对手卡组模型可信（可信即已导入）。只写 `Some(true)`，由帧装配叠
 */
oddsColumn?: boolean, };

export type SecretCardVM = { cardId: string, name: string, cost: number, possible: boolean, 
/**
 * 会被哪些我方动作检验（hs/secrets SecretTrigger 字面量；空则省略）
 */
triggers?: Array<string>, 
/**
 * 只能手动排除（不在触发表或条件日志不可知）
 */
manualOnly?: boolean, 
/**
 * 条件型：动作发生也未必触发，自动排除更保守
 */
conditional?: boolean, 
/**
 * 用户手动排除（区别于自动排除，可点击恢复）
 */
manual?: boolean, };

export type SecretVM = { count: number, candidates: Array<SecretCardVM>, 
/**
 * 身份已知的对手奥秘（我方奥秘被偷等）；不参与候选池淘汰点击。
 */
known?: Array<CardLiteVM>, 
/**
 * 仍可能的候选数（「可能 x/y」的 x，y 即候选数）；候选已按「仍可能在前、已排除沉底」排好（WASM 批 4 O-02）
 */
possibleCount?: number, };

export type OppSubChipKind = "klass" | "name" | "archetype" | "history";

export type OppSubChipVM = { 
/**
 * 种类（决定样式）
 */
kind: OppSubChipKind, 
/**
 * 文字
 */
text: UiText, 
/**
 * 放不下时的删除次序：小的先删（疑似套路 1 → 历史交手 2 → 昵称 3 → 职业 4）
 */
prio: number, };

export type OppPanelSectionsVM = { 
/**
 * 奥秘助手：专家模式且开了 showSecrets（普通模式改走贴屏浮窗，门在 `OverlayPanelsVM.secretCands`）
 */
secrets: boolean, 
/**
 * 墓地：普通模式恒出，专家模式看 showGrave（卡组面板的我方墓地同一口径）
 */
grave: boolean, 
/**
 * 场上持续物：showEffects（卡组面板的我方持续物同一口径）
 */
effects: boolean, 
/**
 * 入场序：showPlayOrder
 */
playOrder: boolean, 
/**
 * 牌库推测：showOppDeckGuess，且导入了对手卡组或有推测行
 */
guess: boolean, };

export type OppSecretsVM = { 
/**
 * 标题「奥秘 ×N」：演示数据加「(预览示例)」，竞技场局加「(竞技场池)」
 */
title: UiText, 
/**
 * 「可能 x/y」胶囊（候选为空时缺省）；贴屏浮窗的标题行是同一个数
 */
possible?: UiText, 
/**
 * 用演示数据：局外、开了预览、又没有真实奥秘——行取 `DEMO_SECRETS`，不读 `AppState.secrets`
 */
demo: boolean, 
/**
 * 贴屏浮窗有内容：对手场上仍有未破的奥秘，且有已确认或候选的牌（演示数据不进浮窗）
 */
floatReady: boolean, };

export type OppPanelVM = { 
/**
 * 头部副标题 chip，按 DOM 顺序（职业 / 昵称 / 疑似套路 / 历史交手），缺的不出
 */
chips: Array<OppSubChipVM>, 
/**
 * 副标题完整提示：职业 · 昵称 · 疑似套路 · 历史战绩，存疑说明、云端环境胜率与切片各占一行；全空时缺省
 */
subTip?: UiText, 
/**
 * 对手手牌分区计数「已知 M / N」：逐张列表漏了牌才有；对手没有手牌行时缺省
 */
handCount?: UiText, 
/**
 * 对手手牌分区的「调度换 N 张」：真换过牌才有；对手没有手牌行时缺省
 */
mulligan?: UiText, 
/**
 * 面板里各区块的显隐
 */
sections: OppPanelSectionsVM, 
/**
 * 牌库推测段是「推测」：未导入对手卡组且宿主给了逐张概率——标题挂「推测」标签、行右端让给概率列
 */
guessInferred: boolean, 
/**
 * 奥秘助手区块：本帧有真实奥秘、或用演示数据时才有
 */
secrets?: OppSecretsVM, 
/**
 * 对手面板自己的告警（r14，TS `opp.ts` `buildOppBody` 的 `alerts`）：只有「推算不可靠」一条（色档 unknown，
 * `overlay.oppDeckGuessUnreliable`）——牌库推测段显示、导入了对手卡组且模型不可信时；没有时缺省
 */
alerts?: Array<PanelAlertVM>, 
/**
 * 「整局视图可能不可信」三条告警（r14，TS `opp.ts` `oppIngestAlerts` → `ingestAlertKeys`：本地玩家未解析 /
 * 追赶丢事件 / 日志摄入异常，与 `DeckPanelVM.alerts` 里那三条同一份口径），已按紧要程度排好（err > warn）；
 * 一条都没有时缺省。接不接由渲染层定（独立对手窗，或全屏层卡组面板被热键收起时接；卡组面板看得见时不重复）。
 * 接时排在 `alerts` 之前：这里只有 err / warn、`alerts` 只有 unknown，两段直接拼接即是告警行的全序
 */
ingestAlerts?: Array<PanelAlertVM>, 
/**
 * 牌库推测分节标题的键值提示（r14，TS `opp.ts` `buildOppBody` 的 `sepTip`）：原型置信度（有才给）、「推测」的
 * 依据（`guessInferred` 时：本机样本局数，或只有核心牌先验）；牌库推测段不显示或两行都没有时缺省
 */
guessTip?: Array<OppKvRowVM>, };

export type OppKvRowVM = { key: UiText, value: UiText, };

export type GraveKind = "died" | "discarded" | "milled";

export type GravePoolKey = "resurrect" | "deathrattle" | "murloc";

export type GraveCardVM = { cardId: string, name: string, cost: number, count: number, kind: GraveKind, 
/**
 * 阵亡行的机制池标记（亡语 / 鱼人，按本侧机制池的牌判）；只给 died，有才写（WASM 批 4 O-02）
 */
poolMarks?: Array<GravePoolKey>, };

export type GravePoolCardVM = { cardId: string, name: string, cost: number, count: number, };

export type GravePoolBadgeVM = { count: number, names: Array<string>, cards?: Array<GravePoolCardVM>, };

export type GravePoolsVM = { resurrect: GravePoolBadgeVM, deathrattle: GravePoolBadgeVM, murloc: GravePoolBadgeVM, 
/**
 * 区头要出的池徽章：数量 > 0 的池，按可复活 / 亡语 / 鱼人的顺序（WASM 批 4 O-02）
 */
badges?: Array<GravePoolKey>, };

export type GraveVM = { mine: Array<GraveCardVM>, opp: Array<GraveCardVM>, 
/**
 * 我方机制池统计（可复活 / 亡语 / 鱼人）
 */
pools?: GravePoolsVM, 
/**
 * 对手墓地机制池（可复活 / 亡语 / 鱼人）；三池皆 0 时缺省
 */
oppPools?: GravePoolsVM, 
/**
 * 我方墓地张数合计（区头「墓地 ×N」）（WASM 批 4 O-02）
 */
mineTotal?: number, 
/**
 * 对手墓地张数合计（WASM 批 4 O-02）
 */
oppTotal?: number, };

export type BoardKeywordMark = "taunt" | "shield" | "poison" | "reborn" | "windfury" | "stealth" | "frozen" | "dormant" | "lifesteal" | "silence" | "immune" | "cantAttack";

export type BoardMinionVM = { cardId: string, name: string, cost: number, playIndex: number, atk?: number, 
/**
 * 剩余生命 HEALTH−DAMAGE
 */
health?: number, taunt?: boolean, divineShield?: boolean, poisonous?: boolean, reborn?: boolean, windfury?: boolean, stealth?: boolean, frozen?: boolean, dormant?: boolean, lifesteal?: boolean, silenced?: boolean, immune?: boolean, cantAttack?: boolean, 
/**
 * 泰坦已用技能数 0–3
 */
titanUsed?: number, 
/**
 * 行右侧的关键词短标（嘲讽 / 圣盾 / 剧毒 … 固定顺序）；有才写（WASM 批 4 O-02）
 */
marks?: Array<BoardKeywordMark>, 
/**
 * 身材「攻/血」，缺一项写 `?`；两项都没有时缺省（WASM 批 4 O-02）
 */
atkHp?: string, };

export type BoardVM = { mine: Array<BoardMinionVM>, opp: Array<BoardMinionVM>, };

export type SpellSchoolCountVM = { school: string, count: number, };

export type CountersVM = { myFatigue: number, oppFatigue: number, myMinionsDied: number, oppMinionsDied: number, mySpellSchools: Array<SpellSchoolCountVM>, oppSpellSchools: Array<SpellSchoolCountVM>, myCardsDrawn: number, oppCardsDrawn: number, 
/**
 * 双方场上随从总攻击力（不含英雄）
 */
myBoardAtk: number, oppBoardAtk: number, 
/**
 * 我方本回合已打出的牌数（PLAY 块内；抄袭/捕鼠同源）
 */
myCardsPlayedThisTurn: number, oppCardsPlayedThisTurn: number, myCorpses: number, oppCorpses: number, myCorpsesSpent: number, oppCorpsesSpent: number, myExcavate: number, oppExcavate: number, myDragonsPlayed: number, oppDragonsPlayed: number, myMaxResources: number, oppMaxResources: number, 
/**
 * 下回合过载（OVERLOAD_OWED）
 */
myOverloadOwed: number, oppOverloadOwed: number, 
/**
 * 本回合锁定法力（OVERLOAD_LOCKED）
 */
myOverloadLocked: number, oppOverloadLocked: number, mySpellsThisTurn: number, oppSpellsThisTurn: number, mySpellsLastTurn: number, oppSpellsLastTurn: number, myElementalsThisTurn: number, oppElementalsThisTurn: number, myElementalsLastTurn: number, oppElementalsLastTurn: number, 
/**
 * 本局已用英雄技能次数（NUM_TIMES_HERO_POWER_USED_THIS_GAME）
 */
myHeroPower: number, oppHeroPower: number, 
/**
 * 本局已打出随从的不重复种族（万灵节）
 */
myTribes: Array<string>, oppTribes: Array<string>, 
/**
 * 本职业非中立牌打出次数（Lightray 等）
 */
myClassPlayed: number, oppClassPlayed: number, 
/**
 * 克苏恩攻/血加成（CTHUN_*_BUFF，展示时 +6）
 */
myCthunAtk: number, myCthunHp: number, oppCthunAtk: number, oppCthunHp: number, 
/**
 * 已召唤青玉次数（JADE_GOLEM；下一次体积 = n+1）
 */
myJade: number, oppJade: number, 
/**
 * 迦拉克隆祈求次数（INVOKE_COUNTER）
 */
myGalakrond: number, oppGalakrond: number, 
/**
 * 破碎的克苏恩已集齐件数 0–4
 */
myCthunPieces: number, oppCthunPieces: number, myPogo: number, oppPogo: number, myWatchPost: number, oppWatchPost: number, myLibram: number, oppLibram: number, myRelic: number, oppRelic: number, 
/**
 * 该侧手牌里深渊诅咒伤害合计（回合开始结算）。
 * 手牌有诅咒但缺 TAG_SCRIPT_DATA_NUM_1 时缺省（整侧隐藏，不默认 1）。
 */
myAbyssalCurse?: number, oppAbyssalCurse?: number, myImbue: number, oppImbue: number, 
/**
 * 星舰发射减费（STARSHIP_LAUNCH_COST_DISCOUNT）
 */
myStarship: number, oppStarship: number, 
/**
 * 本局已打出奥秘（SECRET mechanic）
 */
mySecrets: number, oppSecrets: number, mySecretsSynergy?: boolean, oppSecretsSynergy?: boolean, 
/**
 * 本局已打出神圣法术
 */
myHoly: number, oppHoly: number, myHolySynergy?: boolean, oppHolySynergy?: boolean, 
/**
 * 场上星舰零件（STARSHIP mechanic 随从）
 */
myStarshipPieces: number, oppStarshipPieces: number, 
/**
 * 本局法术总数
 */
mySpellsPlayed: number, oppSpellsPlayed: number, mySpellsPlayedSynergy?: boolean, oppSpellsPlayedSynergy?: boolean, 
/**
 * 本局连击牌
 */
myCombo: number, oppCombo: number, myComboSynergy?: boolean, oppComboSynergy?: boolean, 
/**
 * 本局他职业牌
 */
myOtherClass: number, oppOtherClass: number, myOtherClassSynergy?: boolean, oppOtherClassSynergy?: boolean, 
/**
 * 本局洗入牌库次数
 */
myShuffled: number, oppShuffled: number, myShuffledSynergy?: boolean, oppShuffledSynergy?: boolean, 
/**
 * 本局英雄攻击次数
 */
myHeroAttacks: number, oppHeroAttacks: number, myHeroAttacksSynergy?: boolean, oppHeroAttacksSynergy?: boolean, 
/**
 * 元素连续回合（含本回合）
 */
myElementalStreak: number, oppElementalStreak: number, myElementalStreakSynergy?: boolean, oppElementalStreakSynergy?: boolean, 
/**
 * 本局地标使用次数
 */
myLocationsUsed: number, oppLocationsUsed: number, myLocationsUsedSynergy?: boolean, oppLocationsUsedSynergy?: boolean, 
/**
 * 己方回合内英雄受伤合计
 */
myDamageOnTurn: number, oppDamageOnTurn: number, myDamageOnTurnSynergy?: boolean, oppDamageOnTurnSynergy?: boolean, 
/**
 * 本局龙进场数
 */
myDragonsSummoned: number, oppDragonsSummoned: number, myDragonsSummonedSynergy?: boolean, oppDragonsSummonedSynergy?: boolean, 
/**
 * 本局海盗进场数
 */
myPiratesSummoned: number, oppPiratesSummoned: number, myPiratesSummonedSynergy?: boolean, oppPiratesSummonedSynergy?: boolean, 
/**
 * 本局树人进场数
 */
myTreants: number, oppTreants: number, myTreantsSynergy?: boolean, oppTreantsSynergy?: boolean, 
/**
 * 本局树人阵亡数
 */
myTreantsDead: number, oppTreantsDead: number, myTreantsDeadSynergy?: boolean, oppTreantsDeadSynergy?: boolean, 
/**
 * 本局土灵魔像进场数
 */
myEarthenGolems: number, oppEarthenGolems: number, myEarthenGolemsSynergy?: boolean, oppEarthenGolemsSynergy?: boolean, 
/**
 * 本局不稳定的骷髅阵亡数
 */
myVolatileSkeletons: number, oppVolatileSkeletons: number, myVolatileSkeletonsSynergy?: boolean, oppVolatileSkeletonsSynergy?: boolean, 
/**
 * 本局艾尔文野猪阵亡数
 */
myElwynnBoars: number, oppElwynnBoars: number, myElwynnBoarsSynergy?: boolean, oppElwynnBoarsSynergy?: boolean, 
/**
 * 本局混乱触须打出数
 */
myChaoticTendrils: number, oppChaoticTendrils: number, myChaoticTendrilsSynergy?: boolean, oppChaoticTendrilsSynergy?: boolean, 
/**
 * 本局打出的非起始卡组牌
 */
myNotInDeck: number, oppNotInDeck: number, myNotInDeckSynergy?: boolean, oppNotInDeckSynergy?: boolean, 
/**
 * 本局过载总量（OVERLOAD_THIS_GAME）
 */
myOverloadGame: number, oppOverloadGame: number, myOverloadGameSynergy?: boolean, oppOverloadGameSynergy?: boolean, 
/**
 * 本局法术花费法力
 */
mySpellMana: number, oppSpellMana: number, mySpellManaSynergy?: boolean, oppSpellManaSynergy?: boolean, 
/**
 * 圣契减费合计
 */
myLibramReduction: number, oppLibramReduction: number, myLibramReductionSynergy?: boolean, oppLibramReductionSynergy?: boolean, 
/**
 * 我方发现次数（对手侧日志不可见）
 */
myDiscovers: number, myDiscoversSynergy?: boolean, 
/**
 * 我方手牌中的龙（对手手牌身份多未知，不提供）
 */
myDragonsInHand: number, myDragonsInHandSynergy?: boolean, 
/**
 * 无界空宇：双方抽/用/毁事件总数（单例，两侧同值）
 */
ceaseless: number, ceaselessSynergy?: boolean, myMinionsDiedThisTurn: number, oppMinionsDiedThisTurn: number, myCardsDrawnThisTurn: number, oppCardsDrawnThisTurn: number, myOverloadSynergy?: boolean, oppOverloadSynergy?: boolean, myElementalsSynergy?: boolean, oppElementalsSynergy?: boolean, 
/**
 * 卡组含已核实龙协同卡（Kazakusan / Zarimi）
 */
myDragonsSynergy?: boolean, 
/**
 * 对手已打出或已导入卡组含龙协同卡，不按职业猜测
 */
oppDragonsSynergy?: boolean, 
/**
 * 卡组含已核实挖掘协同卡
 */
myExcavateSynergy?: boolean, 
/**
 * 对手已打出或已导入卡组含挖掘协同卡
 */
oppExcavateSynergy?: boolean, 
/**
 * 卡组含已核实非 DK 尸体协同卡（Bygone Echoes）；DK 仍按职业 Auto
 */
myCorpsesSynergy?: boolean, oppCorpsesSynergy?: boolean, 
/**
 * 卡组含已核实学派协同卡（本局已施放学系）
 */
mySchoolsSynergy?: boolean, oppSchoolsSynergy?: boolean, myCthunSynergy?: boolean, oppCthunSynergy?: boolean, myJadeSynergy?: boolean, oppJadeSynergy?: boolean, myGalakrondSynergy?: boolean, oppGalakrondSynergy?: boolean, myCthunShatteredSynergy?: boolean, oppCthunShatteredSynergy?: boolean, myPogoSynergy?: boolean, oppPogoSynergy?: boolean, myWatchPostSynergy?: boolean, oppWatchPostSynergy?: boolean, myLibramSynergy?: boolean, oppLibramSynergy?: boolean, myRelicSynergy?: boolean, oppRelicSynergy?: boolean, myAbyssalSynergy?: boolean, oppAbyssalSynergy?: boolean, myImbueSynergy?: boolean, oppImbueSynergy?: boolean, myStarshipSynergy?: boolean, oppStarshipSynergy?: boolean, 
/**
 * 兆示层数（`HERALD_COLOSSAL_AMOUNT`，0 值不覆盖）
 */
myHerald?: number, oppHerald?: number, myHeraldSynergy?: boolean, oppHeraldSynergy?: boolean, 
/**
 * 上一回合打出的种族（Kindred）
 */
myKindredRaces?: Array<string>, oppKindredRaces?: Array<string>, 
/**
 * 上一回合施放的法术学派（Kindred）
 */
myKindredSchools?: Array<string>, oppKindredSchools?: Array<string>, myKindredSynergy?: boolean, oppKindredSynergy?: boolean, 
/**
 * 时空大盗拉法姆：已打出的不同拉法姆张数（满 9 张即斩杀）
 */
myRafaam?: number, oppRafaam?: number, myRafaamSynergy?: boolean, oppRafaamSynergy?: boolean, };

export type CounterBadgeTone = "turn" | "match" | "resource" | "tribe" | "card";

export type CounterBadgeVM = { 
/**
 * 计数器 id（`data-counter`）
 */
id: SpecialCounterId, 
/**
 * 哪一侧：`mine` 进卡组面板的 `#deck-counters`、`opp` 进对手面板的 `#opp-counters`
 */
side: CounterSide, 
/**
 * 所属小节（`tone-*` 类）
 */
tone: CounterBadgeTone, 
/**
 * 标签（`.counter-label`）：恒为 `counter.<id>`
 */
label: UiText, 
/**
 * 数值（`.counter-val`）
 */
text: UiText, 
/**
 * 悬停详情（title 与文字浮窗正文）：`标签 · 数值` 换行接 `counterTip.<id>`
 */
tip?: UiText, 
/**
 * 默认收起态里露出（每侧前 6 枚；锁定穿透时全为 true）；false 的计入「+N」，渲染层展开后照样画
 */
visible: boolean, 
/**
 * 数值本身是坏消息（疲劳即将致命）：`.bad` + ▼ 形状；只写 `true`
 */
danger?: boolean, 
/**
 * 数值文案恰为 `0`：`.zero` 降级；只写 `true`
 */
zero?: boolean, };

export type EffectKind = "weapon" | "quest" | "location";

export type EffectVM = { cardId: string, name: string, cost: number, kind: EffectKind, progress?: number, total?: number, 
/**
 * 武器：当前耐久 = durability - damage
 */
durability?: number, damage?: number, 
/**
 * 武器当前攻击
 */
atk?: number, 
/**
 * 地标：剩余冷却回合
 */
cooldown?: number, 
/**
 * 地标：剩余使用次数（TAG_SCRIPT_DATA_NUM_1，>0 才有）
 */
uses?: number, 
/**
 * 武器行右端的文案（TS `overlayHud.ts` `effectsSection`；剩余耐久 = 耐久 − 已受伤害，不低于 0）：有攻击时原样
 * `攻/剩余耐久`（缺耐久只写攻）；只有耐久时 `overlay.weaponDurability{n}`（「耐久 {n}」）。非武器缺省
 *（WASM 批 4 O-02；r13 起由裸串改为 `UiText`，渲染层不再自己补「只有耐久」那一支的单位）
 */
atkDurability?: UiText, 
/**
 * 任务已达成（进度 ≥ 目标且目标 > 0）；只写 true（WASM 批 4 O-02）
 */
done?: boolean, };

export type EffectsVM = { mine: Array<EffectVM>, opp: Array<EffectVM>, };

export type CoinPlay = "coin" | "play";

export type UnsupportedMode = "mercenaries";

export type GameVM = { inGame: boolean, turn: number, myTurn: boolean, gameType?: string, formatType?: string, myClass?: string, result?: string, 
/**
 * 当前回合开始墙钟时间（epoch ms）；catchup / 非对局时缺省
 */
turnStartedAt?: number, 
/**
 * 思考秒数（可能是小数，故 f64）
 */
myThinkSec: number, oppThinkSec: number, 
/**
 * 开局先后手；调度窗口未看全手牌时缺省，不猜
 */
coinPlay?: CoinPlay, 
/**
 * STEP=BEGIN_MULLIGAN 期间为 true；进入 MAIN_* 回合后清除
 */
duringMulligan?: boolean, 
/**
 * 本局 pending 事件缓冲曾溢出丢最旧（P3-25）
 */
pendingOverflow?: boolean, 
/**
 * 本局 localPlayer 至今未解析（L-23）
 */
localUnresolved?: boolean, 
/**
 * 日志无法完整跟踪的模式；有值时 UI 只提示、不造假面板
 */
unsupportedMode?: UnsupportedMode, 
/**
 * 构筑英雄剩余生命（HEALTH−DAMAGE）；战棋或缺标签缺省
 */
myHeroHp?: number, myHeroArmor?: number, oppHeroHp?: number, oppHeroArmor?: number, 
/**
 * 构筑剩余法力（RESOURCES − RESOURCES_USED）；战棋走金币，不填
 */
myMana?: number, oppMana?: number, 
/**
 * 本回合法力水晶数（RESOURCES）
 */
myManaMax?: number, oppManaMax?: number, 
/**
 * 构筑英雄当前攻击（武器 + 增益）
 */
myHeroAtk?: number, oppHeroAtk?: number, 
/**
 * 当前法术伤害（CURRENT_SPELLPOWER）
 */
mySpellPower?: number, oppSpellPower?: number, 
/**
 * 本局开始墙钟（epoch ms）；catchup / 非对局时缺省
 */
matchStartedAt?: number, 
/**
 * 本局打出序列已超长被截断（L9）。
 *
 * TS 声明是字面量类型 `true`（不是 `boolean`）——Rust 没有字面量类型，
 * 用 `Option<bool>` 表达「缺省 / true」，写入方只许写 `Some(true)`。
 */
playTimelineTruncated?: boolean, 
/**
 * 当前是竞技场局（`GT_ARENA` / `GT_UNDERGROUND_ARENA`，WASM 批 1；渲染层 `isArenaGameType` 的宿主版，
 * 卡组名为空时按它回退到 `gt.<gameType>`）。帧装配时由 `hm-app` 叠上，只写 `Some(true)`，否则缺省
 */
isArena?: boolean, 
/**
 * 主播遮罩主贴片（默认档，WASM 批 4 O-07g）的收起时刻（epoch ms，宿主墙钟）：主播模式开着且对局中才给。
 * 起点取本局开始与对局中途打开主播模式两者较晚的那个，加 20 秒；渲染层 now 小于它即在窗口内，
 * 到点自己挂定时器收起（常驻档与预览不看它）
 */
streamerMaskUntil?: number, };

export type DiscoverCardVM = { cardId: string, name: string, cost: number, 
/**
 * 竞技场发现：出现在 Firestone discover/latest 池里
 */
inArenaPool?: boolean, 
/**
 * 构筑云统计抽到胜率 0–100；样本不足缺省
 */
wr?: number, wrN?: number, };

export type DiscoverVM = { sourceName?: string, cards: Array<DiscoverCardVM>, };

export type StreakResult = "WON" | "LOST";

export type StreakVM = { result: StreakResult, count: number, };

export type SessionRecapVM = { wins: number, losses: number, tied: number, streak?: StreakVM, bgGames: number, bgAvgPlace?: number, 
/**
 * 今日名次墙：下标 0=第1名 次数，长度最多 8
 */
bgPlaces?: Array<number>, bgTop1?: number, bgTop4?: number, 
/**
 * 今日首末局官方/内存段位差；缺样本缺省。可正可负，故有符号
 */
bgRatingDelta?: number, 
/**
 * B3-11：上面的 bg* 只算单人局；Duo（名次 1–4、独立的 Duo 分）另起一桶，没有 Duo 局时全部缺省
 */
bgDuoGames?: number, bgDuoAvgPlace?: number, bgDuoTop1?: number, 
/**
 * Duo 以前二为胜
 */
bgDuoTop2?: number, bgDuoRatingDelta?: number, 
/**
 * WP-4B（F1-04）：今日 Duo 名次墙，下标 0 = 第 1 名，长度 4；没有 Duo 局时缺省
 */
bgDuoPlaces?: Array<number>, };
