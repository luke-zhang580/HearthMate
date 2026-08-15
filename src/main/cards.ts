import * as fs from 'node:fs';
import * as path from 'node:path';
import { writeJsonAtomic } from './fsSafe';
import { readJsonResponseLimited } from './fetchSafe';
import { cardMatchesGenPool, type GenPoolFilter } from './hs/outFinder';
import { normalizeSecretId, SECRET_TRIGGERS } from './hs/secrets';
import {
  emptyRelatedData,
  fetchRelatedFromBlizzard,
  isValidRelatedData,
  RelatedData,
  RelatedFetchError,
} from './relatedData';

export interface CardData {
  id: string;
  dbfId: number;
  name: string;
  cost: number;
  type?: string;
  rarity?: string;
  cardClass?: string;
  /** HearthstoneJSON 多职业字段；存在时优先于 cardClass 判定可用职业。 */
  classes?: string[];
  set?: string;
  collectible?: boolean;
  mechanics?: string[];
  entourage?: string[];
  spellSchool?: string;
  /** 死亡骑士符文消耗（HearthstoneJSON runeCost） */
  runeCost?: { blood?: number; frost?: number; unholy?: number };
  /** 酒馆战棋：酒馆等级（HearthstoneJSON techLevel） */
  techLevel?: number;
  /** 酒馆战棋：种族列表（HearthstoneJSON races；无则回退 race） */
  races?: string[];
  /** 构筑攻击力（HearthstoneJSON attack；法术通常缺省） */
  attack?: number;
  /** 构筑生命值（HearthstoneJSON health；非随从通常缺省） */
  health?: number;
  /** 是否当前随从池成员（HearthstoneJSON isBattlegroundsPoolMinion） */
  bgPool?: boolean;
}

/** 卡牌详情 IPC 精简字段：缺攻血/关键词不占位 */
export function cardDetailsLite(c: {
  id: string;
  name: string;
  cost: number;
  type?: string;
  rarity?: string;
  attack?: number;
  health?: number;
  mechanics?: string[];
}): {
  cardId: string;
  name: string;
  cost: number;
  type?: string;
  rarity?: string;
  attack?: number;
  health?: number;
  mechanics?: string[];
} {
  return {
    cardId: c.id,
    name: c.name,
    cost: c.cost,
    ...(c.type ? { type: c.type } : {}),
    ...(c.rarity ? { rarity: c.rarity } : {}),
    ...(c.attack != null ? { attack: c.attack } : {}),
    ...(c.health != null ? { health: c.health } : {}),
    ...(c.mechanics && c.mechanics.length > 0 ? { mechanics: c.mechanics } : {}),
  };
}

export type CardDetailsLite = ReturnType<typeof cardDetailsLite>;

/** get-card-details 的动态池：lite 化后缺字段不占位；无池返回 null */
export function cardDetailsDynamic(
  dyn: {
    kind: string;
    cards: Parameters<typeof cardDetailsLite>[0][];
    oracleKind?: string;
    unknownCount?: number;
    costBuckets?: Record<string, number>;
    poolSource?: string;
    branches?: {
      label: string;
      cards: Parameters<typeof cardDetailsLite>[0][];
      costBuckets: Record<string, number>;
    }[];
  } | null,
): {
  kind: string;
  cards: CardDetailsLite[];
  oracleKind?: string;
  unknownCount?: number;
  costBuckets?: Record<string, number>;
  poolSource?: string;
  branches?: { label: string; cards: CardDetailsLite[]; costBuckets: Record<string, number> }[];
} | null {
  if (!dyn) return null;
  return {
    kind: dyn.kind,
    cards: dyn.cards.map(cardDetailsLite),
    ...(dyn.oracleKind ? { oracleKind: dyn.oracleKind } : {}),
    ...(dyn.unknownCount !== undefined ? { unknownCount: dyn.unknownCount } : {}),
    ...(dyn.costBuckets ? { costBuckets: dyn.costBuckets } : {}),
    ...(dyn.poolSource ? { poolSource: dyn.poolSource } : {}),
    ...(dyn.branches
      ? {
          branches: dyn.branches.map((b) => ({
            label: b.label,
            cards: b.cards.map(cardDetailsLite),
            costBuckets: b.costBuckets,
          })),
        }
      : {}),
  };
}

