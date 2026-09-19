/**
 * HearthstoneJSON 原始 cards.json → CardData 的裁剪与校验，以及内置卡库快照的编解码。
 *
 * 独立成模块的原因有两个：
 * 1. `scripts/build-cards-snapshot.mjs` 生成随包快照时必须与运行期下载走**同一套裁剪规则**，
 *    否则内置快照与在线刷新后的缓存字段口径会漂移（缺 attack / races 之类的字段只在某一侧出现）。
 *    本模块不含参数属性等需要转译的 TS 语法，脚本可直接用 Node 的类型剥离导入 .ts 源文件，
 *    不必先跑一遍 `npm run build`。
 * 2. cards.ts 的 download() 原本把 100 行映射与校验内联在方法体里，拆出后该方法只剩取数与重试。
 */
import type { CardData } from './cards';

/** 内置快照格式版本：裁剪字段口径变化时 +1，旧版快照直接忽略（回落到在线下载）。 */
export const CARDS_SNAPSHOT_VERSION = 1;

/** HearthstoneJSON 卡表 URL（运行期下载与快照脚本共用） */
export function hsjsonCardsUrl(locale: string): string {
  return `https://api.hearthstonejson.com/v1/latest/${locale}/cards.json`;
}

/** HearthstoneJSON 当前 build 的目录索引；正文里第一个 `/v1/<build>` 即最新 build 号。 */
export const HSJSON_LATEST_INDEX_URL = 'https://api.hearthstonejson.com/v1/latest/';

/** 内置快照文件名（随包放在 data/ 下） */
export function cardsSnapshotFileName(locale: string): string {
  return `cards-snapshot-${locale}.json.gz`;
}

/**
 * 从 `/v1/latest/` 的响应中取 build 号。
 *
 * 该端点历史上是 302 到 `/v1/<build>/`，现在直接返回目录索引 HTML；两种形态都只需要在文本里
 * 找 `/v1/<数字>`，因此调用方把 Location 头或正文原样传进来即可，不必区分。
 * 取第一处匹配：索引页第一条链接就是该 build 的根目录。
 */
export function parseHsjsonBuild(input: string): number | undefined {
  const m = /\/v1\/(\d{3,12})(?![\d])/.exec(input);
  if (!m) return undefined;
  const build = Number(m[1]);
  return Number.isSafeInteger(build) && build > 0 ? build : undefined;
}

export function isStringArray(v: unknown): v is string[] {
  return Array.isArray(v) && v.every((item) => typeof item === 'string');
}

export function isValidRuneCost(v: unknown): v is NonNullable<CardData['runeCost']> {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return false;
  const o = v as Record<string, unknown>;
  for (const key of ['blood', 'frost', 'unholy']) {
    const n = o[key];
    if (n !== undefined && (typeof n !== 'number' || !Number.isFinite(n))) return false;
  }
  return true;
}

/** 磁盘缓存 schema 深校验，防止异型数组/嵌套字段进入后续业务逻辑。 */
export function isValidCardData(v: unknown): v is CardData {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return false;
  const o = v as Record<string, unknown>;
  if (
    typeof o.id !== 'string' ||
    o.id.length === 0 ||
    typeof o.dbfId !== 'number' ||
    !Number.isSafeInteger(o.dbfId) ||
    o.dbfId <= 0 ||
    typeof o.name !== 'string' ||
    o.name.length === 0 ||
    typeof o.cost !== 'number' ||
    !Number.isFinite(o.cost)
  ) {
    return false;
  }
  for (const key of ['type', 'rarity', 'cardClass', 'set', 'spellSchool']) {
    if (o[key] !== undefined && typeof o[key] !== 'string') return false;
  }
  for (const key of ['mechanics', 'entourage', 'races', 'classes']) {
    if (o[key] !== undefined && !isStringArray(o[key])) return false;
  }
  if (o.collectible !== undefined && typeof o.collectible !== 'boolean') return false;
  if (o.bgPool !== undefined && typeof o.bgPool !== 'boolean') return false;
  if (
    o.techLevel !== undefined &&
    (typeof o.techLevel !== 'number' || !Number.isFinite(o.techLevel))
  ) {
    return false;
  }
  if (o.runeCost !== undefined && !isValidRuneCost(o.runeCost)) return false;
  if (o.attack !== undefined && (typeof o.attack !== 'number' || !Number.isFinite(o.attack))) {
    return false;
  }
  if (o.health !== undefined && (typeof o.health !== 'number' || !Number.isFinite(o.health))) {
    return false;
  }
  for (const key of ['counterpartDbfId', 'deckDuplicateDbfId'] as const) {
    const n = o[key];
    if (n !== undefined && (typeof n !== 'number' || !Number.isSafeInteger(n) || n <= 0)) {
      return false;
    }
  }
  return true;
}

