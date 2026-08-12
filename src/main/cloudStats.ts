import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import type { MetaCardStats } from './metaStats';

/** 磁盘缓存有效期：12 小时 */
export const CLOUD_CACHE_TTL_MS = 12 * 60 * 60 * 1000;

const FETCH_TIMEOUT_MS = 15_000;
const BASE = 'https://static.zerotoheroes.com/api';

/**
 * 战棋英雄环境统计。
 * 来源：bgs/hero-stats/.../overview-from-hourly.gz.json
 * placementDistribution: { rank, percentage }[]，percentage 已是 0–100。
 */
export interface BgHeroCloudStat {
  avgPlace: number;
  top4: number;
  top1: number;
  n: number;
}

/**
 * 竞技场卡牌环境统计（比率已换算为 0–100）。
 * 实测 arena/stats/cards/{mode}/last-patch/global.gz.json：
 *   { lastUpdated, context, stats: [{ cardId, stats: { drawn, drawnThenWin, decksWithCard, decksWithCardThenWin, ... } }] }
 * draft 端点 arena/stats/draft/... 提供 pickRate（statsByWins['0'].picked/offered）。
 */
export interface ArenaCardCloudStat {
  drawnWr?: number;
  deckWr?: number;
  pickRate?: number;
}

/** 构筑原型胜率（wr 为 0–100；n 为场次） */
export interface ConstructedArchetypeCloudStat {
  wr: number;
  n: number;
}

interface CacheEnvelope<T> {
  fetchedAt: number;
  data: T;
}

type FetchFn = (url: string, init?: RequestInit) => Promise<Response>;

export interface CloudStatsServiceOptions {
  /** 可注入 fetch（测试用） */
  fetchFn?: FetchFn;
  /** 可注入时钟（测试 TTL） */
  now?: () => number;
  /** 初始开关；默认 false，关闭时全部公开方法返回 null */
  enabled?: boolean;
}

/** 判断缓存是否仍在 TTL 内 */
export function isCacheFresh(fetchedAt: number, now: number, ttlMs = CLOUD_CACHE_TTL_MS): boolean {
  return Number.isFinite(fetchedAt) && now - fetchedAt < ttlMs;
}

/** 包裹磁盘缓存 */
export function wrapCache<T>(data: T, fetchedAt: number): CacheEnvelope<T> {
  return { fetchedAt, data };
}

/** 读取并校验 TTL；过期或损坏返回 null */
export function unwrapCache<T>(raw: unknown, now: number, ttlMs = CLOUD_CACHE_TTL_MS): T | null {
  if (!raw || typeof raw !== 'object') return null;
  const env = raw as CacheEnvelope<T>;
  if (typeof env.fetchedAt !== 'number' || !isCacheFresh(env.fetchedAt, now, ttlMs)) return null;
  return env.data ?? null;
}

/**
 * 战棋英雄 JSON → Map。
 * top1/top4 = placementDistribution 中 rank===1 / rank≤4 的 percentage 之和。
 */
export function parseBgHeroStats(json: unknown): Map<string, BgHeroCloudStat> {
  const out = new Map<string, BgHeroCloudStat>();
  if (!json || typeof json !== 'object') return out;
  const heroes = (json as { heroStats?: unknown }).heroStats;
  if (!Array.isArray(heroes)) return out;
  for (const h of heroes) {
    if (!h || typeof h !== 'object') continue;
    const row = h as {
      heroCardId?: unknown;
      averagePosition?: unknown;
      dataPoints?: unknown;
      placementDistribution?: unknown;
    };
    const id = typeof row.heroCardId === 'string' ? row.heroCardId : '';
    if (!id) continue;
    const avgPlace = typeof row.averagePosition === 'number' ? row.averagePosition : NaN;
    const n = typeof row.dataPoints === 'number' ? row.dataPoints : 0;
    if (!Number.isFinite(avgPlace)) continue;
    let top1 = 0;
    let top4 = 0;
    if (Array.isArray(row.placementDistribution)) {
      for (const p of row.placementDistribution) {
        if (!p || typeof p !== 'object') continue;
        const rank = (p as { rank?: unknown }).rank;
        const pct = (p as { percentage?: unknown }).percentage;
        if (typeof rank !== 'number' || typeof pct !== 'number') continue;
        if (rank === 1) top1 += pct;
        if (rank <= 4) top4 += pct;
      }
    }
    out.set(id, { avgPlace, top1, top4, n });
  }
  return out;
}