export function cardDetailsPayload(opts: {
  card: Parameters<typeof cardDetailsLite>[0] | null | undefined;
  parents: Parameters<typeof cardDetailsLite>[0][];
  related: Parameters<typeof cardDetailsLite>[0][];
  goldImage?: string;
  dynamic: ReturnType<typeof cardDetailsDynamic>;
}) {
  return {
    card: opts.card ? cardDetailsLite(opts.card) : null,
    parents: opts.parents.map(cardDetailsLite),
    related: opts.related.map(cardDetailsLite),
    goldImage: opts.goldImage,
    dynamic: opts.dynamic,
  };
}

export type CardsDbStatus = 'idle' | 'downloading' | 'ready' | 'error';

/**
 * 当前标准模式合法系列（白名单，2026 圣甲虫年 / Year of the Scarab）。
 *
 * 之前用"已退环境黑名单 + 未知系列默认标准"，黑名单止于 WILD_WEST（2023），
 * 导致 2024–2025 年间退环境的系列（WHIZBANGS_WORKSHOP / ISLAND_VACATION / SPACE 等）
 * 以及旧核心卡专用的 CORE_HIDDEN 全部被误判为标准。改为白名单后，
 * 未知系列默认不算标准，轮换年漏更新时只会暂时少收新系列、不会混入狂野卡。
 *
 * 维护：每个新扩展发布时追加其 set 码；每年三月轮换时移除退环境系列。
 * 口径依据：hearthstone.wiki.gg/wiki/Standard_format（Year of the Scarab）
 * 与 HearthstoneJSON cards.collectible.json 的 set 字段（2026-08 校验）。
 */
export const STANDARD_SETS: Set<string> = new Set([
  'CORE', // 当年核心系列（每年三月刷新；移出核心的旧卡在 CORE_HIDDEN，不合法）
  'EVENT', // 活动/预发布卡（随所属年份在标准可用）
  'EMERALD_DREAM', // Into the Emerald Dream（2025-03）
  'THE_LOST_CITY', // The Lost City of Un'Goro（2025-07）
  'TIME_TRAVEL', // Across the Timeways（2025-11）
  'CATACLYSM', // CATACLYSM（2026-03）
  'ESCAPEFROM_VIOLET_HOLD', // Escape from Violet Hold（2026-07；官方 set 码即此拼法）
]);

/** Patch 36.0（2026-06-30）官方 Arena / Underground 赛季七系列白名单。 */
export const ARENA_SETS_36_0: Set<string> = new Set([
  'ESCAPEFROM_VIOLET_HOLD',
  'TIME_TRAVEL',
  'WHIZBANGS_WORKSHOP',
  'BATTLE_OF_THE_BANDS',
  'REVENDRETH',
  'CORE',
  'EVENT',
]);

export type CardPoolFormat = 'standard' | 'wild' | 'arena' | 'none';

const DEFAULT_CACHE_TTL_MS = 7 * 24 * 60 * 60 * 1000;

/** TTL 内视为新鲜；mtime 略超前 now（NTFS 时钟）仍算新鲜，不打网。 */
export function isCardCacheFresh(mtimeMs: number, nowMs: number, ttlMs: number): boolean {
  if (!Number.isFinite(ttlMs)) return true;
  if (ttlMs <= 0) return false;
  return nowMs - mtimeMs <= ttlMs;
}

export function cardsLoadOnReady(smoke: boolean, hasCache: boolean): boolean {
  return !smoke || hasCache;
}

function isStringArray(v: unknown): v is string[] {
  return Array.isArray(v) && v.every((item) => typeof item === 'string');
}

function isValidRuneCost(v: unknown): v is NonNullable<CardData['runeCost']> {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return false;
  const o = v as Record<string, unknown>;
  for (const key of ['blood', 'frost', 'unholy']) {
    const n = o[key];
    if (n !== undefined && (typeof n !== 'number' || !Number.isFinite(n))) return false;
  }
  return true;
}

/** 磁盘缓存 schema 深校验，防止异型数组/嵌套字段进入后续业务逻辑。 */
function isValidCardData(v: unknown): v is CardData {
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
  return true;
}

function isValidCardsArray(v: unknown): v is CardData[] {
  if (!Array.isArray(v) || v.length === 0) return false;
  return v.every(isValidCardData);
}

/** 卡牌数据库：来自 HearthstoneJSON（https://hearthstonejson.com），按语言缓存到本地 */
export class CardsDb {
  private byId = new Map<string, CardData>();
  private byDbf = new Map<number, CardData>();
  status: CardsDbStatus = 'idle';
  locale = 'zhCN';
  count = 0;
  error?: string;
  onChange?: () => void;
  private fetchTimeoutMs: number;
  private cacheTtlMs: number;
  /** 每次 load 单调递增；异步响应只有 generation 仍为最新时才可提交。 */
  private loadGeneration = 0;
  /** 当前内存索引对应的 locale；null 表示尚无数据。用于区分"旧语言数据还在"与"目标语言已就绪" */
  private loadedLocale: string | null = null;

