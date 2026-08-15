import { CardsDb } from './cards';
import { DeckDefinition } from './deckstring';

/** 卡组分析结果（法力曲线 / 类型 / 稀有度 / 尘 / DK 符文） */
export interface DeckAnalysis {
  /** 法力曲线：0–6 费各一桶，索引 7 为 7+ 费；值为张数 */
  curve: number[];
  /** 类型分布（张数） */
  types: { minion: number; spell: number; weapon: number; location: number };
  /** 稀有度分布（张数；不含 FREE 等） */
  rarity: { common: number; rare: number; epic: number; legendary: number };
  /** 合成尘总成本（CORE 系列计 0） */
  dust: number;
  /** 死亡骑士符文需求：卡组内各系 runeCost 最大值 */
  runes: { blood: number; frost: number; unholy: number };
}

/** 普通品质合成尘单价（按张计） */
const DUST_COST: Record<string, number> = {
  COMMON: 40,
  RARE: 100,
  EPIC: 400,
  LEGENDARY: 1600,
};

/** 卡组分析 / 竞技场已选牌：0–6 各一桶，7+ 进索引 7；非法或负费按 0 */
export function manaCurveBucket(cost: number): number {
  const c = Number(cost);
  if (!Number.isFinite(c) || c < 0) return 0;
  return Math.min(7, Math.floor(c));
}

/** 已选牌费用汇总为 0–7+ 八档（与 analyzeDeck.curve 同桶） */
export function picksToCurve(picks: readonly { cost: number }[]): number[] {
  const curve = [0, 0, 0, 0, 0, 0, 0, 0];
  for (const p of picks) curve[manaCurveBucket(p.cost)]++;
  return curve;
}

/**
 * 根据已解码卡组与卡牌库计算分析数据。
 * 未知 dbfId 仍计入曲线（按 0 费），其余字段忽略。
 * 备牌区（乐队经理 ETC 的乐队 / 千变机甲的模块）与主卡组一并计入曲线/类型/稀有度/尘/符文：
 * 组这套牌同样要合成备牌区的卡，符文限制对备牌区也生效。
 */
export function analyzeDeck(def: DeckDefinition, cardsDb: CardsDb): DeckAnalysis {
  const curve = [0, 0, 0, 0, 0, 0, 0, 0];
  const types = { minion: 0, spell: 0, weapon: 0, location: 0 };
  const rarity = { common: 0, rare: 0, epic: 0, legendary: 0 };
  let dust = 0;
  const runes = { blood: 0, frost: 0, unholy: 0 };

  const addCard = (dbfId: number, count: number): void => {
    const n = Math.max(0, Number(count) || 0);
    if (!n) return;
    const c = cardsDb.getByDbf(dbfId);
    const cost = c?.cost ?? 0;
    const bucket = manaCurveBucket(cost);
    curve[bucket] += n;

    switch (c?.type) {
      case 'MINION':
        types.minion += n;
        break;
      case 'SPELL':
        types.spell += n;
        break;
      case 'WEAPON':
        types.weapon += n;
        break;
      case 'LOCATION':
        types.location += n;
        break;
    }

    const r = (c?.rarity ?? '').toUpperCase();
    if (r === 'COMMON') rarity.common += n;
    else if (r === 'RARE') rarity.rare += n;
    else if (r === 'EPIC') rarity.epic += n;
    else if (r === 'LEGENDARY') rarity.legendary += n;

    // 核心系列免费；其余按稀有度单价 × 张数
    if (c?.set !== 'CORE') {
      dust += (DUST_COST[r] ?? 0) * n;
    }

    if (c?.runeCost) {
      runes.blood = Math.max(runes.blood, Number(c.runeCost.blood ?? 0) || 0);
      runes.frost = Math.max(runes.frost, Number(c.runeCost.frost ?? 0) || 0);
      runes.unholy = Math.max(runes.unholy, Number(c.runeCost.unholy ?? 0) || 0);
    }
  };

  for (const [dbfId, count] of def.cards) addCard(dbfId, count);
  for (const sb of def.sideboards) addCard(sb.card, sb.count);

  return { curve, types, rarity, dust, runes };
}
