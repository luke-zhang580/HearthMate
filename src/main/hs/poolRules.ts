/**
 * 墓地机制池规则表：卡牌 id → 结算时查阅的池类型。
 * id 不含 CORE_ 前缀（查询时归一化）；可持续扩充。
 */
export type PoolKind = 'resurrect' | 'deathrattle' | 'murloc';

export const POOL_RULES: Record<string, PoolKind> = {
  // —— 复活池（友方已阵亡随从）——
  BRM_017: 'resurrect', // 复活
  DAL_724: 'resurrect', // 群体复活
  ICC_213: 'resurrect', // 永恒服役

  // —— 亡语池（友方已阵亡且带亡语的随从）——
  OG_133: 'deathrattle', // 恩佐斯，腐蚀者

  // —— 鱼人池（友方已阵亡的鱼人）——
  LOE_026: 'murloc', // 任何鳍都可能发生
};
