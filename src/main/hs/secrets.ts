/**
 * 奥秘助手的触发规则表：记录"我做了某动作而奥秘没有触发"时可以排除的奥秘。
 * key 为基础 cardId（核心系列 CORE_ 前缀在匹配时会被归一化）。
 * 不在表里的奥秘不会被自动排除（仍会显示在候选列表中，可手动排除），
 * 因此新卡/条件复杂的奥秘缺失时不会产生误判。
 *
 * 条件型奥秘（"动作发生但不一定触发"，如场满时镜像实体不生效）另见
 * SECRET_TRIGGER_CONDITIONS：仅当条件确认满足时才允许自动排除，
 * 无法确认时宁可漏排除也不误排除。
 */

import { stripSetPrefix } from '../../shared/cardId.js';
import { ruleTable, type RuleTable } from './ruleMeta';

export type SecretTrigger =
  | 'MINION_PLAYED' // 我方打出随从
  | 'SPELL_PLAYED' // 我方使用法术
  | 'ATTACK_HERO' // 我方攻击对方英雄（任意单位）
  | 'ATTACK_HERO_BY_MINION' // 我方随从攻击对方英雄
  | 'ATTACK_MINION' // 我方攻击对方随从
  | 'ATTACK_BY_MINION' // 我方随从发起攻击（任意目标）
  | 'ATTACK_ANY' // 我方发起任意攻击
  | 'OPP_MINION_DIED' // 对方随从死亡
  | 'END_MY_TURN' // 我方回合结束
  | 'CARD_DRAWN' // 我方从牌库抽牌（Shenanigans 第二张）
  | 'CARD_PLAYED' // 我方打出任意牌（Azerite Vein：本回合入手）
  | 'MINION_DEALT_DAMAGE'; // 我方随从单次造成伤害（powerLog damage 事件；清算 CS3_016 用）

