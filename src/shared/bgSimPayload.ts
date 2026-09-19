/**
 * 战棋盘面卡 → 模拟引擎随从的字段映射（O-03 / B-20 单源）：
 * 主进程 trackerBg（自动模拟）与渲染层 overlayBg/combat（手动重摆 / 最佳站位）共用同一份，
 * 两条路径发给引擎的 payload 契约不会再各抄一份而漂移。
 */
import type { SimMinion } from './types.js';

/** overlay 重摆 / 手动模拟：把盘面卡映射成引擎字段（主进程 IPC 入口仍会再走 sanitizeSimBoard） */
export function boardCardToSimMinion(c: {
  cardId: string;
  atk?: number;
  health?: number;
  cost?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  venomous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  techLevel?: number;
  cleave?: boolean;
  megaWindfury?: boolean;
  enchantCardIds?: string[];
  enchantScriptNums?: number[];
  enchantScriptNums2?: number[];
}): SimMinion {
  return {
    cardId: c.cardId,
    atk: c.atk ?? 0,
    health: c.health ?? 0,
    cost: c.cost,
    taunt: c.taunt,
    divineShield: c.divineShield,
    poisonous: c.poisonous,
    venomous: c.venomous,
    windfury: c.windfury,
    reborn: c.reborn,
    techLevel: c.techLevel,
    cleave: c.cleave,
    megaWindfury: c.megaWindfury,
    enchantCardIds: c.enchantCardIds,
    // B5：与 enchantCardIds 逐下标对齐；长度不符即丢弃，宁可不传也不把 N 装到别的附魔上
    enchantScriptNums:
      c.enchantScriptNums?.length === c.enchantCardIds?.length ? c.enchantScriptNums : undefined,
    enchantScriptNums2:
      c.enchantScriptNums2?.length === c.enchantCardIds?.length ? c.enchantScriptNums2 : undefined,
  };
}

export function boardToSimPayload(
  cards: readonly Parameters<typeof boardCardToSimMinion>[0][],
): SimMinion[] {
  return cards.map(boardCardToSimMinion);
}

/**
 * 按原输入下标重排盘面；只改顺序，不改实例字段。
 * 下标不是完整排列时返回 null，调用方保持原盘。
 */
export function applyBestMineOrder<T>(board: readonly T[], order: readonly number[]): T[] | null {
  if (order.length !== board.length) return null;
  const seen = new Set<number>();
  const next: T[] = [];
  for (const i of order) {
    if (!Number.isInteger(i) || i < 0 || i >= board.length || seen.has(i)) return null;
    seen.add(i);
    next.push(board[i]!);
  }
  return next;
}
