/**
 * 奥秘助手的触发规则表：记录"我做了某动作而奥秘没有触发"时可以排除的奥秘。
 * key 为基础 cardId（核心系列 CORE_ 前缀在匹配时会被归一化）。
 * 不在表里的奥秘不会被自动排除（仍会显示在候选列表中，可手动排除），
 * 因此新卡/条件复杂的奥秘缺失时不会产生误判。
 */

export type SecretTrigger =
  | 'MINION_PLAYED' // 我方打出随从
  | 'SPELL_PLAYED' // 我方使用法术
  | 'ATTACK_HERO' // 我方攻击对方英雄（任意单位）
  | 'ATTACK_HERO_BY_MINION' // 我方随从攻击对方英雄
  | 'ATTACK_MINION' // 我方攻击对方随从
  | 'ATTACK_BY_MINION' // 我方随从发起攻击（任意目标）
  | 'ATTACK_ANY' // 我方发起任意攻击
  | 'OPP_MINION_DIED' // 对方随从死亡
  | 'END_MY_TURN'; // 我方回合结束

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
  // ---- 圣骑士 ----
  EX1_379: ['MINION_PLAYED'], // 忏悔
  EX1_130: ['ATTACK_ANY'], // 崇高牺牲
  EX1_136: ['OPP_MINION_DIED'], // 救赎
  FP1_020: ['OPP_MINION_DIED'], // 复仇
  DAL_570: ['SPELL_PLAYED'], // 永不屈服
  CFM_800: ['OPP_MINION_DIED'], // 战术撤离
  BOT_908: ['ATTACK_MINION'], // 自动防御矩阵
  WC_033: ['ATTACK_BY_MINION'], // 公正审判
  EX1_132: ['ATTACK_HERO'], // 以眼还眼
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
};

/** 核心系列/复刻卡归一化到基础 id */
export function normalizeSecretId(cardId: string): string {
  return cardId.replace(/^CORE_/, '').replace(/^VAN_/, '');
}

export function secretsEliminatedBy(trigger: SecretTrigger): string[] {
  const out: string[] = [];
  for (const [id, triggers] of Object.entries(SECRET_TRIGGERS)) {
    if (triggers.includes(trigger)) out.push(id);
  }
  return out;
}