export const SECRET_TRIGGERS: Record<string, SecretTrigger[]> = {
  // ---- 法师 ----
  EX1_294: ['MINION_PLAYED'], // 镜像实体
  EX1_287: ['SPELL_PLAYED'], // 法术反制
  LOOT_101: ['MINION_PLAYED'], // 爆炸符文
  ICC_082: ['MINION_PLAYED'], // 寒冰克隆
  CFM_620: ['MINION_PLAYED'], // 变形药水
  MAW_006: ['MINION_PLAYED'], // 异议
  EX1_289: ['ATTACK_HERO'], // 寒冰护体
  EX1_594: ['ATTACK_HERO_BY_MINION'], // 蒸发
  ULD_239: ['ATTACK_HERO_BY_MINION'], // 火焰结界
  REV_516: ['ATTACK_HERO_BY_MINION'], // 复仇之像
  BT_003: ['SPELL_PLAYED'], // 虚空之风传送门
  UNG_024: ['SPELL_PLAYED'], // 法术共鸣
  FP1_018: ['OPP_MINION_DIED'], // 复制
  AT_002: ['OPP_MINION_DIED'], // 轮回
  BAR_812: ['ATTACK_MINION'], // 绿洲盟军
  TRL_400: ['ATTACK_MINION'], // 裂魂残像
  JAIL_315: ['ATTACK_BY_MINION'], // 秘法误导：敌方随从攻击→变形为 1/1（2026 紫罗兰监狱）
  END_024: ['END_MY_TURN'], // 无穷烈焰：敌方回合结束对其最高生命随从造成无限伤害（条件见下表）
  DEEP_000: ['END_MY_TURN'], // 召唤结界：奥秘方回合开始召唤其最高费随从复制（狂野；条件见下表）
  // ---- 猎人 ----
  EX1_611: ['ATTACK_BY_MINION'], // 冰冻陷阱
  EX1_610: ['ATTACK_HERO'], // 爆炸陷阱
  EX1_554: ['ATTACK_MINION'], // 毒蛇陷阱
  ICC_200: ['ATTACK_MINION'], // 眼镜蛇陷阱
  BT_203: ['ATTACK_MINION'], // 集群战术
  TTN_504: ['ATTACK_MINION'], // 诱骗诡计
  LOOT_079: ['ATTACK_HERO'], // 游荡怪物
  EX1_533: ['ATTACK_HERO'], // 误导
  AT_060: ['ATTACK_HERO'], // 捕熊陷阱
  EX1_609: ['MINION_PLAYED'], // 狙击
  CFM_026: ['MINION_PLAYED'], // 军备宝箱
  NX2_013: ['MINION_PLAYED'], // 僵尸蜂群
  KAR_004: ['SPELL_PLAYED'], // 豹子戏法
  ULD_152: ['SPELL_PLAYED'], // 压感陷阱
  AV_226: ['SPELL_PLAYED'], // 冰霜陷阱
  GIL_577: ['MINION_PLAYED', 'SPELL_PLAYED'], // 捕鼠陷阱：一回合打出第 3 张牌（2026 核心；条件见下表）
  MAW_010: ['MINION_PLAYED', 'SPELL_PLAYED'], // 否决动议：一回合打出第 3 张牌（狂野；条件见下表）
  // 失时往生（TIME_620）：友方随从"在打出后的下一回合"死亡时复活——
  // 死亡窗口的官方判定口径未实证，永不自动排除（宁可漏排除）
  TIME_620: ['OPP_MINION_DIED'],
  // 暗藏深意（JAM_003）：对手回合结束且法力耗尽——剩余法力日志不可知，永不自动排除
  JAM_003: ['END_MY_TURN'],
  DMF_123: ['END_MY_TURN'], // 打开兽笼：奥秘方回合开始且恰有两个随从（狂野；条件见下表）
  TSC_929: ['OPP_MINION_DIED'], // Emergency Maneuvers：友方随从死亡召唤休眠复制
  MIS_105: ['MINION_PLAYED', 'SPELL_PLAYED'], // Bargain Bin：打出随从/法术/武器后抽另外两类（武器打出无触发，只漏排除）
  // ---- 圣骑士 ----
  EX1_379: ['MINION_PLAYED'], // 忏悔
  EX1_130: ['ATTACK_ANY'], // 崇高牺牲
  EX1_136: ['OPP_MINION_DIED'], // 救赎
  FP1_020: ['OPP_MINION_DIED'], // 复仇
  DAL_570: ['SPELL_PLAYED'], // 永不屈服
  CFM_800: ['OPP_MINION_DIED'], // 战术撤离
  BOT_908: ['ATTACK_MINION'], // 自动防御矩阵
  // 公正审判（Judgment of Justice）：敌方随从发起攻击时将其变为 1/1
  WC_033: ['ATTACK_BY_MINION'],
  // 神圣试炼（Sacred Trial）：对手场上已有 ≥3 随从时再打出随从才触发（条件见下表）
  LOE_027: ['MINION_PLAYED'],
  EX1_132: ['ATTACK_HERO'], // 以眼还眼
  AT_073: ['END_MY_TURN'], // 争强好胜 Competitive Spirit：我方回合结束→对手回合开始
  DMF_236: ['SPELL_PLAYED'], // 我的天啊 Oh My Yogg!：对方施放法术时改为随机同费
  GIL_903: ['MINION_PLAYED', 'SPELL_PLAYED'], // Hidden Wisdom：一回合打出第 3 张牌抽 2
  BAR_550: ['MINION_PLAYED', 'SPELL_PLAYED'], // Galloping Savior：一回合打出第 3 张牌召唤嘲讽
  // 清算 Reckoning：敌方（=动作方）随从单次造成 ≥3 伤害则摧毁之（条件见下表；
  // 伤害口径为 powerLog damage 事件 = DAMAGE 标签单次增量，2026-08 与 HDT
  // TagChangeActions（value-prevValue）核实同源）
  CS3_016: ['MINION_DEALT_DAMAGE'],
  // ---- 潜行者 ----
  BT_707: ['MINION_PLAYED'], // 伏击
  REV_828: ['MINION_PLAYED'], // 绑架
  LOOT_204: ['OPP_MINION_DIED'], // 诈死
  BT_042: ['ATTACK_MINION'], // 偷天换日
  LOOT_210: ['ATTACK_HERO_BY_MINION'], // 叛变
  DMF_513: ['ATTACK_HERO_BY_MINION'], // 暗影克隆
  LOOT_214: ['ATTACK_HERO'], // 闪避
  BT_709: ['SPELL_PLAYED'], // 邪恶计谋
  REV_827: ['SPELL_PLAYED'], // 缠人处境
  SCH_706: ['END_MY_TURN'], // 抄袭
  MAW_018: ['END_MY_TURN'], // Perjury：奥秘方回合开始发现并施放另一职业奥秘
  // 双面生意（REV_825）：对手花光全部法力——剩余法力日志不可知，永不自动排除
  REV_825: ['END_MY_TURN'],
  WW_422: ['CARD_PLAYED'], // Azerite Vein：打出本回合刚入手的牌
  YOP_017: ['CARD_DRAWN'], // Shenanigans：一回合抽到第 2 张牌
};

