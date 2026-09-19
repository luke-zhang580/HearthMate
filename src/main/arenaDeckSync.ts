/**
 * Decks.log 竞技场开局码 → ArenaStore 权威牌集。
 * 卡库未就绪、映射不完整或轮次尚未出现时把卡组码挂起，完整映射后再冲刷。
 *
 * 提交优先级（N03 / X-01；完整来源整表替换，错一帧下一帧即纠正；只有残缺的 contains 才合并）：
 *  1. 重抽 snapshot（Arena.log finishContains，且 run.redrafting）：整表替换并清标志
 *  2. 完整开局码：整表替换；轮次重抽过时须按张数覆盖当前牌组（deckstringCoversDeck），
 *     否则视为重抽前的陈旧开局码直接丢弃；run.redrafting 期间挂起
 *  3. 侧车 slots：重抽期与非重抽期都整表替换（不清除 redrafting）
 *  4. contains 快照：非重抽合并张数，不删除已有牌（往往缺套牌包复份，26 行不得压回 30）
 *  5. 部分解码 / 空映射：不提交，保留 pending
 */
import type { ArenaStore } from './arenaStore';
import { decodeDeckstring } from './deckstring';

export const MAX_PENDING_ARENA_CODES = 16;

export const ARENA_DECK_SOURCE_RULES = [
  { source: 'redraft-snapshot', authoritative: true, replace: true },
  /** complete-deckstring：整表替换，重抽过的轮次须通过 deckstringCoversDeck 守卫 */
  { source: 'complete-deckstring', authoritative: true, replace: true, redraftGuard: true },
  /** sidecar-slots：重抽期与非重抽期都整表替换（不清除 redrafting） */
  { source: 'sidecar-slots', authoritative: true, replace: true },
  { source: 'contains-snapshot', authoritative: false, replace: false },
  { source: 'partial-deckstring', authoritative: false, replace: false },
] as const;

export type ArenaDeckDecode = {
  slots: { cardId: string; count: number }[];
  totalCards: number;
  mappedCards: number;
  missingDbfs: number[];
  complete: boolean;
};

export function decodeArenaDeckstring(
  code: string,
  cardIdOf: (dbf: number) => string | undefined,
): ArenaDeckDecode {
  const empty: ArenaDeckDecode = {
    slots: [],
    totalCards: 0,
    mappedCards: 0,
    missingDbfs: [],
    complete: false,
  };
  try {
    const missingDbfs: number[] = [];
    const slots: { cardId: string; count: number }[] = [];
    let totalCards = 0;
    let mappedCards = 0;
    for (const [dbf, count] of decodeDeckstring(code).cards) {
      const n = Math.min(30, Math.floor(count));
      if (n <= 0) continue;
      totalCards += n;
      const cardId = cardIdOf(dbf);
      if (!cardId) {
        missingDbfs.push(dbf);
        continue;
      }
      mappedCards += n;
      slots.push({ cardId, count: n });
    }
    return {
      slots,
      totalCards,
      mappedCards,
      missingDbfs,
      complete: totalCards > 0 && missingDbfs.length === 0,
    };
  } catch {
    return empty;
  }
}

/** 兼容旧调用：只返回已映射槽，不表示完整。权威路径请用 decodeArenaDeckstring。 */
export function arenaSlotsFromDeckstring(
  code: string,
  cardIdOf: (dbf: number) => string | undefined,
): { cardId: string; count: number }[] {
  return decodeArenaDeckstring(code, cardIdOf).slots;
}

export function rememberPendingArenaCode(
  pendingCodes: Map<string, string>,
  deckId: string,
  code: string,
  cap = MAX_PENDING_ARENA_CODES,
): void {
  if (!pendingCodes.has(deckId) && pendingCodes.size >= cap) {
    const oldest = pendingCodes.keys().next().value;
    if (oldest) pendingCodes.delete(oldest);
  }
  pendingCodes.set(deckId, code);
}

export function bindArenaQueueDeck(opts: {
  store: ArenaStore;
  deckId: string;
  code: string;
  cardIdOf: (dbf: number) => string | undefined;
  pendingCodes: Map<string, string>;
}): boolean {
  const deckId = String(opts.deckId ?? '').trim();
  const code = String(opts.code ?? '').trim();
  if (!deckId || !code) return false;
  // D3：开局码本身先记到轮次上（不依赖卡库），对局靠牌表指纹钉轮次，时间窗只当兜底。
  const noted = opts.store.noteQueuedArenaDeckCode(deckId, code);
  const decoded = decodeArenaDeckstring(code, opts.cardIdOf);
  if (!decoded.complete) {
    rememberPendingArenaCode(opts.pendingCodes, deckId, code);
    return noted;
  }
  opts.pendingCodes.delete(deckId);
  return opts.store.applyQueuedArenaDeck(deckId, decoded.slots) || noted;
}

export function flushPendingArenaQueueCodes(opts: {
  store: ArenaStore;
  cardIdOf: (dbf: number) => string | undefined;
  pendingCodes: Map<string, string>;
}): boolean {
  let any = false;
  for (const [deckId, code] of [...opts.pendingCodes]) {
    if (bindArenaQueueDeck({ ...opts, deckId, code })) any = true;
  }
  return any;
}

/** 卡库就绪 / 刷新 / 切语言后的统一补偿入口（N03） */
/**
 * 四处接线（bootStores 加载完成 / bootTracker.onChange / set-lang / refresh-cards）
 * 曾各写一遍同一份 ctx→opts 的映射，四处都要记得带 rarityOf。收成一处：
 * 调用点只管「卡库刚就绪，重投一次」，返回是否有变化（调用方据此抬 arenaRevision）。
 */
export function retryPendingArenaDecksFor(ctx: {
  arenaStore: ArenaStore;
  cardsDb: {
    getByDbf(dbf: number): { id: string } | undefined;
    get(id: string): { rarity?: string } | undefined;
  };
  arenaQueueDeckCodes: Map<string, string>;
}): boolean {
  return retryPendingArenaDecks({
    store: ctx.arenaStore,
    cardIdOf: (dbf) => ctx.cardsDb.getByDbf(dbf)?.id,
    pendingCodes: ctx.arenaQueueDeckCodes,
    rarityOf: (id) => ctx.cardsDb.get(id)?.rarity,
  });
}

export function retryPendingArenaDecks(opts: {
  store: ArenaStore;
  cardIdOf: (dbf: number) => string | undefined;
  pendingCodes: Map<string, string>;
  rarityOf?: (cardId: string) => string | undefined;
}): boolean {
  if (opts.rarityOf) opts.store.setRarityOf(opts.rarityOf);
  const queued = flushPendingArenaQueueCodes(opts);
  const clamped = opts.store.clampAllPicks();
  return queued || clamped;
}
