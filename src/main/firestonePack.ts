/**
 * Firestone 解包快照：RELATED_CARDS / DARK_GIFTS 查询与结构校验。
 * 加载顺序：用户目录（本机解包）→ 安装包 data/ → 内存空包。
 */
import * as fs from 'node:fs';
import { compareFirestoneVersion, type FirestonePack } from './firestoneExtract';
import { stripSetPrefix } from './hs/poolRules';

export type { FirestonePack } from './firestoneExtract';

const CARD_ID_VALUE = /^[A-Za-z][A-Za-z0-9_]{1,80}$/;
const MAX_RELATED_SOURCES = 20_000;
const MAX_RELATED_PER_SOURCE = 200;
const MAX_GROUPS = 400;
const MAX_GROUP_CARDS = 400;
export const POSSIBLE_POOL_MAX = 16;

function isCardId(v: unknown): v is string {
  return typeof v === 'string' && CARD_ID_VALUE.test(v);
}

function isStringList(v: unknown, max: number): v is string[] {
  if (!Array.isArray(v) || v.length > max) return false;
  return v.every(isCardId);
}

export function isValidFirestonePack(v: unknown): v is FirestonePack {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return false;
  const o = v as Record<string, unknown>;
  if (typeof o.version !== 'string' || o.version.length === 0 || o.version.length > 32)
    return false;
  if (typeof o.extractedAt !== 'number' || !Number.isFinite(o.extractedAt) || o.extractedAt < 0) {
    return false;
  }
  if (!o.related || typeof o.related !== 'object' || Array.isArray(o.related)) return false;
  const related = o.related as Record<string, unknown>;
  const relatedKeys = Object.keys(related);
  if (relatedKeys.length > MAX_RELATED_SOURCES) return false;
  for (const key of relatedKeys) {
    if (!isCardId(key) || !isStringList(related[key], MAX_RELATED_PER_SOURCE)) return false;
  }
  if (!o.groups || typeof o.groups !== 'object' || Array.isArray(o.groups)) return false;
  const groups = o.groups as Record<string, unknown>;
  const groupKeys = Object.keys(groups);
  if (groupKeys.length > MAX_GROUPS) return false;
  for (const key of groupKeys) {
    if (!/^[A-Z][A-Z0-9_]{0,80}$/.test(key) || !isStringList(groups[key], MAX_GROUP_CARDS))
      return false;
  }
  if (o.endpoints !== undefined) {
    if (!o.endpoints || typeof o.endpoints !== 'object' || Array.isArray(o.endpoints)) return false;
    const ep = o.endpoints as Record<string, unknown>;
    for (const val of Object.values(ep)) {
      if (val === undefined) continue;
      if (typeof val !== 'string' || val.length === 0 || val.length > 2048) return false;
      if (!val.startsWith('https://')) return false;
    }
  }
  return true;
}

export function emptyFirestonePack(): FirestonePack {
  return { version: '0', extractedAt: 0, related: {}, groups: {} };
}

export function loadFirestonePack(files: string[]): FirestonePack {
  let best: FirestonePack | undefined;
  for (const f of files) {
    try {
      if (!fs.existsSync(f)) continue;
      const parsed: unknown = JSON.parse(fs.readFileSync(f, 'utf8'));
      if (!isValidFirestonePack(parsed)) continue;
      if (Object.keys(parsed.related).length === 0 && Object.keys(parsed.groups).length === 0) {
        continue;
      }
      if (
        !best ||
        compareFirestoneVersion(parsed.version, best.version) > 0 ||
        (parsed.version === best.version && parsed.extractedAt > best.extractedAt)
      ) {
        best = parsed;
      }
    } catch {
      /* 尝试下一个 */
    }
  }
  return best ?? emptyFirestonePack();
}

export function firestoneRelatedOf(pack: FirestonePack, cardId: string): string[] {
  if (!cardId) return [];
  for (const key of cardIdLookupKeys(cardId)) {
    const direct = pack.related[key];
    if (direct?.length) return direct;
  }
  return [];
}

export function firestoneGroup(pack: FirestonePack, name: string): string[] {
  return pack.groups[name] ?? [];
}

export function darkGiftIds(pack: FirestonePack): Set<string> {
  return new Set(firestoneGroup(pack, 'DARK_GIFTS'));
}

export function isDarkGiftId(pack: FirestonePack, cardId: string | undefined): boolean {
  if (!cardId) return false;
  const gifts = darkGiftIds(pack);
  return cardIdLookupKeys(cardId).some((key) => gifts.has(key));
}

/** 牌池是否「看起来是黑暗馈赠」：命中数 ≥ min(3, 池大小)，1–2 张的小池要全中；CardsDb 同阈值。 */
export function darkGiftPoolHit(ids: readonly string[], isGift: (id: string) => boolean): boolean {
  let hits = 0;
  for (const id of ids) if (isGift(id)) hits++;
  return ids.length > 0 && hits >= Math.min(3, ids.length);
}

export function poolLooksLikeDarkGifts(pack: FirestonePack, ids: readonly string[]): boolean {
  const gifts = darkGiftIds(pack);
  if (gifts.size === 0) return false;
  return darkGiftPoolHit(ids, (id) => cardIdLookupKeys(id).some((key) => gifts.has(key)));
}

export function relatedSynergyHit(
  cardId: string,
  pickedCardIds: readonly string[],
  relatedOf: (id: string) => readonly string[] | undefined,
): boolean {
  if (!pickedCardIds.length) return false;
  const want = stripSetPrefix(cardId);
  const cardRel = new Set((relatedOf(cardId) ?? []).map(stripSetPrefix));
  for (const picked of pickedCardIds) {
    const p = stripSetPrefix(picked);
    if (cardRel.has(p)) return true;
    if ((relatedOf(picked) ?? []).some((id) => stripSetPrefix(id) === want)) return true;
  }
  return false;
}

/** CORE_/VAN_ 复刻与基础 id 互查，避免解包键与对局 id 对不上。 */
export function cardIdLookupKeys(cardId: string): string[] {
  if (!cardId) return [];
  const stripped = stripSetPrefix(cardId);
  const keys = [cardId];
  if (stripped !== cardId) keys.push(stripped);
  for (const prefix of ['CORE_', 'VAN_'] as const) {
    const alt = `${prefix}${stripped}`;
    if (!keys.includes(alt)) keys.push(alt);
  }
  return keys;
}