/*
 * ---- 伤害维度评估后仍维持「不自动排除」的奥秘（2026-08 逐条复核，宁可漏排除）----
 *
 * 寒冰屏障 Ice Block（EX1_295）：评估后明确放弃自动排除。
 *   「宣告致死伤害（PREDAMAGE ≥ 剩余生命+护甲）而奥秘未触发」的各分支：
 *   a) 英雄真死 → 对局结束，排除无意义；
 *   b) 寒冰屏障真在场 → 必然触发揭示，现有「触发揭示作废整批排除」机制已覆盖；
 *   c) 英雄存活且无揭示 → 只可能是免疫/伤害被其他效果改写/多段结算错位——
 *      恰好全部是必须防御「不排除」的歧义场景。
 *   即该排除唯一可达的信息分支就是它必须放弃的分支，收益为零、误排除风险为正。
 *   旁证：现版 HDT（master，2026-08 核实 Secrets/SecretsEventHandler.cs 全文）
 *   也没有 Ice Block 自动排除，PREDAMAGE 标签仅用于其自伤计数器的增量校验。
 *   因此本项目不解析 PREDAMAGE、不做寒冰屏障排除（仅手动）。
 *
 * 扰咒术 Spellbender（tt_010）：需「法术指定随从目标」信息（HDT 依赖 CARD_TARGET
 *   标签且要等 50ms 才稳定）；本项目不跟踪法术目标，不做。
 * 英雄技能奥秘（如 Dart Trap LOE_021）：无英雄技能语义事件流，不做。
 * Rigged Faire Game：需「奥秘方本回合是否受过伤」的 DAMAGE 增量+护甲减量合并口径，
 *   还需先后手回合号修正（HDT 用 FIRST_PLAYER 差一回合），未经真实日志实证，不做。
 */

/**
 * 触发条件上下文：由 tracker 在触发时刻采集。
 * 字段缺省（undefined）表示"无法确认"，此时条件型奥秘一律不排除。
 */