  constructor(
    private cacheDir: string,
    opts?: { fetchTimeoutMs?: number; cacheTtlMs?: number },
  ) {
    this.fetchTimeoutMs = opts?.fetchTimeoutMs ?? 15_000;
    const requestedTtl = opts?.cacheTtlMs;
    this.cacheTtlMs =
      requestedTtl === undefined || Number.isNaN(requestedTtl)
        ? DEFAULT_CACHE_TTL_MS
        : Math.max(0, requestedTtl);
  }

  static localeOf(lang: string): string {
    return lang.toLowerCase().startsWith('zh') ? 'zhCN' : 'enUS';
  }

  private cachePath(locale: string): string {
    // v6：在 v5（runeCost）基础上增加构筑 attack
    return path.join(this.cacheDir, `cards-${locale}-v6.json`);
  }

  private legacyCachePath(locale: string): string {
    return path.join(this.cacheDir, `cards-${locale}-v5.json`);
  }

  hasCache(locale: string): boolean {
    return fs.existsSync(this.cachePath(locale)) || fs.existsSync(this.legacyCachePath(locale));
  }

  /**
   * 优先读本地缓存；无缓存、缓存损坏或强制刷新时从 HearthstoneJSON 下载。
   * - 磁盘命中为同步读取，不进入 'downloading' 状态（该状态仅表示真的在走网络）
   * - 缓存解析/校验失败会删除坏文件并自动落入网络下载分支（自愈）
   * - 下载失败时：目标 locale 有可用数据（内存或磁盘）才报 'ready'，
   *   否则保持 'error'——避免切换语言失败后拿着旧语言卡名谎报就绪
   */
  async load(locale: string, forceDownload = false): Promise<void> {
    const generation = ++this.loadGeneration;
    this.locale = locale;
    const cache = this.cachePath(locale);
    const legacy = this.legacyCachePath(locale);
    let staleCacheLoaded = false;

    if (!forceDownload) {
      const fromV6 = fs.existsSync(cache) && this.tryLoadCache(cache, locale);
      const fromV5 = !fromV6 && fs.existsSync(legacy) && this.tryLoadCache(legacy, locale);
      if (fromV6 || fromV5) {
        this.status = 'ready';
        this.error = undefined;
        this.onChange?.();
        // v5 缺 attack：当 stale，在线时升到 v6；离线保留可用索引。
        if (fromV6 && this.isCacheFresh(cache)) return;
        staleCacheLoaded = true;
      }
    }

    if (!staleCacheLoaded) {
      this.status = 'downloading';
      this.onChange?.();
    }
    try {
      const raw = await this.download(locale);
      if (generation !== this.loadGeneration) return;
      writeJsonAtomic(cache, raw);
      this.index(raw);
      this.loadedLocale = locale;
      this.status = 'ready';
      this.error = undefined;
    } catch (e) {
      if (generation !== this.loadGeneration) return;
      this.error = e instanceof Error ? e.message : String(e);
      if (this.loadedLocale === locale && this.count > 0) {
        // 同语言旧数据仍在内存：刷新失败不降级
        this.status = 'ready';
      } else if (fs.existsSync(cache) && this.tryLoadCache(cache, locale)) {
        // 下载失败但目标语言仍有可用旧缓存（如 forceDownload 场景）
        this.status = 'ready';
      } else {
        this.status = 'error';
      }
    }
    this.onChange?.();
  }

  private isCacheFresh(cache: string): boolean {
    try {
      return isCardCacheFresh(fs.statSync(cache).mtimeMs, Date.now(), this.cacheTtlMs);
    } catch {
      return false;
    }
  }