/** 竞技场 match stats 原始条目 */
interface ArenaMatchStatRow {
  cardId?: string;
  stats?: {
    drawn?: number;
    drawnThenWin?: number;
    decksWithCard?: number;
    decksWithCardThenWin?: number;
  };
}

/** 竞技场 draft stats 原始条目 */
interface ArenaDraftStatRow {
  cardId?: string;
  statsByWins?: Record<string, { offered?: number; picked?: number }>;
}

/**
 * 竞技场卡牌 JSON → Map。
 * drawnWr / deckWr 来自 match stats；pickRate 来自 draft stats（wins=0 档）。
 * 输出为 0–100 百分比。
 */
export function parseArenaCardStats(matchJson: unknown, draftJson?: unknown): Map<string, ArenaCardCloudStat> {
  const out = new Map<string, ArenaCardCloudStat>();
  if (!matchJson || typeof matchJson !== 'object') return out;
  const stats = (matchJson as { stats?: unknown }).stats;
  if (!Array.isArray(stats)) return out;

  const pickRates = new Map<string, number>();
  if (draftJson && typeof draftJson === 'object') {
    const dstats = (draftJson as { stats?: unknown }).stats;
    if (Array.isArray(dstats)) {
      for (const d of dstats as ArenaDraftStatRow[]) {
        if (!d?.cardId) continue;
        const zero = d.statsByWins?.['0'];
        if (!zero || !zero.offered) continue;
        pickRates.set(d.cardId, (100 * (zero.picked ?? 0)) / zero.offered);
      }
    }
  }

  for (const row of stats as ArenaMatchStatRow[]) {
    if (!row?.cardId || !row.stats) continue;
    const s = row.stats;
    const entry: ArenaCardCloudStat = {};
    if (typeof s.drawn === 'number' && s.drawn > 0 && typeof s.drawnThenWin === 'number') {
      entry.drawnWr = (100 * s.drawnThenWin) / s.drawn;
    }
    if (
      typeof s.decksWithCard === 'number' &&
      s.decksWithCard > 0 &&
      typeof s.decksWithCardThenWin === 'number'
    ) {
      entry.deckWr = (100 * s.decksWithCardThenWin) / s.decksWithCard;
    }
    const pr = pickRates.get(row.cardId);
    if (pr != null && Number.isFinite(pr)) entry.pickRate = pr;
    if (entry.drawnWr === undefined && entry.deckWr === undefined && entry.pickRate === undefined) {
      continue;
    }
    out.set(row.cardId, entry);
  }
  return out;
}

/**
 * 构筑原型概览 → Map。
 * 实测 standard/legend-diamond/last-patch/overview-from-hourly.gz.json：
 *   archetypeStats: [{ name, winrate(0–1), totalGames, ... }]
 */
export function parseConstructedArchetypes(json: unknown): Map<string, ConstructedArchetypeCloudStat> {
  const out = new Map<string, ConstructedArchetypeCloudStat>();
  if (!json || typeof json !== 'object') return out;
  const list = (json as { archetypeStats?: unknown }).archetypeStats;
  if (!Array.isArray(list)) return out;
  for (const a of list) {
    if (!a || typeof a !== 'object') continue;
    const row = a as { name?: unknown; winrate?: unknown; totalGames?: unknown };
    const name = typeof row.name === 'string' ? row.name : '';
    if (!name) continue;
    const wrRaw = typeof row.winrate === 'number' ? row.winrate : NaN;
    const n = typeof row.totalGames === 'number' ? row.totalGames : 0;
    if (!Number.isFinite(wrRaw)) continue;
    // API 为 0–1；统一输出 0–100（避免 0.55*100 浮点毛刺）
    const wr = wrRaw <= 1 ? Math.round(wrRaw * 10000) / 100 : wrRaw;
    out.set(name, { wr, n });
  }
  return out;
}