export interface SecretTriggerCtx {
  /** 奥秘所有者（对手）场上随从数 */
  ownerMinionsInPlay?: number;
  /** 奥秘所有者场上占格数（随从+地标；召唤类满场判定用，缺省回退随从数） */
  ownerBoardOccupancy?: number;
  /** 触发动作方（我方）场上随从数；MINION_PLAYED 时为打出该随从之前的数量 */
  actorMinionsInPlay?: number;
  /** 奥秘所有者手牌数 */
  ownerHandSize?: number;
  /** 动作方本回合已打出的牌数（抄袭用） */
  actorCardsPlayedThisTurn?: number;
  /** 动作方本回合已从牌库抽牌数（含本张；Shenanigans 用） */
  actorCardsDrawnThisTurn?: number;
  /**
   * 刚打出的牌是否本回合才入手（非调度/开局）。
   * 未知时省略，Azerite Vein 不得排除。
   */
  playedEnteredHandThisTurn?: boolean;
  /** 攻击事件：目标当前带圣盾（自动防御矩阵不触发） */
  targetHasDivineShield?: boolean;
  /** 攻击事件：攻击者是英雄（误导需要第三方可选目标） */
  attackerIsHero?: boolean;
  /** OPP_MINION_DIED：死亡随从带亡语（救赎/轮回可能被亡语召唤抢占场位） */
  diedHasDeathrattle?: boolean;
  /** 当前是动作方回合（绿洲盟军等排除 Hysteria 式敌回合攻击） */
  isActorTurn?: boolean;
  /**
   * 奥秘所有者场上有卡库未确认类型的实体。
   * 「恰好 N 个随从」类条件在未知实体存在时不得用下界计数下结论。
   */
  ownerHasUnknownInPlay?: boolean;
  /**
   * MINION_DEALT_DAMAGE：我方随从本次单笔造成的伤害量（DAMAGE 标签一次增量）。
   * 护甲吸收的部分不产生 DAMAGE 增量、多段/多目标不累加——单笔口径是真实
   * 造成量的下界，只会低估（漏排除方向安全）。未知时省略，清算不得排除。
   */
  minionDamageDealt?: number;
}

/** 奥秘方场上有空位（召唤类触发前提）：优先占格口径（随从+地标），缺省回退随从数 */
function ownerBoardFree(c: SecretTriggerCtx): boolean {
  const n = c.ownerBoardOccupancy ?? c.ownerMinionsInPlay;
  return n != null && n < 7;
}

/**
 * 条件型奥秘的排除前置判断：动作发生 ≠ 一定触发，只有条件确认满足
 * （返回 true）而奥秘仍未触发时才可排除；返回 false 则保留候选。
 * 宁可漏排除也不要误排除。
 */