  /** 从 HearthstoneJSON 下载并裁剪为 CardData 列表；失败/超时/结构异常抛错 */
  private async download(locale: string): Promise<CardData[]> {
    const url = `https://api.hearthstonejson.com/v1/latest/${locale}/cards.json`;
    const ac = new AbortController();
    const timer = setTimeout(() => ac.abort(), this.fetchTimeoutMs);
    let json: Record<string, unknown>[];
    try {
      const res = await fetch(url, { signal: ac.signal });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      json = (await readJsonResponseLimited(res, 128 * 1024 * 1024)) as Record<string, unknown>[];
    } finally {
      clearTimeout(timer);
    }
    if (!Array.isArray(json)) throw new Error('unexpected cards.json payload (not an array)');
    if (json.length > 100_000) throw new Error('unexpected cards.json payload (too many cards)');
    const raw = json.map((c) => {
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
      if (
        c.attack !== undefined &&
        (typeof c.attack !== 'number' || !Number.isFinite(c.attack))
      ) {
        throw new Error('unexpected cards.json payload (invalid attack)');
      }
      if (
        c.health !== undefined &&
        (typeof c.health !== 'number' || !Number.isFinite(c.health))
      ) {
        throw new Error('unexpected cards.json payload (invalid health)');
      }

      const racesRaw = c.races as string[] | undefined;
      const raceSingle = c.race as string | undefined;
      const races =
        racesRaw && racesRaw.length > 0 ? racesRaw : raceSingle ? [raceSingle] : undefined;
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
      return mapped;
    });
    json.length = 0; // 映射后丢掉完整 JSON，便于 GC（缓存只保留裁剪后的 CardData）
    if (!isValidCardsArray(raw)) {
      throw new Error('unexpected cards.json payload (invalid mapped cards)');
    }
    return raw;
  }

  /**
   * 尝试读取并索引一份磁盘缓存。
   * 解析失败或 schema 非法视为损坏：删除坏文件并返回 false，让调用方落入网络下载分支。
   */
  private tryLoadCache(cache: string, locale: string): boolean {
    let parsed: unknown;
    try {
      parsed = JSON.parse(fs.readFileSync(cache, 'utf8'));
    } catch {
      parsed = undefined;
    }
    if (!isValidCardsArray(parsed)) {
      try {
        fs.rmSync(cache, { force: true });
      } catch {
        /* 删除失败也继续走下载分支 */
      }
      return false;
    }
    this.index(parsed);
    this.loadedLocale = locale;
    return true;
  }

  /** 测试/离线场景：不经网络与缓存，直接注入卡牌数据 */
  loadFromArray(raw: CardData[]): void {
    this.loadGeneration++;
    this.index(raw);
    this.loadedLocale = this.locale;
    this.status = 'ready';
    this.onChange?.();
  }

  private index(raw: CardData[]): void {
    this.byId.clear();
    this.byDbf.clear();
    this.secretPool.clear();
    this.genPoolCache.clear();
    this.bgMinionsCache = null;
    for (const c of raw) {
      this.byId.set(c.id, c);
      if (c.dbfId) this.byDbf.set(c.dbfId, c);
    }
    this.count = raw.length;
  }

  get(cardId: string): CardData | undefined {
    return this.byId.get(cardId);
  }

  getByDbf(dbfId: number): CardData | undefined {
    return this.byDbf.get(dbfId);
  }

  nameOf(cardId: string): string {
    return this.byId.get(cardId)?.name ?? cardId;
  }

  classOf(cardId: string): string | undefined {
    return this.byId.get(cardId)?.cardClass;
  }

  private secretPool = new Map<string, CardData[]>();
  private genPoolCache = new Map<string, CardData[]>();
  /** 战棋随从池按酒馆等级分组缓存 */
  private bgMinionsCache: Map<number, CardData[]> | null = null;

  /**
   * 当前战棋随从池：仅 isBattlegroundsPoolMinion / bgPool 为真的随从，
   * 按 techLevel（酒馆等级）分组，组内按 cost→name 排序；结果带缓存。
   */
  bgMinionsByTier(): Map<number, CardData[]> {
    if (this.bgMinionsCache) return this.bgMinionsCache;
    const buckets = new Map<number, CardData[]>();
    for (const c of this.byId.values()) {
      if (!c.bgPool) continue;
      const tier = c.techLevel;
      if (tier == null || !Number.isFinite(tier)) continue;
      const arr = buckets.get(tier) ?? [];
      arr.push(c);
      buckets.set(tier, arr);
    }
    for (const [, arr] of buckets) {
      arr.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
    }
    this.bgMinionsCache = buckets;
    return buckets;
  }

