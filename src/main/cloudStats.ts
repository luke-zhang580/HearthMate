import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import type { MetaCardStats } from './metaStats';

/** 磁盘缓存有效期：12 小时 */
export const CLOUD_CACHE_TTL_MS = 12 * 60 * 60 * 1000;

const FETCH_TIMEOUT_MS = 15_000;
const BASE = 'https://static.zerotoheroes.com/api';

/** 战棋英雄环境统计 */
export interface BgHeroCloudStat {
  avgPlace: number;
  games: number;
  /** top4 百分比（0–100） */
  top4: number;
  /** top1 百分比（0–100） */
  top1: number;
}

/** 竞技场卡牌环境统计（比率已换算为 0–100） */
export interface ArenaCardCloudStat {
  drawnWr?: number;
  deckWr?: number;
  pickRate?: number;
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
 * placementDistribution: { rank, percentage }；top1/top4 为百分比之和。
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
    const games = typeof row.dataPoints === 'number' ? row.dataPoints : 0;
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
    out.set(id, { avgPlace, games, top1, top4 });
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

/** 构筑 archetype 明细中的单卡统计 */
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
 * 磁盘缓存：cacheDir/<name>.json，TTL 12h。
 */
export class CloudStatsService {
  private readonly fetchFn: FetchFn;
  private readonly now: () => number;
  /** 最近一次成功拉取的时间戳（任一数据集） */
  updatedAt: number | undefined;

  constructor(
    private cacheDir: string,
    opts: CloudStatsServiceOptions = {},
  ) {
    this.fetchFn = opts.fetchFn ?? fetch;
    this.now = opts.now ?? (() => Date.now());
  }

  /** 拉取 gzip/明文 JSON；超时或失败返回 null（静默） */
  async fetchJsonGz(url: string): Promise<unknown | null> {
    const ac = new AbortController();
    const timer = setTimeout(() => ac.abort(), FETCH_TIMEOUT_MS);
    try {
      const res = await this.fetchFn(url, { signal: ac.signal });
      if (!res.ok) return null;
      const buf = Buffer.from(await res.arrayBuffer());
      let txt: string;
      try {
        txt = zlib.gunzipSync(buf).toString('utf8');
      } catch {
        txt = buf.toString('utf8');
      }
      return JSON.parse(txt) as unknown;
    } catch {
      return null;
    } finally {
      clearTimeout(timer);
    }
  }

  /** 读缓存；过期或不存在返回 null。命中时同步 updatedAt。 */
  readCache<T>(name: string): T | null {
    try {
      const file = path.join(this.cacheDir, `${name}.json`);
      if (!fs.existsSync(file)) return null;
      const raw = JSON.parse(fs.readFileSync(file, 'utf8')) as unknown;
      if (!raw || typeof raw !== 'object') return null;
      const env = raw as { fetchedAt?: number; data?: T };
      if (typeof env.fetchedAt !== 'number' || !isCacheFresh(env.fetchedAt, this.now())) return null;
      this.updatedAt = env.fetchedAt;
      return (env.data ?? null) as T | null;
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

  /** 缓存命中或网络拉取原始 JSON */
  private async loadRaw(name: string, url: string): Promise<unknown | null> {
    const cached = this.readCache<unknown>(name);
    if (cached != null) return cached;
    const json = await this.fetchJsonGz(url);
    if (json == null) return null;
    this.writeCache(name, json);
    this.updatedAt = this.now();
    return json;
  }

  /** 战棋英雄场均/前四（mmr-100 / last-patch） */
  async getBgHeroStats(): Promise<Map<string, BgHeroCloudStat>> {
    const url = `${BASE}/bgs/hero-stats/mmr-100/last-patch/overview-from-hourly.gz.json`;
    const json = await this.loadRaw('bg-hero-stats', url);
    return parseBgHeroStats(json);
  }

  /**
   * 竞技场卡牌统计。
   * mode: arena → arena；underground → arena-underground。
   * context=global，timePeriod=last-patch。
   */
  async getArenaCardStats(mode: 'arena' | 'underground'): Promise<Map<string, ArenaCardCloudStat>> {
    const modeFilter = mode === 'underground' ? 'arena-underground' : 'arena';
    const matchUrl = `${BASE}/arena/stats/cards/${modeFilter}/last-patch/global.gz.json`;
    const draftUrl = `${BASE}/arena/stats/draft/${modeFilter}/last-patch/global.gz.json`;
    const matchName = `arena-cards-${modeFilter}`;
    const draftName = `arena-draft-${modeFilter}`;
    const [matchJson, draftJson] = await Promise.all([
      this.loadRaw(matchName, matchUrl),
      this.loadRaw(draftName, draftUrl),
    ]);
    return parseArenaCardStats(matchJson, draftJson ?? undefined);
  }

  /**
   * 构筑卡牌 meta：拉取标准传说档原型概览 + 场次最多的若干原型明细，加权合并 cardsData。
   * 结构不可用时返回 null。
   */
  async getConstructedCardStats(): Promise<Record<string, MetaCardStats> | null> {
    // 优先读已聚合缓存，避免每次刷明细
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
}