const CONDITIONAL_SECRETS: Record<string, (ctx: SecretTriggerCtx) => boolean> = {
  // ---- 召唤/复制类：奥秘方场满（随从+地标占格）不触发（HDT FreeSpaceOnBoard 同口径）----
  EX1_294: ownerBoardFree, // 镜像实体
  EX1_130: ownerBoardFree, // 崇高牺牲（召唤防御者）
  EX1_554: ownerBoardFree, // 毒蛇陷阱
  ICC_200: ownerBoardFree, // 眼镜蛇陷阱
  BT_203: ownerBoardFree, // 集群战术
  TRL_400: ownerBoardFree, // 裂魂残像
  LOOT_079: ownerBoardFree, // 游荡怪物
  AT_060: ownerBoardFree, // 捕熊陷阱
  DMF_513: ownerBoardFree, // 暗影克隆（补丁 20.0 实锤：满场不触发）
  REV_516: ownerBoardFree, // 复仇之像
  KAR_004: ownerBoardFree, // 豹子戏法
  BT_003: ownerBoardFree, // 虚空之风传送门
  REV_827: ownerBoardFree, // 缠人处境
  BT_707: ownerBoardFree, // 伏击
  NX2_013: ownerBoardFree, // 僵尸蜂群
  // 绿洲盟军：召唤 + 仅动作方回合的攻击（排除 Hysteria 式敌回合攻击）
  BAR_812: (c) => ownerBoardFree(c) && c.isActorTurn === true,
  // ---- 入手类：奥秘方满手（10）不触发（HDT FreeSpaceInHand 同口径）----
  ICC_082: (c) => c.ownerHandSize != null && c.ownerHandSize < 10, // 寒冰克隆
  FP1_018: (c) => c.ownerHandSize != null && c.ownerHandSize < 10, // 复制
  CFM_800: (c) => c.ownerHandSize != null && c.ownerHandSize < 10, // 战术撤离
  LOOT_204: (c) => c.ownerHandSize != null && c.ownerHandSize < 10, // 诈死
  UNG_024: (c) => c.ownerHandSize != null && c.ownerHandSize < 10, // 法术共鸣（复制入手）
  BT_709: (c) => c.ownerHandSize != null && c.ownerHandSize < 10, // 邪恶计谋（抽牌）
  // ---- 场面/动作条件 ----
  // 神圣试炼：打出前我方场上已有 ≥3 个随从才触发（第 4 个入场）
  LOE_027: (c) => c.actorMinionsInPlay != null && c.actorMinionsInPlay >= 3,
  // 争强好胜：对手回合开始时场上至少 1 个随从才触发。已知误差：对手回合开始先于
  // 本奥秘结算的清场（如末日预言者）会造成罕见误排除，与 HDT 同口径接受
  AT_073: (c) => c.ownerMinionsInPlay != null && c.ownerMinionsInPlay >= 1,
  // 叛变：攻击者改打相邻随从——攻击者必须有相邻随从（我方场上 ≥2 才可能）
  LOOT_210: (c) => c.actorMinionsInPlay != null && c.actorMinionsInPlay >= 2,
  // 压感陷阱：消灭一个敌方（=动作方）随从，动作方场上无随从时不触发
  ULD_152: (c) => c.actorMinionsInPlay != null && c.actorMinionsInPlay >= 1,
  // 永不屈服：己方随从 +2 生命，奥秘方场上无随从时不触发
  DAL_570: (c) => c.ownerMinionsInPlay != null && c.ownerMinionsInPlay >= 1,
  // 误导：需要第三方可选目标；英雄攻击英雄且场上无他人时不触发 → 英雄攻击一律不排除（保守）
  EX1_533: (c) => c.attackerIsHero === false,
  // 自动防御矩阵：被攻击随从已有圣盾时不触发
  BOT_908: (c) => c.targetHasDivineShield === false,
  // 抄袭：动作方本回合打出过牌才触发
  SCH_706: (c) => c.actorCardsPlayedThisTurn != null && c.actorCardsPlayedThisTurn >= 1,
  // 捕鼠陷阱：动作方一回合打出第 3 张牌才触发（召唤 6/6 需空位）。
  // 武器/英雄牌打出不产生 MINION/SPELL_PLAYED 触发→只会漏排除，方向安全
  GIL_577: (c) =>
    c.actorCardsPlayedThisTurn != null && c.actorCardsPlayedThisTurn >= 3 && ownerBoardFree(c),
  // 否决动议：同捕鼠陷阱的出牌计数门，直伤无场地条件
  MAW_010: (c) => c.actorCardsPlayedThisTurn != null && c.actorCardsPlayedThisTurn >= 3,
  // Hidden Wisdom：同否决动议的出牌计数门，抽牌无场地条件
  GIL_903: (c) => c.actorCardsPlayedThisTurn != null && c.actorCardsPlayedThisTurn >= 3,
  // Galloping Savior：同捕鼠陷阱（第 3 张 + 召唤需空位）
  BAR_550: (c) =>
    c.actorCardsPlayedThisTurn != null && c.actorCardsPlayedThisTurn >= 3 && ownerBoardFree(c),
  // Emergency Maneuvers：召唤休眠复制需空位；亡语/复生可能抢格，不确定则不排除
  TSC_929: (c) => ownerBoardFree(c) && c.diedHasDeathrattle === false,
  // Perjury：发现入手，满手不触发
  MAW_018: (c) => c.ownerHandSize != null && c.ownerHandSize < 10,
  // Bargain Bin：抽 2 张，满手不触发；武器打出无对应触发（只漏排除）
  MIS_105: (c) => c.ownerHandSize != null && c.ownerHandSize < 10,
  // 无穷烈焰：敌方（动作方）回合结束需其场上有随从（伤害目标）
  END_024: (c) => c.actorMinionsInPlay != null && c.actorMinionsInPlay >= 1,
  // 召唤结界：奥秘方回合开始需其场上有随从（复制来源）且有空位
  DEEP_000: (c) => c.ownerMinionsInPlay != null && c.ownerMinionsInPlay >= 1 && ownerBoardFree(c),
  // 打开兽笼："恰好控制两个随从"。未知实体不进 minionsInPlay 只进占格，
  // 真实 3 只可能被计成 2 → 有未知时不下 ===2 结论（宁可漏排除）
  DMF_123: (c) =>
    c.ownerHasUnknownInPlay !== true &&
    c.ownerMinionsInPlay != null &&
    c.ownerMinionsInPlay === 2 &&
    ownerBoardFree(c),
  // Azerite Vein：复制入手，满手不触发；未确认「本回合入手」不排除
  WW_422: (c) =>
    c.playedEnteredHandThisTurn === true && c.ownerHandSize != null && c.ownerHandSize < 10,
  // Shenanigans：本回合第 2 张抽牌才触发
  YOP_017: (c) => c.actorCardsDrawnThisTurn != null && c.actorCardsDrawnThisTurn >= 2,
  // 救赎/轮回：死亡随从腾出自己的场位，但亡语召唤 / 复生先结算可能抢占——带亡语或复生时不排除
  EX1_136: (c) => c.diedHasDeathrattle === false,
  AT_002: (c) => c.diedHasDeathrattle === false,
  // 清算：敌方（=动作方）随从单次造成 ≥3 伤害才触发。
  // isActorTurn 总闸：奥秘不在其控制者回合触发——Hysteria 式对手回合强迫我方随从
  // 攻击不得排除（HDT 未做此闸，本项目更严；闸门先例见绿洲盟军 BAR_812）。
  // 「该随从结算后仍存活」无法进纯 ctx（是落账时刻的状态），由 tracker 在落账边界用
  // requireInPlayEntityId 把关：清算要摧毁该随从，随从已阵亡/离场则可能未触发
  // （HDT 同口径：等待结算后查 dealer.Health>0 且未进坟场）。
  CS3_016: (c) => c.minionDamageDealt != null && c.minionDamageDealt >= 3 && c.isActorTurn === true,
};