/** 构筑 archetype 明细中的单卡统计（可选：合入本地 metaStats） */
export interface ConstructedCardDataRow {
  cardId?: string;
  inStartingDeck?: number;
  drawn?: number;
  drawnThenWin?: number;
  drawnBeforeMulligan?: number;
  keptInMulligan?: number;
  inHandAfterMulligan?: number;
  inHandAfterMulliganThenWin?: number;
}

/**
 * 将多份 cardsData（可来自多个原型明细）加权合并为 metaStats 形状。
 * wr=抽到胜率、mullKeep=留牌率、mullWr=留牌后胜率；均为 0–100。
 */
export function parseConstructedCardStats(
  cardsDataLists: ConstructedCardDataRow[][],
): Record<string, MetaCardStats> {
  type Acc = {
    drawn: number;
    drawnThenWin: number;
    drawnBeforeMulligan: number;
    keptInMulligan: number;
    inHandAfterMulligan: number;
    inHandAfterMulliganThenWin: number;
  };
  const acc = new Map<string, Acc>();
  for (const list of cardsDataLists) {
    if (!Array.isArray(list)) continue;
    for (const c of list) {
      if (!c?.cardId) continue;
      const cur = acc.get(c.cardId) ?? {
        drawn: 0,
        drawnThenWin: 0,
        drawnBeforeMulligan: 0,
        keptInMulligan: 0,
        inHandAfterMulligan: 0,
        inHandAfterMulliganThenWin: 0,
      };
      cur.drawn += c.drawn ?? 0;
      cur.drawnThenWin += c.drawnThenWin ?? 0;
      cur.drawnBeforeMulligan += c.drawnBeforeMulligan ?? 0;
      cur.keptInMulligan += c.keptInMulligan ?? 0;
      cur.inHandAfterMulligan += c.inHandAfterMulligan ?? 0;
      cur.inHandAfterMulliganThenWin += c.inHandAfterMulliganThenWin ?? 0;
      acc.set(c.cardId, cur);
    }
  }
  const out: Record<string, MetaCardStats> = {};
  for (const [id, a] of acc) {
    const entry: MetaCardStats = {};
    if (a.drawn > 0) entry.wr = (100 * a.drawnThenWin) / a.drawn;
    if (a.drawnBeforeMulligan > 0) entry.mullKeep = (100 * a.keptInMulligan) / a.drawnBeforeMulligan;
    if (a.inHandAfterMulligan > 0) {
      entry.mullWr = (100 * a.inHandAfterMulliganThenWin) / a.inHandAfterMulligan;
    }
    if (entry.wr === undefined && entry.mullKeep === undefined && entry.mullWr === undefined) continue;
    out[id] = entry;
  }
  return out;
}

/**
 * Firestone 公开静态统计服务（S3 gzip JSON，无需鉴权）。
 * 磁盘缓存：cacheDir/<key>.json，TTL 12h；网络失败静默回落缓存或 null。
 * 数据来源致谢：Firestone / Zero-to-Heroes。
 */
export class CloudStatsService {
  private readonly fetchFn: FetchFn;
  private readonly now: () => number;
  /** 设置开关；false 时公开方法一律返回 null */
  enabled: boolean;
  /** 最近一次成功拉取的时间戳（任一数据集） */
  updatedAt: number | undefined;

  constructor(
    private cacheDir: string,
    opts: CloudStatsServiceOptions = {},
  ) {
    this.fetchFn = opts.fetchFn ?? fetch;
    this.now = opts.now ?? (() => Date.now());
    this.enabled = opts.enabled ?? false;
  }