export function isValidCardsArray(v: unknown): v is CardData[] {
  if (!Array.isArray(v) || v.length === 0) return false;
  return v.every(isValidCardData);
}

/** 单张原始卡的校验 + 裁剪；结构异常抛错（确定性失败，调用方不得重试）。 */
export function mapHsjsonCard(c: Record<string, unknown>): CardData {
  if (!c || typeof c !== 'object' || Array.isArray(c)) {
    throw new Error('unexpected cards.json payload (invalid card)');
  }
  if (
    typeof c.id !== 'string' ||
    c.id.length === 0 ||
    typeof c.dbfId !== 'number' ||
    !Number.isSafeInteger(c.dbfId) ||
    c.dbfId <= 0 ||
    (c.name !== undefined && typeof c.name !== 'string') ||
    (c.cost !== undefined && (typeof c.cost !== 'number' || !Number.isFinite(c.cost)))
  ) {
    throw new Error('unexpected cards.json payload (invalid card identity)');
  }
  for (const key of ['type', 'rarity', 'cardClass', 'set', 'spellSchool', 'race']) {
    if (c[key] !== undefined && typeof c[key] !== 'string') {
      throw new Error(`unexpected cards.json payload (invalid ${key})`);
    }
  }
  for (const key of ['mechanics', 'entourage', 'races', 'classes']) {
    if (c[key] !== undefined && !isStringArray(c[key])) {
      throw new Error(`unexpected cards.json payload (invalid ${key})`);
    }
  }
  if (c.collectible !== undefined && typeof c.collectible !== 'boolean') {
    throw new Error('unexpected cards.json payload (invalid collectible)');
  }
  if (
    c.techLevel !== undefined &&
    (typeof c.techLevel !== 'number' || !Number.isFinite(c.techLevel))
  ) {
    throw new Error('unexpected cards.json payload (invalid techLevel)');
  }
  if (
    c.isBattlegroundsPoolMinion !== undefined &&
    typeof c.isBattlegroundsPoolMinion !== 'boolean'
  ) {
    throw new Error('unexpected cards.json payload (invalid battlegrounds pool flag)');
  }
  if (c.runeCost !== undefined && !isValidRuneCost(c.runeCost)) {
    throw new Error('unexpected cards.json payload (invalid runeCost)');
  }
  if (c.attack !== undefined && (typeof c.attack !== 'number' || !Number.isFinite(c.attack))) {
    throw new Error('unexpected cards.json payload (invalid attack)');
  }
  if (c.health !== undefined && (typeof c.health !== 'number' || !Number.isFinite(c.health))) {
    throw new Error('unexpected cards.json payload (invalid health)');
  }

  const racesRaw = c.races as string[] | undefined;
  const raceSingle = c.race as string | undefined;
  const races = racesRaw && racesRaw.length > 0 ? racesRaw : raceSingle ? [raceSingle] : undefined;
  const mapped: CardData = {
    id: c.id,
    dbfId: c.dbfId,
    name: (c.name as string | undefined) ?? c.id,
    cost: (c.cost as number | undefined) ?? 0,
    type: c.type as string | undefined,
    rarity: c.rarity as string | undefined,
    cardClass: c.cardClass as string | undefined,
    classes: c.classes as string[] | undefined,
    set: c.set as string | undefined,
    collectible: Boolean(c.collectible),
    mechanics: c.mechanics as string[] | undefined,
    entourage: c.entourage as string[] | undefined,
    spellSchool: c.spellSchool as string | undefined,
  };
  if (c.runeCost != null && typeof c.runeCost === 'object') {
    const rc = c.runeCost as { blood?: number; frost?: number; unholy?: number };
    mapped.runeCost = {
      blood: Number(rc.blood ?? 0),
      frost: Number(rc.frost ?? 0),
      unholy: Number(rc.unholy ?? 0),
    };
  }
  if (c.techLevel != null) mapped.techLevel = Number(c.techLevel);
  if (races) mapped.races = races;
  if (c.isBattlegroundsPoolMinion != null) mapped.bgPool = Boolean(c.isBattlegroundsPoolMinion);
  if (c.attack != null) mapped.attack = Number(c.attack);
  if (c.health != null) mapped.health = Number(c.health);
  const counterparts = c.counterpartCards;
  if (Array.isArray(counterparts)) {
    const first = counterparts[0];
    if (typeof first === 'number' && Number.isSafeInteger(first) && first > 0) {
      mapped.counterpartDbfId = first;
    }
  }
  if (
    typeof c.deckDuplicateDbfId === 'number' &&
    Number.isSafeInteger(c.deckDuplicateDbfId) &&
    c.deckDuplicateDbfId > 0
  ) {
    mapped.deckDuplicateDbfId = c.deckDuplicateDbfId;
  }
  return mapped;
}