/**
 * 永不自动排除的奥秘（条件在日志里不可知或口径未实证；见上方评估注释）。
 * 这是唯一一份「仅手动」表达：SECRET_TRIGGER_CONDITIONS 里的常量 false 条件由此派生（C-07），
 * 只加 Set 不会漏条件，只加条件不会漏 UI 标记。
 */
export const SECRET_MANUAL_ONLY_IDS: ReadonlySet<string> = new Set([
  'TIME_620', // 失时往生：死亡窗口（打出后的下一回合）判定口径未实证
  'JAM_003', // 暗藏深意：对手回合结束且法力耗尽——剩余法力日志不可知
  'REV_825', // 双面生意：对手花光全部法力——同上
  'CFM_026', // 军备宝箱：需要奥秘方手牌里有随从——日志不可知
  'FP1_020', // 复仇：需要死亡结算后仍有存活友方随从；群体死亡逐条到达，无法可靠确认
]);

const NEVER = (): boolean => false;

export const SECRET_TRIGGER_CONDITIONS: Record<string, (ctx: SecretTriggerCtx) => boolean> = {
  ...CONDITIONAL_SECRETS,
  ...Object.fromEntries([...SECRET_MANUAL_ONLY_IDS].map((id) => [id, NEVER])),
};

/** 规则表登记（C-12）：触发表内全是奥秘法术；条件表 / 仅手动表必须是触发表的子集。 */
export const SECRET_RULE_TABLES: readonly RuleTable[] = [
  ruleTable(
    'SECRET_TRIGGERS',
    'HSJSON enUS cards.json',
    '2026-09-09',
    Object.keys(SECRET_TRIGGERS),
    {
      types: ['SPELL'],
      mechanic: 'SECRET',
    },
  ),
];