  /**
   * 拉取 JSON：先按明文解析 arrayBuffer；失败再 zlib.gunzipSync。
   * （部分 CDN 已在传输层解压，body 实为明文；也有仍带 gzip 魔数的情况。）
   */
  async fetchJsonGz(url: string): Promise<unknown | null> {
    const ac = new AbortController();
    const timer = setTimeout(() => ac.abort(), FETCH_TIMEOUT_MS);
    try {
      const res = await this.fetchFn(url, {
        signal: ac.signal,
        headers: { 'Accept-Encoding': 'gzip, deflate, identity' },
      });
      if (!res.ok) return null;
      // 优先尝试 Response.json()（明文或运行时已解压时）
      try {
        const cloned = res.clone();
        return (await cloned.json()) as unknown;
      } catch {
        /* 再走 buffer + gunzip 兜底 */
      }
      const buf = Buffer.from(await res.arrayBuffer());
      try {
        return JSON.parse(buf.toString('utf8')) as unknown;
      } catch {
        try {
          return JSON.parse(zlib.gunzipSync(buf).toString('utf8')) as unknown;
        } catch {
          return null;
        }
      }
    } catch {
      return null;
    } finally {
      clearTimeout(timer);
    }
  }

  /** 读新鲜缓存；过期或不存在返回 null。命中时同步 updatedAt。 */
  readCache<T>(name: string): T | null {
    const env = this.readEnvelope<T>(name);
    if (!env || !isCacheFresh(env.fetchedAt, this.now())) return null;
    this.updatedAt = env.fetchedAt;
    return env.data;
  }

  /** 读任意缓存（含过期），供网络失败回落 */
  readCacheStale<T>(name: string): T | null {
    const env = this.readEnvelope<T>(name);
    if (!env) return null;
    this.updatedAt = env.fetchedAt;
    return env.data;
  }

  private readEnvelope<T>(name: string): CacheEnvelope<T> | null {
    try {
      const file = path.join(this.cacheDir, `${name}.json`);
      if (!fs.existsSync(file)) return null;
      const raw = JSON.parse(fs.readFileSync(file, 'utf8')) as unknown;
      if (!raw || typeof raw !== 'object') return null;
      const env = raw as CacheEnvelope<T>;
      if (typeof env.fetchedAt !== 'number') return null;
      return env;
    } catch {
      return null;
    }
  }

  /** 写缓存（带 fetchedAt） */
  writeCache<T>(name: string, data: T): void {
    try {
      fs.mkdirSync(this.cacheDir, { recursive: true });
      const file = path.join(this.cacheDir, `${name}.json`);
      const envelope = wrapCache(data, this.now());
      fs.writeFileSync(file, JSON.stringify(envelope), 'utf8');
    } catch {
      /* 磁盘失败静默 */
    }
  }

  /** 缓存命中或网络拉取原始 JSON；失败回落过期缓存 */
  private async loadRaw(name: string, url: string): Promise<unknown | null> {
    const cached = this.readCache<unknown>(name);
    if (cached != null) return cached;
    const json = await this.fetchJsonGz(url);
    if (json != null) {
      this.writeCache(name, json);
      this.updatedAt = this.now();
      return json;
    }
    return this.readCacheStale<unknown>(name);
  }

  /**
   * 战棋英雄场均 / 前四 / 冠军率（mmr-100 / last-patch）。
   * URL: /api/bgs/hero-stats/mmr-100/last-patch/overview-from-hourly.gz.json
   */
  async bgHeroStats(): Promise<Map<string, BgHeroCloudStat> | null> {
    if (!this.enabled) return null;
    const url = `${BASE}/bgs/hero-stats/mmr-100/last-patch/overview-from-hourly.gz.json`;
    const json = await this.loadRaw('bg-hero-stats', url);
    if (json == null) return null;
    const map = parseBgHeroStats(json);
    return map.size ? map : null;
  }