/**
 * 整份 cards.json → CardData[]：先做整体形态闸门，再逐卡裁剪。
 * 映射后把入参数组清空（调用方传进来的就是本次解析产物），便于 GC 掉 40 MB 级的原始 JSON。
 */
export function mapHsjsonCards(json: unknown): CardData[] {
  if (!Array.isArray(json)) throw new Error('unexpected cards.json payload (not an array)');
  if (json.length > 100_000) throw new Error('unexpected cards.json payload (too many cards)');
  const raw = (json as Record<string, unknown>[]).map(mapHsjsonCard);
  json.length = 0;
  if (!isValidCardsArray(raw)) {
    throw new Error('unexpected cards.json payload (invalid mapped cards)');
  }
  return raw;
}

/** 内置快照的载荷；gzip 之前/之后的编解码由调用方负责（主进程用异步 zlib）。 */
export interface CardsSnapshot {
  v: number;
  locale: string;
  /** 生成该快照时 HearthstoneJSON 的 build 号；供 D2 的过期判定作为初始基线 */
  build: number;
  /** 生成日期（YYYY-MM-DD），只用于人工排查 */
  generatedAt: string;
  cards: CardData[];
}

export function encodeCardsSnapshot(snapshot: CardsSnapshot): string {
  return JSON.stringify(snapshot);
}

/** 解析内置快照；版本不符、结构非法一律返回 undefined（调用方回落到在线下载）。 */
export function decodeCardsSnapshot(text: string): CardsSnapshot | undefined {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text) as unknown;
  } catch {
    return undefined;
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return undefined;
  const o = parsed as Record<string, unknown>;
  if (o.v !== CARDS_SNAPSHOT_VERSION) return undefined;
  if (typeof o.locale !== 'string' || !o.locale) return undefined;
  if (typeof o.build !== 'number' || !Number.isSafeInteger(o.build) || o.build <= 0)
    return undefined;
  if (typeof o.generatedAt !== 'string') return undefined;
  if (!isValidCardsArray(o.cards)) return undefined;
  return {
    v: CARDS_SNAPSHOT_VERSION,
    locale: o.locale,
    build: o.build,
    generatedAt: o.generatedAt,
    cards: o.cards,
  };
}