export interface SecretTriggerInfo {
  /** 会被哪些我方动作检验（触发表；空 = 不在表内） */
  triggers: SecretTrigger[];
  /** 不在触发表 / 明确永不自动排除：只能手动排除 */
  manualOnly: boolean;
  /** 动作发生也未必触发（满场 / 满手 / 出牌数等条件），排除更保守 */
  conditional: boolean;
}

/** 奥秘助手 UI 用：某候选会被哪类动作检验、是否仅手动、是否条件型 */
export function secretTriggerInfo(cardId: string): SecretTriggerInfo {
  const nid = normalizeSecretId(cardId);
  const triggers = SECRET_TRIGGERS[nid] ?? [];
  const manualOnly = triggers.length === 0 || SECRET_MANUAL_ONLY_IDS.has(nid);
  const conditional = !manualOnly && !!SECRET_TRIGGER_CONDITIONS[nid];
  return { triggers, manualOnly, conditional };
}

/** 核心系列/复刻卡归一化到基础 id（触发表按基础 id 索引） */
const SECRET_ID_ALIASES: Record<string, string> = {
  // Caverns of Time 狙击复刻，前缀不是 CORE_/VAN_，剥前缀对不上 EX1_609
  WON_018: 'EX1_609',
};

export function normalizeSecretId(cardId: string): string {
  const base = stripSetPrefix(cardId);
  return SECRET_ID_ALIASES[base] ?? base;
}

/** 触发 → 候选奥秘 id 的倒排索引（模块加载时建一次，不再每次触发重建 70 项表；C-15） */
const SECRETS_BY_TRIGGER: ReadonlyMap<SecretTrigger, readonly string[]> = (() => {
  const m = new Map<SecretTrigger, string[]>();
  for (const [id, triggers] of Object.entries(SECRET_TRIGGERS)) {
    for (const t of triggers) {
      const list = m.get(t);
      if (list) list.push(id);
      else m.set(t, [id]);
    }
  }
  return m;
})();

/**
 * 返回该动作可排除的奥秘列表。
 * 条件型奥秘仅在 ctx 能确认条件满足时列入；不传 ctx（或字段缺失）时一律保留。
 */
export function secretsEliminatedBy(trigger: SecretTrigger, ctx?: SecretTriggerCtx): string[] {
  const out: string[] = [];
  const c = ctx ?? {};
  for (const id of SECRETS_BY_TRIGGER.get(trigger) ?? []) {
    const cond = SECRET_TRIGGER_CONDITIONS[id];
    if (cond && !cond(c)) continue;
    out.push(id);
  }
  return out;
}

/**
 * 创建者 RELATED 全是奥秘时，返回归一化 id；混有非奥秘或空池则不下结论。
 */
export function secretIdsFromRelatedCards(
  related: readonly { id: string; type?: string; mechanics?: readonly string[] }[],
): string[] | undefined {
  if (!related.length) return undefined;
  const ids: string[] = [];
  const seen = new Set<string>();
  for (const c of related) {
    if (!c?.id) continue;
    if (c.type === 'ENCHANTMENT') continue;
    const isSecret = c.type === 'SPELL' && !!c.mechanics?.includes('SECRET');
    if (!isSecret) return undefined;
    const nid = normalizeSecretId(c.id);
    if (!nid || seen.has(nid)) continue;
    seen.add(nid);
    ids.push(nid);
  }
  return ids.length ? ids : undefined;
}

/**
 * 在职业池上把「来源不可能」的奥秘标成排除。
 * 允许集与职业池无交集时整表放弃（fail-close，不把候选洗空）。
 */
export function secretSourceEliminations(
  poolIds: readonly string[],
  allowed: readonly string[] | undefined,
): string[] {
  if (!allowed?.length || poolIds.length === 0) return [];
  const allow = new Set(allowed.map(normalizeSecretId));
  const out: string[] = [];
  for (const id of poolIds) {
    const nid = normalizeSecretId(id);
    if (!allow.has(nid)) out.push(nid);
  }
  if (out.length === poolIds.length) return [];
  return out;
}