  /**
   * 地下竞技场卡牌统计（modeFilter=arena-underground, context=global, time=last-patch）。
   * Firestone 默认也偏地下模式；普通竞技场可用 arena。
   */
  async arenaCardStats(mode: 'arena' | 'underground' = 'underground'): Promise<Map<string, ArenaCardCloudStat> | null> {
    if (!this.enabled) return null;
    const modeFilter = mode === 'underground' ? 'arena-underground' : 'arena';
    const matchUrl = `${BASE}/arena/stats/cards/${modeFilter}/last-patch/global.gz.json`;
    const draftUrl = `${BASE}/arena/stats/draft/${modeFilter}/last-patch/global.gz.json`;
    const matchName = `arena-cards-${modeFilter}`;
    const draftName = `arena-draft-${modeFilter}`;
    const [matchJson, draftJson] = await Promise.all([
      this.loadRaw(matchName, matchUrl),
      this.loadRaw(draftName, draftUrl),
    ]);
    if (matchJson == null) return null;
    const map = parseArenaCardStats(matchJson, draftJson ?? undefined);
    return map.size ? map : null;
  }

  /**
   * 标准构筑原型胜率（format=standard, rank=legend-diamond, time=last-patch）。
   * URL: /api/constructed/stats/archetypes/standard/legend-diamond/last-patch/overview-from-hourly.gz.json
   */
  async constructedArchetypes(): Promise<Map<string, ConstructedArchetypeCloudStat> | null> {
    if (!this.enabled) return null;
    const url = `${BASE}/constructed/stats/archetypes/standard/legend-diamond/last-patch/overview-from-hourly.gz.json`;
    const json = await this.loadRaw('constructed-archetypes', url);
    if (json == null) return null;
    const map = parseConstructedArchetypes(json);
    return map.size ? map : null;
  }

  /**
   * 构筑卡牌 meta（可选增强）：拉取标准传说档原型概览 + 场次最多的若干原型明细，加权合并 cardsData。
   * 结构不可用时返回 null。
   */
  async getConstructedCardStats(): Promise<Record<string, MetaCardStats> | null> {
    if (!this.enabled) return null;
    const aggregated = this.readCache<Record<string, MetaCardStats>>('constructed-cards-agg');
    if (aggregated && typeof aggregated === 'object') {
      return aggregated;
    }

    const overviewUrl = `${BASE}/constructed/stats/archetypes/standard/legend/last-patch/overview-from-hourly.gz.json`;
    const overview = await this.loadRaw('constructed-archetypes-overview', overviewUrl);
    if (!overview || typeof overview !== 'object') return null;
    const list = (overview as { archetypeStats?: unknown }).archetypeStats;
    if (!Array.isArray(list) || list.length === 0) return null;

    const top = [...list]
      .filter((a): a is { id: number; totalGames?: number } => !!a && typeof (a as { id?: unknown }).id === 'number')
      .sort((a, b) => (b.totalGames ?? 0) - (a.totalGames ?? 0))
      .slice(0, 12);

    const details: ConstructedCardDataRow[][] = [];
    await Promise.all(
      top.map(async (a) => {
        const url = `${BASE}/constructed/stats/archetypes/standard/legend/last-patch/archetype/${a.id}.gz.json`;
        const json = await this.loadRaw(`constructed-archetype-${a.id}`, url);
        if (!json || typeof json !== 'object') return;
        const cardsData = (json as { cardsData?: unknown }).cardsData;
        if (Array.isArray(cardsData)) details.push(cardsData as ConstructedCardDataRow[]);
      }),
    );

    if (!details.length) return null;
    const map = parseConstructedCardStats(details);
    if (Object.keys(map).length === 0) return null;
    this.writeCache('constructed-cards-agg', map);
    this.updatedAt = this.now();
    return map;
  }

  /** @deprecated 使用 bgHeroStats */
  async getBgHeroStats(): Promise<Map<string, BgHeroCloudStat>> {
    return (await this.bgHeroStats()) ?? new Map();
  }

  /** @deprecated 使用 arenaCardStats */
  async getArenaCardStats(mode: 'arena' | 'underground'): Promise<Map<string, ArenaCardCloudStat>> {
    return (await this.arenaCardStats(mode)) ?? new Map();
  }
}