  /** 某职业当前所有可收藏奥秘（奥秘助手候选池），按卡名去重；标准模式排除已退环境系列 */
  secretsOfClass(klass: string, format: CardPoolFormat = 'wild'): CardData[] {
    const cacheKey = `${klass}|${format ?? 'wild'}`;
    const cached = this.secretPool.get(cacheKey);
    if (cached) return cached;
    const byName = new Map<string, CardData>();
    if (format === 'none') return [];
    for (const c of this.byId.values()) {
      if (!c.collectible || c.type !== 'SPELL' || c.cardClass !== klass || !c.mechanics?.includes('SECRET')) continue;
      if (c.set === 'VANILLA') continue; // 经典模式专用系列
      // 标准模式只收白名单系列；set 缺失（HSJSON 可收藏卡必有 set，缺失即异常）也排除
      if (format === 'standard' && !(c.set && STANDARD_SETS.has(c.set))) continue;
      if (format === 'arena' && !(c.set && ARENA_SETS_36_0.has(c.set))) continue;
      const prev = byName.get(c.name);
      if (!prev) {
        byName.set(c.name, c);
        continue;
      }
      // 同名多版本（经典/核心）：优先保留触发规则表覆盖的版本，便于自动排除
      const prevKnown = !!SECRET_TRIGGERS[normalizeSecretId(prev.id)];
      const curKnown = !!SECRET_TRIGGERS[normalizeSecretId(c.id)];
      if (curKnown && !prevKnown) byName.set(c.name, c);
    }
    const out = [...byName.values()].sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
    this.secretPool.set(cacheKey, out);
    return out;
  }

  /**
   * 生成/发现池：可收藏、非 VANILLA、格式合法、符合声明式过滤；按卡名去重。
   * 标准模式同名优先保留 CORE 系列。
   */
  collectiblePool(filter: GenPoolFilter, format: CardPoolFormat, klass?: string): CardData[] {
    const cacheKey = `${JSON.stringify(filter)}|${format}|${klass ?? ''}`;
    const cached = this.genPoolCache.get(cacheKey);
    if (cached) return cached;
    const byName = new Map<string, CardData>();
    if (format === 'none') return [];
    for (const c of this.byId.values()) {
      if (!c.collectible) continue;
      if (c.set === 'VANILLA') continue;
      if (format === 'standard' && !(c.set && STANDARD_SETS.has(c.set))) continue;
      if (format === 'arena' && !(c.set && ARENA_SETS_36_0.has(c.set))) continue;
      if (!cardMatchesGenPool(c, filter, klass)) continue;
      const prev = byName.get(c.name);
      if (!prev) {
        byName.set(c.name, c);
        continue;
      }
      if (c.set === 'CORE' && prev.set !== 'CORE') byName.set(c.name, c);
    }
    const out = [...byName.values()].sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
    this.genPoolCache.set(cacheKey, out);
    return out;
  }

  /* ---------- 衍生卡关系（官网数据 + 启发式兜底） ---------- */

  private related: RelatedData = emptyRelatedData();
  /** 反向索引：衍生卡 dbfId -> 所有会产生它的母卡 dbfId（由 children 推导） */
  private relatedReverse = new Map<number, number[]>();

  private buildRelatedReverse(): void {
    this.relatedReverse.clear();
    for (const [parentDbf, kids] of Object.entries(this.related.children)) {
      for (const k of kids) {
        const arr = this.relatedReverse.get(k) ?? [];
        arr.push(Number(parentDbf));
        this.relatedReverse.set(k, arr);
      }
    }
  }

  /**
   * 加载衍生关系数据。现有快照没有版本元数据，因此在全部合法候选中按 mtime
   * 选择最新者；同 mtime 才保持传入优先级。这样旧用户缓存不会永久遮蔽新版内置快照。
   */
  loadRelated(files: string[]): void {
    let best: { data: RelatedData; mtimeMs: number } | undefined;
    for (const f of files) {
      try {
        if (!fs.existsSync(f)) continue;
        const parsed: unknown = JSON.parse(fs.readFileSync(f, 'utf8'));
        if (!isValidRelatedData(parsed)) continue;
        if (Object.keys(parsed.children).length === 0 && Object.keys(parsed.parents).length === 0) {
          continue;
        }
        // Electron 对 asar 内虚拟文件 stat 会走已弃用的 fs.Stats 构造路径。
        // 用物理 resources 目录的安装时间代表内置快照：新安装压过旧用户缓存，
        // 安装后重新抓取的用户缓存仍可凭更晚 mtime 胜出。
        const asarPath = /^(.*?\.asar)(?:[\\/]|$)/i.exec(f)?.[1];
        let rawMtime: number;
        if (asarPath) {
          try {
            // Electron 的 original-fs 绕过 ASAR 虚拟层，读取物理 archive 本身更新时间。
            // eslint-disable-next-line @typescript-eslint/no-require-imports
            const physicalFs = require('original-fs') as typeof fs;
            rawMtime = physicalFs.statSync(asarPath).mtimeMs;
          } catch {
            rawMtime = fs.statSync(path.dirname(asarPath)).mtimeMs;
          }
        } else {
          rawMtime = fs.statSync(f).mtimeMs;
        }
        // 时钟漂移的未来文件按“刚更新”处理，而不是降为 1970 后错误输给旧快照。
        const mtimeMs = Math.min(rawMtime, Date.now());
        if (!best || mtimeMs > best.mtimeMs) best = { data: parsed, mtimeMs };
      } catch {
        /* 尝试下一个 */
      }
    }
    this.related = best?.data ?? emptyRelatedData();
    this.buildRelatedReverse();
  }

