export { manaCurveBucket, picksToCurve } from '../shared/curve.js';
import { manaCurveBucket } from '../shared/curve.js';

import { CardsDb } from './cards';
import { DeckDefinition } from './deckstring';
import type { DeckAnalysis } from './types';

export type { DeckAnalysis };

/** 普通品质合成尘单价（按张计） */
const DUST_COST: Record<string, number> = {
  COMMON: 40,
  RARE: 100,
  EPIC: 400,
  LEGENDARY: 1600,
};

/** 免尘系列：核心系列随等级赠送；活动卡（EVENT）同样不可合成、直接发放 */
const DUST_FREE_SETS = new Set(['CORE', 'EVENT']);

function dustOf(card: { set?: string; rarity?: string } | undefined, rarityKey: string): number {
  if (!card) return 0;
  if (card.set && DUST_FREE_SETS.has(card.set)) return 0;
  return DUST_COST[rarityKey] ?? 0;
}

/**
 * 根据已解码卡组与卡牌库计算分析数据（D-25 口径）：
 * - curve / types / rarity / dust / runes 为主卡组 + 备牌区合计（组这套牌同样要合成备牌区的卡，
 *   符文限制对备牌区也生效），`sideboard` 单列备牌区的张数 / 曲线 / 尘，UI 可区分显示；
 * - 卡牌库查不到的 dbfId **不计入曲线**（此前按 0 费入桶会把未知卡画成 0 费），只计 `unknownCards`。
 */
export function analyzeDeck(def: DeckDefinition, cardsDb: CardsDb): DeckAnalysis {
  const curve = [0, 0, 0, 0, 0, 0, 0, 0];
  const sideboardCurve = [0, 0, 0, 0, 0, 0, 0, 0];
  const types = { minion: 0, spell: 0, weapon: 0, location: 0 };
  const rarity = { common: 0, rare: 0, epic: 0, legendary: 0 };
  let dust = 0;
  let sideboardDust = 0;
  let sideboardCards = 0;
  let unknownCards = 0;
  const runes = { blood: 0, frost: 0, unholy: 0 };

  const addCard = (dbfId: number, count: number, sideboard: boolean): void => {
    const n = Math.max(0, Number(count) || 0);
    if (!n) return;
    const c = cardsDb.getByDbf(dbfId);
    if (sideboard) sideboardCards += n;
    if (!c) {
      unknownCards += n;
      return;
    }
    const bucket = manaCurveBucket(c.cost);
    curve[bucket] += n;
    if (sideboard) sideboardCurve[bucket] += n;

    switch (c.type ?? '') {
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

    const r = (c.rarity ?? '').toUpperCase();
    if (r === 'COMMON') rarity.common += n;
    else if (r === 'RARE') rarity.rare += n;
    else if (r === 'EPIC') rarity.epic += n;
    else if (r === 'LEGENDARY') rarity.legendary += n;

    const cost = dustOf(c, r) * n;
    dust += cost;
    if (sideboard) sideboardDust += cost;

    if (c.runeCost) {
      runes.blood = Math.max(runes.blood, Number(c.runeCost.blood ?? 0) || 0);
      runes.frost = Math.max(runes.frost, Number(c.runeCost.frost ?? 0) || 0);
      runes.unholy = Math.max(runes.unholy, Number(c.runeCost.unholy ?? 0) || 0);
    }
  };

  for (const [dbfId, count] of def.cards) addCard(dbfId, count, false);
  for (const sb of def.sideboards) addCard(sb.card, sb.count, true);

  return {
    curve,
    types,
    rarity,
    dust,
    runes,
    unknownCards,
    ...(sideboardCards
      ? { sideboard: { cards: sideboardCards, curve: sideboardCurve, dust: sideboardDust } }
      : {}),
  };
}
