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
  ICC_082: ['MINION_PLAYED'], // 冰冻复制品
  CFM_620: ['MINION_PLAYED'], // 变形药水
  EX1_289: ['ATTACK_HERO'], // 寒冰屏障
  EX1_594: ['ATTACK_HERO_BY_MINION'], // 蒸发
  DAL_575: ['ATTACK_HERO_BY_MINION'], // 火焰结界
  DRG_270: ['SPELL_PLAYED'], // 虚灵之风传送门
  FP1_018: ['OPP_MINION_DIED'], // 复制
  // ---- 猎人 ----
  EX1_611: ['ATTACK_BY_MINION'], // 冰冻陷阱
  EX1_610: ['ATTACK_HERO'], // 爆炸陷阱
  EX1_554: ['ATTACK_MINION'], // 蛇形陷阱
  ICC_200: ['ATTACK_MINION'], // 毒击陷阱
  LOOT_079: ['ATTACK_HERO'], // 游荡怪物
  EX1_533: ['ATTACK_HERO'], // 误导
  AT_060: ['ATTACK_HERO'], // 熊怪陷阱
  EX1_609: ['MINION_PLAYED'], // 狙击
  KAR_004: ['SPELL_PLAYED'], // 猫的把戏
  BAR_034: ['ATTACK_MINION'], // 群体战术
  // ---- 圣骑士 ----
  EX1_379: ['MINION_PLAYED'], // 忏悔
  EX1_130: ['ATTACK_ANY'], // 高贵的牺牲
  EX1_136: ['OPP_MINION_DIED'], // 救赎
  FP1_020: ['OPP_MINION_DIED'], // 复仇
  DAL_570: ['SPELL_PLAYED'], // 永不投降！
  CFM_800: ['OPP_MINION_DIED'], // 逃跑的科多兽
  BOT_908: ['ATTACK_MINION'], // 自卫矩阵
  BAR_871: ['ATTACK_MINION'], // 绿洲盟友
  // ---- 潜行者 ----
  CS3_016: ['MINION_PLAYED'], // 伏兵！
  LOOT_204: ['OPP_MINION_DIED'], // 逢凶化吉
  BT_042: ['ATTACK_MINION'], // 花言巧语
  TSC_233: ['MINION_PLAYED'], // 绑架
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