  /** 最近一次 refreshRelated 失败的结构化信息（页码/尝试次数）；成功后清空 */
  lastRelatedError?: { message: string; page?: number; attempts?: number };

  /** 从官网卡牌库 API 重新抓取衍生关系并缓存；失败时保留旧数据并记录 lastRelatedError */
  async refreshRelated(saveTo: string): Promise<boolean> {
    try {
      const data = await fetchRelatedFromBlizzard();
      if (Object.keys(data.children).length === 0) {
        this.lastRelatedError = { message: 'empty related data from API' };
        return false;
      }
      writeJsonAtomic(saveTo, data);
      this.related = data;
      this.buildRelatedReverse();
      this.lastRelatedError = undefined;
      return true;
    } catch (e) {
      this.lastRelatedError =
        e instanceof RelatedFetchError
          ? { message: e.message, page: e.page, attempts: e.attempts }
          : { message: e instanceof Error ? e.message : String(e) };
      return false;
    }
  }

  /**
   * 一张卡的"相关衍生卡"，按角色分组，多数据源合并：
   * - parents：母卡（本卡是衍生物时，官方 parentId + childIds 反向索引，"这张牌从哪来"）
   * - tokens：衍生物/相关卡，来源依次为
   *   1. 官方 childIds（官网卡牌库数据，如 动物伙伴 → 迅猛豹/雷欧克/米沙）
   *   2. entourage 字段（HearthstoneJSON，历史数据）
   *   3. 炉石 token 命名约定（衍生物 id 以 `<母卡id>t` 开头，如 EDR_100 → EDR_100t8）
   */
  relatedGroupsOf(cardId: string): { parents: CardData[]; tokens: CardData[] } {
    const out = new Map<string, CardData>();
    const base = this.byId.get(cardId);

    // 1) 母卡：官方 parentId + childIds 反向索引（"哪些卡会产生这张牌"），按名称去重
    const parentsByName = new Map<string, CardData>();
    if (base?.dbfId) {
      const parentDbfs: number[] = [];
      const direct = this.related.parents[String(base.dbfId)];
      if (direct) parentDbfs.push(direct);
      parentDbfs.push(...(this.relatedReverse.get(base.dbfId) ?? []));
      for (const dbf of parentDbfs) {
        const c = this.byDbf.get(dbf);
        if (c && c.id !== cardId && c.type !== 'ENCHANTMENT' && !parentsByName.has(c.name)) {
          parentsByName.set(c.name, c);
        }
        if (parentsByName.size >= 8) break;
      }
      // 2) 官方 childIds（衍生物）
      for (const dbf of this.related.children[String(base.dbfId)] ?? []) {
        const c = this.byDbf.get(dbf);
        if (c && c.id !== cardId && c.type !== 'ENCHANTMENT') out.set(c.id, c);
      }
    }
    // 3) entourage（历史数据）
    for (const eid of base?.entourage ?? []) {
      const c = this.byId.get(eid);
      if (c) out.set(c.id, c);
    }
    // 4) token 命名约定兜底
    const prefixes = new Set([`${cardId}t`]);
    const stripped = cardId.replace(/^(CORE_|VAN_)/i, '');
    prefixes.add(`${stripped}t`);
    for (const c of this.byId.values()) {
      if (c.type === 'ENCHANTMENT' || c.id === cardId) continue;
      for (const p of prefixes) {
        if (c.id.startsWith(p)) {
          out.set(c.id, c);
          break;
        }
      }
    }

    const parents = [...parentsByName.values()].sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
    const parentIds = new Set(parents.map((c) => c.id));
    const tokens = [...out.values()]
      .filter((c) => !parentIds.has(c.id))
      .sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
    return { parents, tokens };
  }
}
