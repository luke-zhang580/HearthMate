import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import { promisify } from 'node:util';
import { writeJsonAtomic, writeJsonAtomicAsync } from './fsSafe';
import { fetchBytesLimited, fetchJsonLimited, HEARTHMATE_USER_AGENT } from './fetchSafe';
import { cardMatchesGenPool, type GenPoolFilter } from './hs/outFinder';
import { normalizeSecretId, SECRET_TRIGGERS } from './hs/secrets';
import { compareCardName } from './collate';
import {
  emptyRelatedData,
  fetchRelatedFromBlizzard,
  isValidRelatedData,
  RelatedData,
  RelatedFetchError,
} from './relatedData';
import { darkGiftPoolHit, emptyFirestonePack, type FirestonePack } from './firestonePack';
import { specialPoolKeyOf, type SpecialHandPool } from './hs/handPools';
import { cardIdLookupKeys, stripSetPrefix } from '../shared/cardId.js';
import {
  ARENA_SETS_MIN_MATCHED,
  CARD_SETS_CACHE_VERSION,
  type CardSetsSource,
  type CardSetsStatus,
  decodeCardSetsCache,
  deriveSetsFrom,
  OFFICIAL_STANDARD_MAX_BYTES,
  officialStandardPageUrl,
  parseOfficialCardsPage,
  STANDARD_SETS_MIN_MATCHED,
} from './cardSets';
import {
  cardsSnapshotFileName,
  type CardsSnapshot,
  decodeCardsSnapshot,
  hsjsonCardsUrl,
  HSJSON_LATEST_INDEX_URL,
  isValidCardsArray,
  mapHsjsonCards,
  parseHsjsonBuild,
} from './cardsSnapshot';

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
  /** HearthstoneJSON counterpartCards[0]：同卡另一套的 dbfId（Firestone getRootCardId） */
  counterpartDbfId?: number;
  /** HearthstoneJSON deckDuplicateDbfId */
  deckDuplicateDbfId?: number;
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

type CardDetailsLite = ReturnType<typeof cardDetailsLite>;

/** get-card-details 的动态池：lite 化后缺字段不占位；无池返回 null */
export function cardDetailsDynamic(
  dyn: {
    kind: string;
    cards: Parameters<typeof cardDetailsLite>[0][];
    oracleKind?: string;
    affectKind?: string;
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
  affectKind?: string;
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
    ...(dyn.affectKind ? { affectKind: dyn.affectKind } : {}),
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
  /** 当前品质对应的官网插画（金色/钻石/异画；缺失时前端回退 HSJSON） */
  premiumImage?: string;
  dynamic: ReturnType<typeof cardDetailsDynamic>;
}) {
  return {
    card: opts.card ? cardDetailsLite(opts.card) : null,
    parents: opts.parents.map(cardDetailsLite),
    related: opts.related.map(cardDetailsLite),
    goldImage: opts.goldImage,
    premiumImage: opts.premiumImage,
    dynamic: opts.dynamic,
  };
}

type CardsDbStatus = 'idle' | 'downloading' | 'ready' | 'error';
/** 当前卡名数据的来源：随包快照 / 本地缓存 / 本次联网下载 */
type CardsDbSource = 'bundled' | 'cache' | 'network';

/** 缓存元数据（cards-<locale>-v6.meta.json）格式版本 */
const CARDS_META_VERSION = 1;

/** 本地数据加载结果：来源、build 号、是否属于「必须升级」的旧格式 */
interface LocalCardsLoad {
  source: CardsDbSource;
  build: number | undefined;
  /** v5 旧缓存缺 attack：无论 build 如何都要升级到 v6 */
  upgradable: boolean;
  /** 随包快照命中时保留卡表，便于 build 相等时直接落成用户缓存 */
  cards?: CardData[];
}

function sameStringSet(a: ReadonlySet<string> | undefined, b: ReadonlySet<string>): boolean {
  if (!a || a.size !== b.size) return false;
  for (const v of b) if (!a.has(v)) return false;
  return true;
}

function isMissingFileError(err: unknown): boolean {
  return (err as NodeJS.ErrnoException | undefined)?.code === 'ENOENT';
}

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

/**
 * 【赛季轮换必改】Patch 36.0（2026-06-30）官方 Arena / Underground 赛季七系列白名单。
 *
 * 竞技场赛季随补丁轮换：轮换后不更新本集合，奥秘助手候选池与生成/发现池会系统性错池。
 * 维护时同步三处：本集合、（若逢年度轮换）STANDARD_SETS、KNOWN_COLLECTIBLE_SETS_2026_08。
 * 运行时哨兵 arenaSetsSentinel（见下）会在卡牌库出现基线外的未知新系列时置 degraded 并
 * 打警示日志；但它只能发现"新系列上线"，无法识别"已知旧系列进出轮换"——后者只能人工核对官方公告。
 */
export const ARENA_SETS_36_0: Set<string> = new Set([
  'ESCAPEFROM_VIOLET_HOLD',
  'TIME_TRAVEL',
  'WHIZBANGS_WORKSHOP',
  'BATTLE_OF_THE_BANDS',
  'REVENDRETH',
  'CORE',
  'EVENT',
]);

/**
 * 【赛季轮换必改】哨兵基线：全部已知可收藏系列码（48 个，2026-08-15 从
 * HSJSON cards.json 实测导出）。卡牌库加载后若出现基线之外的系列且可收藏卡
 * 数量达到 ARENA_SENTINEL_MIN_NEW_SET_CARDS，即视为"新扩展已上线、仓库白名单
 * 尚未维护"（新扩展通常立即进入竞技场轮换与标准），置 degraded 警示。
 * 维护：每次追加 STANDARD_SETS / ARENA_SETS_* 的新系列码时一并追加到这里。
 */
export const KNOWN_COLLECTIBLE_SETS_2026_08: Set<string> = new Set([
  'ALTERAC_VALLEY',
  'BATTLE_OF_THE_BANDS',
  'BLACK_TEMPLE',
  'BOOMSDAY',
  'BRM',
  'CATACLYSM',
  'CORE',
  'CORE_HIDDEN',
  'DALARAN',
  'DARKMOON_FAIRE',
  'DEMON_HUNTER_INITIATE',
  'DRAGONS',
  'EMERALD_DREAM',
  'ESCAPEFROM_VIOLET_HOLD',
  'EVENT',
  'EXPERT1',
  'GANGS',
  'GILNEAS',
  'GVG',
  'HERO_SKINS',
  'ICECROWN',
  'ISLAND_VACATION',
  'KARA',
  'LEGACY',
  'LOE',
  'LOOTAPALOOZA',
  'NAXX',
  'OG',
  'PATH_OF_ARTHAS',
  'RETURN_OF_THE_LICH_KING',
  'REVENDRETH',
  'SCHOLOMANCE',
  'SPACE',
  'STORMWIND',
  'TGT',
  'THE_BARRENS',
  'THE_LOST_CITY',
  'THE_SUNKEN_CITY',
  'TIME_TRAVEL',
  'TITANS',
  'TROLL',
  'ULDUM',
  'UNGORO',
  'VANILLA',
  'WHIZBANGS_WORKSHOP',
  'WILD_WEST',
  'WONDERS',
  'YEAR_OF_THE_DRAGON',
]);

/** 未知新系列可收藏卡达到该数量才告警：新扩展 135–194 张、迷你系列约 38 张，取 20 避开测试夹具/异常单卡噪声 */
export const ARENA_SENTINEL_MIN_NEW_SET_CARDS = 20;

interface ArenaSetsSentinelResult {
  /** true = 出现疑似新扩展系列，ARENA_SETS_* / STANDARD_SETS 可能已过期 */
  degraded: boolean;
  /** 达到阈值的未知系列 → 可收藏卡数 */
  suspectSets: Record<string, number>;
}

/** 默认已知集合：哨兵基线 ∪ 两份白名单（白名单先于基线维护时不误报） */
const SENTINEL_KNOWN_SETS: Set<string> = new Set([
  ...KNOWN_COLLECTIBLE_SETS_2026_08,
  ...STANDARD_SETS,
  ...ARENA_SETS_36_0,
]);

/**
 * ARENA_SETS_36_0 赛季过期哨兵（P1-6b）：统计已知基线外的"未知新系列"可收藏卡。
 * 只依赖本地卡牌库，无网络；fail-open——degraded 仅用于警示日志/状态，不改变卡池行为
 * （卡池仍按白名单 fail-close，宁可少收新卡也不混入错误卡）。
 */
export function arenaSetsSentinel(
  cards: Iterable<Pick<CardData, 'set' | 'collectible'>>,
  knownSets: Set<string> = SENTINEL_KNOWN_SETS,
  minCards: number = ARENA_SENTINEL_MIN_NEW_SET_CARDS,
): ArenaSetsSentinelResult {
  const counts = new Map<string, number>();
  for (const c of cards) {
    if (!c.collectible || !c.set) continue;
    if (knownSets.has(c.set)) continue;
    counts.set(c.set, (counts.get(c.set) ?? 0) + 1);
  }
  const suspectSets: Record<string, number> = {};
  for (const [set, n] of counts) {
    if (n >= minCards) suspectSets[set] = n;
  }
  return { degraded: Object.keys(suspectSets).length > 0, suspectSets };
}

export type CardPoolFormat = 'standard' | 'wild' | 'arena' | 'none';

const DEFAULT_CACHE_TTL_MS = 7 * 24 * 60 * 60 * 1000;
/** `/v1/latest/` 目录索引实测 8 KB；256 KB 足够容纳上游改版后的更长列表 */
const LATEST_INDEX_MAX_BYTES = 256 * 1024;
const gunzipAsync = promisify(zlib.gunzip);
/** HearthstoneJSON cards.json 实测 zhCN ≈ 40 MB；64 MB 留余量（D-08：此前 128 MB） */
const CARDS_JSON_MAX_BYTES = 64 * 1024 * 1024;
/** secretsOfClass / collectiblePool 缓存条数上限（C-24）：按插入序淘汰最旧 */
const POOL_CACHE_MAX = 64;
/** token 命名约定：`<母卡id>t` 后只允许短小写/数字尾巴（t、t2、t3e、ta…） */
const TOKEN_SUFFIX_RE = /^[0-9a-z]{0,4}$/;

/** 小型有界缓存：超过上限按插入序淘汰最旧（Map 保序） */
function boundedSet<K, V>(map: Map<K, V>, key: K, value: V, max: number): void {
  if (map.size >= max) map.delete(map.keys().next().value!);
  map.set(key, value);
}

/** 搜索用预建索引条目（D-20）：小写名 / id 与大写分类字段在构建期算好 */
interface SearchEntry {
  card: CardData;
  nameLower: string;
  idLower: string;
  typeUpper: string;
  classUpper: string;
  classesUpper: string[];
  rarityBucket: string;
}

/** TTL 内视为新鲜；mtime 略超前 now（NTFS 时钟）仍算新鲜，不打网。 */
export function isCardCacheFresh(mtimeMs: number, nowMs: number, ttlMs: number): boolean {
  if (!Number.isFinite(ttlMs)) return true;
  if (ttlMs <= 0) return false;
  return nowMs - mtimeMs <= ttlMs;
}

export function cardsLoadOnReady(smoke: boolean, hasCache: boolean): boolean {
  return !smoke || hasCache;
}

/**
 * 「劣化快照」判据的统一口径（P2-6 衍生卡 / P2-8 Firestone 包共用，两处不得各写一套）。
 *
 * 两种上游故障最终都表现为**条目数骤减**，因此用同一个数量闸门覆盖：
 * - 分页截断：官网 /api/cards 自报 `pageCount: 1`（灰度、热点缓存首页、分页默认值变更），
 *   抓取「正常结束」但只拿到首页，children/parents 从数千条掉到几十条；
 * - 解析器失配：Firestone 换打包器后三组正则只捞到零星几条 related。
 *
 * 判据：新快照条目数必须 ≥ 当前快照的 SNAPSHOT_MIN_RATIO；低于即拒绝落盘、保留旧数据。
 * 当前快照为空（首次抓取 / 内置快照缺失）时不设闸门，否则永远起不来。
 */
export const SNAPSHOT_MIN_RATIO = 0.6;

/**
 * 返回劣化原因文案；未劣化返回 undefined。
 * 调用方负责「记录原因 + 保留旧快照 + 不写盘」，不得只 warn 就继续覆盖。
 */
export function snapshotRegression(
  label: string,
  nextCount: number,
  prevCount: number,
  ratio = SNAPSHOT_MIN_RATIO,
): string | undefined {
  if (!(nextCount > 0)) return `${label}: empty payload (0 entries)`;
  if (!(prevCount > 0)) return undefined;
  const floor = Math.ceil(prevCount * ratio);
  if (nextCount >= floor) return undefined;
  return (
    `${label}: entry count collapsed ${prevCount} -> ${nextCount} ` +
    `(< ${Math.round(ratio * 100)}% of current snapshot); keeping existing data`
  );
}

/** 衍生关系快照的条目数口径：母卡条目 + 衍生卡条目（与内置快照 children/parents 同口径） */
export function relatedDataEntryCount(data: Pick<RelatedData, 'children' | 'parents'>): number {
  return Object.keys(data.children).length + Object.keys(data.parents).length;
}

/** Firestone 包的条目数口径：related 源卡条目 + 具名分组条目 */
export function firestonePackEntryCount(
  pack: Pick<FirestonePack, 'related' | 'groups'> | null | undefined,
): number {
  if (!pack) return 0;
  return Object.keys(pack.related).length + Object.keys(pack.groups).length;
}

/** 卡牌数据库：来自 HearthstoneJSON（https://hearthstonejson.com），按语言缓存到本地 */
export class CardsDb {
  private byId = new Map<string, CardData>();
  private byDbf = new Map<number, CardData>();
  status: CardsDbStatus = 'idle';
  locale = 'zhCN';
  count = 0;
  /** 当前卡库正文下载进度；仅 status=downloading 时存在。 */
  downloadedBytes?: number;
  totalBytes?: number;
  error?: string;
  /** 卡库下载成功但写盘失败（D-03）：内存已可用，只记状态供状态页；下次成功写盘清空 */
  persistError?: string;
  /** refreshRelated 抓取成功但写盘失败：内存已切换到新关系，只记状态 */
  relatedPersistError?: string;
  onChange?: () => void;
  /** 在途 load（D-08 single-flight）：同 locale+force 复用；不同参数中止旧下载 */
  private inflight: { key: string; promise: Promise<void>; ac: AbortController } | null = null;
  private fetchTimeoutMs: number;
  private cacheTtlMs: number;
  private downloadMaxAttempts: number;
  private downloadRetryBaseDelayMs: number;
  /** 每次 load 单调递增；异步响应只有 generation 仍为最新时才可提交。 */
  private loadGeneration = 0;
  private lastProgressNoticeBytes = -1;
  private lastProgressNoticePct = -1;
  /** Firestone 本机解包的 related 表（cardId → 可能牌 / 衍生物） */
  private firestoneRelated = new Map<string, string[]>();
  /** Firestone related 反向：衍生物 → 母卡 */
  private firestoneParents = new Map<string, string[]>();
  private darkGifts = new Set<string>();
  private firestoneGroups: Record<string, string[]> = {};
  firestoneVersion?: string;
  firestoneRelatedCount = 0;
  /** 当前内存索引对应的 locale；null 表示尚无数据。用于区分"旧语言数据还在"与"目标语言已就绪" */
  private loadedLocale: string | null = null;
  private bundledDir: string | undefined;
  /**
   * 当前内存数据的来源（D1）：'bundled' 表示还在用随包快照、后台仍在拉最新卡库，
   * 状态页据此区分「离线可用」与「已联网刷新」，不让快照冒充最新数据。
   */
  source?: CardsDbSource;
  /** 当前内存数据对应的 HearthstoneJSON build 号；未知时缺省 */
  build?: number;
  /** 最近一次 build 探测到的线上 build；探测失败（离线）时缺省 */
  latestBuild?: number;

  constructor(
    private cacheDir: string,
    opts?: {
      fetchTimeoutMs?: number;
      cacheTtlMs?: number;
      downloadMaxAttempts?: number;
      downloadRetryBaseDelayMs?: number;
      /** 随包卡库快照所在目录（打包后为 <appPath>/data）；缺省表示没有内置快照可用 */
      bundledDir?: string;
    },
  ) {
    this.bundledDir = opts?.bundledDir;
    this.fetchTimeoutMs = opts?.fetchTimeoutMs ?? 15_000;
    const requestedTtl = opts?.cacheTtlMs;
    this.cacheTtlMs =
      requestedTtl === undefined || Number.isNaN(requestedTtl)
        ? DEFAULT_CACHE_TTL_MS
        : Math.max(0, requestedTtl);
    this.downloadMaxAttempts = opts?.downloadMaxAttempts ?? 3;
    this.downloadRetryBaseDelayMs = opts?.downloadRetryBaseDelayMs ?? 500;
    this.loadCardSetsCache();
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
    const key = `${locale}|${forceDownload ? 1 : 0}`;
    if (this.inflight) {
      if (this.inflight.key === key) return this.inflight.promise;
      // 快速切语言 / 连点刷新：旧下载的结果无论如何会被 generation 丢弃，直接中止省流量与内存
      this.inflight.ac.abort();
    }
    const ac = new AbortController();
    const promise = this.loadUnshared(locale, forceDownload, ac.signal).finally(() => {
      if (this.inflight?.promise === promise) this.inflight = null;
    });
    this.inflight = { key, promise, ac };
    return promise;
  }

  /** 只读本地缓存（同步，不下载）：离线回放工具用（D-32）。成功返回 true。 */
  loadCacheOnly(locale: string): boolean {
    this.loadGeneration++;
    this.locale = locale;
    const cache = this.cachePath(locale);
    const legacy = this.legacyCachePath(locale);
    const ok =
      (fs.existsSync(cache) && this.tryLoadCache(cache, locale)) ||
      (fs.existsSync(legacy) && this.tryLoadCache(legacy, locale));
    if (ok) {
      this.status = 'ready';
      this.clearDownloadProgress();
      this.error = undefined;
      this.onChange?.();
    }
    return ok;
  }

  private async loadUnshared(
    locale: string,
    forceDownload: boolean,
    signal: AbortSignal,
  ): Promise<void> {
    const generation = ++this.loadGeneration;
    this.locale = locale;
    const cache = this.cachePath(locale);

    const local = forceDownload ? undefined : await this.loadLocalData(locale, generation);
    if (generation !== this.loadGeneration) return;
    if (local) {
      this.markLoaded(local.source, local.build);
      if (await this.localDataIsCurrent(cache, local, signal)) {
        if (generation !== this.loadGeneration) return;
        // 随包快照正好等于线上 build：把它落成用户缓存，之后启动不必再解压一遍。
        if (local.source === 'bundled' && local.cards) {
          await this.persistCards(cache, locale, local.cards, local.build);
        }
        return;
      }
      if (generation !== this.loadGeneration) return;
    }

    this.beginDownload();
    try {
      const raw = await this.download(locale, signal, generation);
      if (generation !== this.loadGeneration) return;
      // D-03：先入内存再 best-effort 落盘。此前写盘失败即丢弃整份下载，首启退化为 id 显示。
      this.index(raw);
      this.loadedLocale = locale;
      // 下载成功即证明网络可用：探测失败时补一次，否则缓存元数据缺 build 会让下次启动白下一遍。
      const build = this.latestBuild ?? (await this.fetchLatestBuild(signal));
      if (generation !== this.loadGeneration) return;
      this.markLoaded('network', build);
      await this.persistCards(cache, locale, raw, build);
    } catch (e) {
      if (generation !== this.loadGeneration) return;
      this.error = e instanceof Error ? e.message : String(e);
      if (this.loadedLocale === locale && this.count > 0) {
        // 同语言旧数据仍在内存（含内置快照）：刷新失败不降级
        this.status = 'ready';
      } else if (fs.existsSync(cache) && this.tryLoadCache(cache, locale)) {
        // 下载失败但目标语言仍有可用旧缓存（如 forceDownload 场景）
        this.source = 'cache';
        this.build = this.readCacheMeta(locale)?.build;
        this.status = 'ready';
      } else {
        this.status = 'error';
      }
      this.clearDownloadProgress();
    }
    this.onChange?.();
  }

  /**
   * 本地可上屏数据：先用户缓存（v6 → v5），再随包快照（D1）。
   * 返回 undefined 表示这台机器上这个语言一张卡名都没有，必须走网络。
   */
  private async loadLocalData(
    locale: string,
    generation: number,
  ): Promise<LocalCardsLoad | undefined> {
    const cache = this.cachePath(locale);
    const legacy = this.legacyCachePath(locale);
    if (fs.existsSync(cache) && this.tryLoadCache(cache, locale)) {
      return { source: 'cache', build: this.readCacheMeta(locale)?.build, upgradable: false };
    }
    // v5 缺 attack：一律当过期，在线时升到 v6；离线仍保留这份可用索引。
    if (fs.existsSync(legacy) && this.tryLoadCache(legacy, locale)) {
      return { source: 'cache', build: undefined, upgradable: true };
    }
    const snapshot = await this.loadBundledSnapshot(locale);
    if (generation !== this.loadGeneration || !snapshot) return undefined;
    this.index(snapshot.cards);
    this.loadedLocale = locale;
    return { source: 'bundled', build: snapshot.build, upgradable: false, cards: snapshot.cards };
  }

  private markLoaded(source: CardsDbSource, build: number | undefined): void {
    this.source = source;
    this.build = build;
    this.status = 'ready';
    this.clearDownloadProgress();
    this.error = undefined;
    this.onChange?.();
  }

  private beginDownload(): void {
    this.status = 'downloading';
    this.downloadedBytes = 0;
    this.totalBytes = undefined;
    this.lastProgressNoticeBytes = -1;
    this.lastProgressNoticePct = -1;
    this.onChange?.();
  }

  private clearDownloadProgress(): void {
    this.downloadedBytes = undefined;
    this.totalBytes = undefined;
    this.lastProgressNoticeBytes = -1;
    this.lastProgressNoticePct = -1;
  }

  private noteDownloadProgress(received: number, total?: number): void {
    const safeReceived = Math.max(0, Math.floor(received));
    const safeTotal =
      total !== undefined && Number.isFinite(total) && total > 0 ? Math.floor(total) : undefined;
    this.downloadedBytes = safeReceived;
    this.totalBytes = safeTotal;
    const pct = safeTotal ? Math.min(100, Math.floor((safeReceived / safeTotal) * 100)) : -1;
    // 大正文按 1% 或 256 KiB 节流广播；首帧与完成帧始终发。
    if (
      this.lastProgressNoticeBytes < 0 ||
      safeReceived === safeTotal ||
      pct > this.lastProgressNoticePct ||
      safeReceived - this.lastProgressNoticeBytes >= 256 * 1024
    ) {
      this.lastProgressNoticeBytes = safeReceived;
      this.lastProgressNoticePct = pct;
      this.onChange?.();
    }
  }

  /**
   * 首装离线兜底（D1）：解压随包裁剪快照，卡名立即可用，不再整屏原始 cardId。
   * gunzip 走异步线程池，不在主线程上解 20 MB。缺失 / 版本不符 / 结构非法一律返回 undefined。
   */
  private async loadBundledSnapshot(locale: string): Promise<CardsSnapshot | undefined> {
    if (!this.bundledDir) return undefined;
    const file = path.join(this.bundledDir, cardsSnapshotFileName(locale));
    let text: string;
    try {
      const gz = await fs.promises.readFile(file);
      const plain = await gunzipAsync(gz, { maxOutputLength: CARDS_JSON_MAX_BYTES });
      text = plain.toString('utf8');
    } catch (err) {
      if (!isMissingFileError(err)) {
        console.warn(
          '[cards] bundled snapshot unreadable',
          err instanceof Error ? err.message : err,
        );
      }
      return undefined;
    }
    const snapshot = decodeCardsSnapshot(text);
    if (!snapshot || snapshot.locale !== locale) {
      console.warn(`[cards] bundled snapshot rejected (locale ${locale})`);
      return undefined;
    }
    return snapshot;
  }

  /**
   * 过期判定（D2）：以 HearthstoneJSON 的 build 号为准——补丁日新卡当天就能刷到，
   * 而不是最长等 7 天 mtime TTL。探测不到 build（离线 / 上游改版）时才回落 mtime TTL；
   * 随包快照没有可信 mtime，探测失败时一律当过期继续尝试下载。
   */
  private async localDataIsCurrent(
    cacheFile: string,
    local: LocalCardsLoad,
    signal: AbortSignal,
  ): Promise<boolean> {
    if (local.upgradable) return false;
    const latest = await this.fetchLatestBuild(signal);
    this.latestBuild = latest;
    if (latest === undefined) {
      return local.source === 'bundled' ? false : this.isCacheFresh(cacheFile);
    }
    return local.build !== undefined && local.build === latest;
  }

  /**
   * 线上当前 build 号：8 KB 的目录索引，一次尝试 + 短超时——离线时不该为一个过期判定
   * 把启动拖满三轮退避。失败返回 undefined，由调用方回落 mtime TTL。
   */
  private async fetchLatestBuild(signal?: AbortSignal): Promise<number | undefined> {
    try {
      const body = await fetchBytesLimited(HSJSON_LATEST_INDEX_URL, {
        maxBytes: LATEST_INDEX_MAX_BYTES,
        timeoutMs: Math.min(this.fetchTimeoutMs, 8_000),
        userAgent: HEARTHMATE_USER_AGENT,
        maxAttempts: 1,
        ...(signal ? { signal } : {}),
      });
      return parseHsjsonBuild(body.toString('utf8'));
    } catch {
      return undefined;
    }
  }

  /**
   * 落盘卡表 + build 元数据；失败只记 persistError（内存已可用，不能丢整份数据）。
   * 约 20 MB 的卡表走异步原子写（D6）：内存索引此刻已经建好，界面不必等这次写盘，
   * 主线程也不该被 20 MB 的同步 stringify + write 卡住。
   */
  private async persistCards(
    cache: string,
    locale: string,
    raw: CardData[],
    build: number | undefined,
  ): Promise<void> {
    try {
      await writeJsonAtomicAsync(cache, raw);
      await writeJsonAtomicAsync(this.metaPath(locale), {
        v: CARDS_META_VERSION,
        ...(build !== undefined ? { build } : {}),
        fetchedAt: Date.now(),
      });
      this.persistError = undefined;
      // v6 写盘成功后立即清掉同语言 v5 遗留（P2-21b）：否则将来 v6 损坏被自愈删除时，
      // hasCache/load 会落回缺 attack 字段的 v5 旧缓存，"缺字段问题复活"。
      try {
        fs.rmSync(this.legacyCachePath(locale), { force: true });
      } catch {
        /* 删除失败不影响本次加载；下次升级成功时再试 */
      }
    } catch (writeErr) {
      this.persistError = writeErr instanceof Error ? writeErr.message : String(writeErr);
      console.warn('[cards] cache persist failed', this.persistError);
    }
  }

  /** mtime TTL：只在探测不到 build 号（离线 / 上游改版）时兜底，不再是主判据。 */
  private isCacheFresh(cache: string): boolean {
    try {
      return isCardCacheFresh(fs.statSync(cache).mtimeMs, Date.now(), this.cacheTtlMs);
    } catch {
      return false;
    }
  }

  private metaPath(locale: string): string {
    return path.join(this.cacheDir, `cards-${locale}-v6.meta.json`);
  }

  /** 缓存元数据（build 号）；缺失 / 损坏返回 undefined，调用方按「无 build」处理。 */
  private readCacheMeta(locale: string): { build?: number } | undefined {
    let parsed: unknown;
    try {
      parsed = JSON.parse(fs.readFileSync(this.metaPath(locale), 'utf8')) as unknown;
    } catch {
      return undefined;
    }
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return undefined;
    const o = parsed as Record<string, unknown>;
    if (o.v !== CARDS_META_VERSION) return undefined;
    const build = o.build;
    if (typeof build !== 'number' || !Number.isSafeInteger(build) || build <= 0) return {};
    return { build };
  }

  /** 从 HearthstoneJSON 下载并裁剪为 CardData 列表；失败/超时/结构异常抛错 */
  private async download(
    locale: string,
    signal: AbortSignal | undefined,
    generation: number,
  ): Promise<CardData[]> {
    // 统一网络口径（P2-21c）：UA 标识 + 默认 3 次指数退避，对齐 relatedData 先例。
    // 重试只覆盖传输层（网络错误/非 2xx/截断解析失败）；映射 schema 校验是确定性失败，不重试。
    const json = await fetchJsonLimited(hsjsonCardsUrl(locale), {
      maxBytes: CARDS_JSON_MAX_BYTES,
      timeoutMs: this.fetchTimeoutMs,
      userAgent: HEARTHMATE_USER_AGENT,
      maxAttempts: this.downloadMaxAttempts,
      retryBaseDelayMs: this.downloadRetryBaseDelayMs,
      onProgress: (received, total) => {
        if (generation === this.loadGeneration) this.noteDownloadProgress(received, total);
      },
      ...(signal ? { signal } : {}),
    });
    // 裁剪规则与随包快照脚本共用同一实现（cardsSnapshot.ts），避免两侧字段口径漂移。
    return mapHsjsonCards(json);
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
    this.buildTokenIndex();
    this.buildSearchIndex();
    // 赛季过期哨兵（P1-6b）：只警示，不改变卡池行为
    this.arenaSentinel = arenaSetsSentinel(this.byId.values());
    if (this.arenaSentinel.degraded) {
      const sets = Object.entries(this.arenaSentinel.suspectSets)
        .map(([set, n]) => `${set}(${n})`)
        .join(', ');
      console.warn(
        `[cards] 竞技场/标准白名单疑似过期：检测到未知新系列 ${sets}；` +
          '赛季轮换后需更新 ARENA_SETS_36_0 / STANDARD_SETS / KNOWN_COLLECTIBLE_SETS_2026_08',
      );
    }
  }

  /** token 命名兜底的反向索引：id 中每个小写 t 的切分前缀 → 以 `<前缀>t…` 命名的非魔法效果卡 */
  private tokenByBase = new Map<string, CardData[]>();
  /** 最近一次 index() 的赛季哨兵结论；未加载时为非降级空结果 */
  private arenaSentinel: ArenaSetsSentinelResult = { degraded: false, suspectSets: {} };

  /* ------------------------------------------------------------------
   * 标准 / 竞技场卡池：派生优先，失败回落 cards.ts 常量（L5）
   * ---------------------------------------------------------------- */

  private derivedStandard: ReadonlySet<string> | undefined;
  private derivedArena: ReadonlySet<string> | undefined;
  private standardSetsState = { source: 'builtin' as CardSetsSource, failures: 0 } as {
    source: CardSetsSource;
    matched?: number;
    lastError?: string;
    failures: number;
  };
  private arenaSetsState = { source: 'builtin' as CardSetsSource, failures: 0 } as {
    source: CardSetsSource;
    matched?: number;
    lastError?: string;
    failures: number;
  };
  /** card-sets 缓存里记的 build；与当前 build 相等时不必重新派生 */
  private cardSetsBuild: number | undefined;

  /**
   * 当前标准合法系列。**接口名固定**（日志管线 WP-C 直接调用），派生失败时返回内置常量，
   * 调用方无需区分来源——想知道来源看 cardSetsStatus()。
   */
  standardSets(): ReadonlySet<string> {
    return this.derivedStandard ?? STANDARD_SETS;
  }

  isStandardSet(set: string | undefined): boolean {
    return !!set && this.standardSets().has(set);
  }

  /** 当前竞技场赛季系列（由已抓取的发现池反推；失败回落 ARENA_SETS_36_0） */
  arenaSets(): ReadonlySet<string> {
    return this.derivedArena ?? ARENA_SETS_36_0;
  }

  isArenaSet(set: string | undefined): boolean {
    return !!set && this.arenaSets().has(set);
  }

  /** 两套卡池的来源与派生诊断（状态页 / 测试） */
  cardSetsStatus(): CardSetsStatus {
    return {
      standard: {
        source: this.standardSetsState.source,
        sets: [...this.standardSets()].sort(),
        ...(this.standardSetsState.matched !== undefined
          ? { matched: this.standardSetsState.matched }
          : {}),
        ...(this.standardSetsState.lastError
          ? { lastError: this.standardSetsState.lastError }
          : {}),
        failures: this.standardSetsState.failures,
      },
      arena: {
        source: this.arenaSetsState.source,
        sets: [...this.arenaSets()].sort(),
        ...(this.arenaSetsState.matched !== undefined
          ? { matched: this.arenaSetsState.matched }
          : {}),
        ...(this.arenaSetsState.lastError ? { lastError: this.arenaSetsState.lastError } : {}),
        failures: this.arenaSetsState.failures,
      },
    };
  }

  private cardSetsPath(): string {
    return path.join(this.cacheDir, 'card-sets-v1.json');
  }

  /** 离线启动：直接吃上次派生的结果，不必等网络（缺失 / 损坏就继续用常量）。 */
  private loadCardSetsCache(): void {
    let text: string;
    try {
      text = fs.readFileSync(this.cardSetsPath(), 'utf8');
    } catch {
      return;
    }
    const cache = decodeCardSetsCache(text);
    if (!cache) return;
    this.cardSetsBuild = cache.build;
    if (cache.standard) {
      this.derivedStandard = new Set(cache.standard);
      this.standardSetsState.source = 'cache';
    }
    if (cache.arena) {
      this.derivedArena = new Set(cache.arena);
      this.arenaSetsState.source = 'cache';
    }
  }

  private saveCardSetsCache(): void {
    try {
      writeJsonAtomic(this.cardSetsPath(), {
        v: CARD_SETS_CACHE_VERSION,
        ...(this.build !== undefined ? { build: this.build } : {}),
        ...(this.derivedStandard ? { standard: [...this.derivedStandard].sort() } : {}),
        ...(this.derivedArena ? { arena: [...this.derivedArena].sort() } : {}),
      });
      this.cardSetsBuild = this.build;
    } catch (err) {
      // 派生结果已在内存生效；写盘失败只影响下次离线启动，不该让整次刷新失败
      console.warn(
        '[cards] card sets cache persist failed',
        err instanceof Error ? err.message : err,
      );
    }
  }

  /**
   * 用已抓取的 Firestone 竞技场发现池反推本赛季系列（不额外走网络）。
   * 命中太少或系列数离谱一律不采信，保留常量并计 diag。返回是否改变了生效集合。
   */
  applyArenaDiscoverPool(cardIds: readonly string[]): boolean {
    const result = deriveSetsFrom(
      cardIds,
      (id) => this.getByAlias(id)?.set || undefined,
      ARENA_SETS_MIN_MATCHED,
    );
    if (!result.ok) {
      this.arenaSetsState.failures++;
      this.arenaSetsState.lastError = result.reason;
      this.arenaSetsState.matched = result.matched;
      return false;
    }
    const next = new Set(result.sets);
    const changed = !sameStringSet(this.derivedArena, next);
    this.derivedArena = next;
    this.arenaSetsState.source = 'derived';
    this.arenaSetsState.matched = result.matched;
    this.arenaSetsState.lastError = undefined;
    if (changed) {
      this.genPoolCache.clear();
      this.secretPool.clear();
    }
    this.saveCardSetsCache();
    return changed;
  }

  /**
   * 从官网卡牌库 `?set=standard` 派生当前标准系列（轮换当天即生效，不必等仓库改常量）。
   * build 未变且已有派生结果时直接跳过——一次轮换只值得拉一遍。
   */
  async refreshStandardSets(opts?: { signal?: AbortSignal; force?: boolean }): Promise<boolean> {
    if (this.count === 0) return false;
    if (
      !opts?.force &&
      this.derivedStandard &&
      this.build !== undefined &&
      this.cardSetsBuild === this.build
    ) {
      return false;
    }
    let dbfIds: number[];
    try {
      dbfIds = await this.fetchOfficialStandardDbfIds(opts?.signal);
    } catch (err) {
      this.standardSetsState.failures++;
      this.standardSetsState.lastError = err instanceof Error ? err.message : String(err);
      return false;
    }
    const result = deriveSetsFrom(
      dbfIds,
      (id) => this.getByDbf(id)?.set || undefined,
      STANDARD_SETS_MIN_MATCHED,
    );
    if (!result.ok) {
      this.standardSetsState.failures++;
      this.standardSetsState.lastError = result.reason;
      this.standardSetsState.matched = result.matched;
      return false;
    }
    const next = new Set(result.sets);
    const changed = !sameStringSet(this.derivedStandard, next);
    this.derivedStandard = next;
    this.standardSetsState.source = 'derived';
    this.standardSetsState.matched = result.matched;
    this.standardSetsState.lastError = undefined;
    if (changed) {
      this.genPoolCache.clear();
      this.secretPool.clear();
    }
    this.saveCardSetsCache();
    if (changed) this.onChange?.();
    return changed;
  }

  private async fetchOfficialStandardDbfIds(signal?: AbortSignal): Promise<number[]> {
    const ids: number[] = [];
    let pageCount = 1;
    for (let page = 1; page <= pageCount; page++) {
      const json = await fetchJsonLimited(officialStandardPageUrl(page), {
        maxBytes: OFFICIAL_STANDARD_MAX_BYTES,
        timeoutMs: this.fetchTimeoutMs,
        userAgent: HEARTHMATE_USER_AGENT,
        maxAttempts: 2,
        retryBaseDelayMs: this.downloadRetryBaseDelayMs,
        ...(signal ? { signal } : {}),
      });
      const parsed = parseOfficialCardsPage(json);
      if (!parsed) throw new Error('unexpected official cards payload');
      ids.push(...parsed.dbfIds);
      pageCount = parsed.pageCount;
    }
    return ids;
  }

  /** 卡牌库加载后的 ARENA_SETS 过期哨兵结论（供协调层挂状态/徽标） */
  arenaSetsStatus(): ArenaSetsSentinelResult {
    return {
      degraded: this.arenaSentinel.degraded,
      suspectSets: { ...this.arenaSentinel.suspectSets },
    };
  }

  /**
   * 构建期一次建好 token 前缀反向索引（P2-21a），替代 relatedGroupsOf 悬停高频路径上的
   * 全表扫描。键为 id 中每个小写 't' 之前的前缀：`EDR_100t8` 产生键 `EDR_100`（还有其
   * id 中其余 't' 位置的键），查询 `EDR_100` 即得所有 `EDR_100t*` 衍生物，与逐卡
   * startsWith 判定行为等价；魔法效果在构建期即排除（查询路径本就跳过）。
   */
  private buildTokenIndex(): void {
    this.tokenByBase.clear();
    // 同一张卡在各 't' 位置得到的前缀长度互异、剥前缀后的键也不可能与自身前缀相同，
    // 因此天然无重复，不再做 arr.includes 的 O(n) 去重（D-31）。
    const add = (key: string, c: CardData) => {
      if (!key) return;
      const arr = this.tokenByBase.get(key);
      if (arr) arr.push(c);
      else this.tokenByBase.set(key, [c]);
    };
    for (const c of this.byId.values()) {
      if (c.type === 'ENCHANTMENT') continue;
      for (let i = 0; i < c.id.length; i++) {
        if (c.id.charCodeAt(i) !== 116 /* 't' */) continue;
        // 只有 't' 之后是短小写/数字尾巴才是 token 命名（D-31：Story_ / TB_BaconShop 里的 t 不建键）
        if (!TOKEN_SUFFIX_RE.test(c.id.slice(i + 1))) continue;
        const base = c.id.slice(0, i);
        add(base, c);
        const stripped = stripSetPrefix(base);
        if (stripped !== base) add(stripped, c);
      }
    }
  }

  private searchIndex: SearchEntry[] = [];

  /** 组卡器搜索索引（D-20）：只含可收藏卡，字段小写/大写化一次，避免每次按键全表三次字符串分配 */
  private buildSearchIndex(): void {
    this.searchIndex = [];
    for (const c of this.byId.values()) {
      if (!c.collectible || !c.dbfId) continue;
      const rarityUpper = (c.rarity ?? '').toUpperCase();
      this.searchIndex.push({
        card: c,
        nameLower: c.name.toLowerCase(),
        idLower: c.id.toLowerCase(),
        typeUpper: (c.type ?? '').toUpperCase(),
        classUpper: (c.cardClass ?? '').toUpperCase(),
        classesUpper: (c.classes ?? []).map((x) => x.toUpperCase()),
        rarityBucket: rarityUpper === 'FREE' ? 'COMMON' : rarityUpper,
      });
    }
  }

  get(cardId: string): CardData | undefined {
    return this.byId.get(cardId);
  }

  /** 精确 id 优先，再试剥 CORE_/VAN_ 与复刻前缀，避免解包键与对局 id 错位。 */
  getByAlias(cardId: string): CardData | undefined {
    if (!cardId) return undefined;
    for (const key of cardIdLookupKeys(cardId)) {
      const c = this.byId.get(key);
      if (c) return c;
    }
    return undefined;
  }

  getByDbf(dbfId: number): CardData | undefined {
    return this.byDbf.get(dbfId);
  }

  /**
   * Firestone AllCardsService.getRootCardId：
   * counterpartCards[0] ?? deckDuplicateDbfId ?? dbfId → 该 dbf 的 cardId。
   */
  getRootCardId(cardId: string): string {
    const card = this.get(cardId);
    if (!card) return cardId;
    const dbf = card.counterpartDbfId ?? card.deckDuplicateDbfId ?? card.dbfId;
    return this.getByDbf(dbf)?.id ?? cardId;
  }

  nameOf(cardId: string): string {
    return this.getByAlias(cardId)?.name ?? cardId;
  }

  /** 可收藏卡按名称/id 子串搜索，最多 30 条 */
  searchCollectible(
    query: string,
    limit = 30,
    filter?: { cardClass?: string; rarity?: string; type?: string; cost?: string },
  ): CardData[] {
    const q = query.trim().toLowerCase();
    const klass = (filter?.cardClass ?? '').toUpperCase();
    const rarity = (filter?.rarity ?? '').toUpperCase();
    const type = (filter?.type ?? '').toUpperCase();
    const cost = filter?.cost ?? '';
    if (q.length < 2 && !klass) return [];
    const out: CardData[] = [];
    for (const e of this.searchIndex) {
      const c = e.card;
      if (
        (e.typeUpper === 'HERO' || e.typeUpper === 'HERO_POWER' || e.typeUpper === 'ENCHANTMENT') &&
        e.idLower !== q
      ) {
        continue;
      }
      if (klass) {
        if (e.classesUpper.length > 0) {
          if (!e.classesUpper.includes(klass)) continue;
        } else if (e.classUpper !== klass && e.classUpper !== 'NEUTRAL') {
          continue;
        }
      }
      if (rarity && e.rarityBucket !== rarity) continue;
      if (type && e.typeUpper !== type) continue;
      if (cost === '7+') {
        if (c.cost < 7) continue;
      } else if (cost && c.cost !== Number(cost)) continue;
      if (q.length >= 2 && !e.nameLower.includes(q) && !e.idLower.includes(q)) continue;
      out.push(c);
    }
    return out.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name)).slice(0, limit);
  }

  classOf(cardId: string): string | undefined {
    return this.getByAlias(cardId)?.cardClass;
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
      arr.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));
    }
    this.bgMinionsCache = buckets;
    return buckets;
  }

  /** 某职业当前所有可收藏奥秘（奥秘助手候选池），按卡名去重；标准模式排除已退环境系列 */
  secretsOfClass(klass: string, format: CardPoolFormat = 'wild'): CardData[] {
    const cacheKey = `${klass}|${format}`;
    const cached = this.secretPool.get(cacheKey);
    if (cached) return cached;
    if (format === 'none') return [];
    const byName = new Map<string, CardData>();
    for (const c of this.byId.values()) {
      if (
        !c.collectible ||
        c.type !== 'SPELL' ||
        c.cardClass !== klass ||
        !c.mechanics?.includes('SECRET')
      )
        continue;
      if (c.set === 'VANILLA') continue; // 经典模式专用系列
      // 标准模式只收白名单系列；set 缺失（HSJSON 可收藏卡必有 set，缺失即异常）也排除
      if (format === 'standard' && !this.isStandardSet(c.set)) continue;
      if (format === 'arena' && !this.isArenaSet(c.set)) continue;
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
    const out = [...byName.values()].sort(
      (a, b) => a.cost - b.cost || compareCardName(a.name, b.name),
    );
    boundedSet(this.secretPool, cacheKey, out, POOL_CACHE_MAX);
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
      if (format === 'standard' && !this.isStandardSet(c.set)) continue;
      if (format === 'arena' && !this.isArenaSet(c.set)) continue;
      if (!cardMatchesGenPool(c, filter, klass)) continue;
      const prev = byName.get(c.name);
      if (!prev) {
        byName.set(c.name, c);
        continue;
      }
      if (c.set === 'CORE' && prev.set !== 'CORE') byName.set(c.name, c);
    }
    const out = [...byName.values()].sort(
      (a, b) => a.cost - b.cost || compareCardName(a.name, b.name),
    );
    boundedSet(this.genPoolCache, cacheKey, out, POOL_CACHE_MAX);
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

  /**
   * 合并本机 Firestone 解包的 RELATED_CARDS / DARK_GIFTS。
   * 不替代官网 childIds；悬停与可能牌池在 relatedGroupsOf 里并集。
   */
  loadFirestonePack(pack: FirestonePack | null | undefined): void {
    const data = pack && Object.keys(pack.related).length > 0 ? pack : emptyFirestonePack();
    this.firestoneRelated.clear();
    this.firestoneParents.clear();
    this.darkGifts.clear();
    this.firestoneGroups = { ...data.groups };
    this.firestoneVersion = data.version !== '0' ? data.version : undefined;
    this.firestoneRelatedCount = 0;
    for (const [src, ids] of Object.entries(data.related)) {
      if (!ids.length) continue;
      this.firestoneRelatedCount++;
      for (const key of cardIdLookupKeys(src)) {
        if (!this.firestoneRelated.has(key)) this.firestoneRelated.set(key, ids);
      }
      for (const id of ids) {
        for (const childKey of cardIdLookupKeys(id)) {
          const parents = this.firestoneParents.get(childKey);
          if (parents) {
            if (!parents.includes(src)) parents.push(src);
          } else {
            this.firestoneParents.set(childKey, [src]);
          }
        }
      }
    }
    for (const id of data.groups.DARK_GIFTS ?? []) {
      for (const key of cardIdLookupKeys(id)) this.darkGifts.add(key);
    }
  }

  firestoneRelatedIds(cardId: string): string[] {
    if (!cardId) return [];
    for (const key of cardIdLookupKeys(cardId)) {
      const ids = this.firestoneRelated.get(key);
      if (ids?.length) return ids;
    }
    return [];
  }

  isDarkGift(cardId: string | undefined): boolean {
    if (!cardId) return false;
    return cardIdLookupKeys(cardId).some((key) => this.darkGifts.has(key));
  }

  specialPoolKey(ids: readonly string[]): SpecialHandPool | undefined {
    return specialPoolKeyOf(ids, this.firestoneGroups);
  }

  poolLooksLikeDarkGifts(ids: readonly string[]): boolean {
    if (this.darkGifts.size === 0) return false;
    return darkGiftPoolHit(ids, (id) => this.isDarkGift(id));
  }

  /** 最近一次 refreshRelated 失败的结构化信息（页码/尝试次数）；成功后清空 */
  lastRelatedError?: { message: string; page?: number; attempts?: number };

  /**
   * refreshRelated 的 single-flight（P2-10，与 load() 的 inflight 复用同一手法）：
   * 同一 saveTo 在途时连点「刷新卡牌数据」复用同一 promise，不再各自发起 40 页串行全量爬取；
   * 结束（成功或失败）即清空，允许重试。
   */
  private relatedInflight: { saveTo: string; promise: Promise<boolean> } | null = null;

  /** 在途的衍生卡刷新任务（测试与状态页可读；无在途为 false） */
  get relatedRefreshInFlight(): boolean {
    return this.relatedInflight !== null;
  }

  /** 当前生效的衍生关系条目数（母卡 + 衍生卡）；劣化闸门与诊断用 */
  get relatedEntryCount(): number {
    return relatedDataEntryCount(this.related);
  }

  /**
   * 从官网卡牌库 API 重新抓取衍生关系并缓存；抓取失败保留旧数据并记录 lastRelatedError。
   * 抓取成功即切换内存（D-03），落盘只是 best-effort：写失败记 relatedPersistError，仍返回 true。
   * 同一 saveTo 的并发调用复用在途 promise（P2-10）。
   */
  refreshRelated(saveTo: string): Promise<boolean> {
    const existing = this.relatedInflight;
    // 非 async：在途时必须原样返回同一个 promise 对象（async 包装会每次新建一层）
    if (existing && existing.saveTo === saveTo) return existing.promise;
    const entry: { saveTo: string; promise: Promise<boolean> } = {
      saveTo,
      promise: undefined as unknown as Promise<boolean>,
    };
    entry.promise = this.refreshRelatedUnshared(saveTo).finally(() => {
      // 失败后必须放行重试：无论 resolve/reject 都清空在途标记
      if (this.relatedInflight === entry) this.relatedInflight = null;
    });
    this.relatedInflight = entry;
    return entry.promise;
  }

  private async refreshRelatedUnshared(saveTo: string): Promise<boolean> {
    try {
      // 上游自报的总页数：只用于诊断文案（截断时通常是 1），闸门本身按条目数判（见 snapshotRegression）
      let reportedPageCount: number | undefined;
      const data = await fetchRelatedFromBlizzard((_page, pageCount) => {
        reportedPageCount ??= pageCount;
      });
      // P2-6：非空不等于可用。上游截断分页时抓取会「正常结束」但只有几十条，
      // 直接覆盖内存 + 写盘会让这份残缺快照凭 mtime 永久压过内置好快照（loadRelated 按 mtime 择优）。
      const regression = snapshotRegression(
        'related cards',
        relatedDataEntryCount(data),
        relatedDataEntryCount(this.related),
      );
      if (regression) {
        this.lastRelatedError = {
          message: `${regression} (api pageCount=${reportedPageCount ?? '?'})`,
        };
        console.warn('[cards]', this.lastRelatedError.message);
        return false;
      }
      this.related = data;
      this.buildRelatedReverse();
      this.lastRelatedError = undefined;
      try {
        writeJsonAtomic(saveTo, data);
        this.relatedPersistError = undefined;
      } catch (writeErr) {
        this.relatedPersistError = writeErr instanceof Error ? writeErr.message : String(writeErr);
        console.warn('[cards] related cache persist failed', this.relatedPersistError);
      }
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
   *   2. 本机 Firestone RELATED_CARDS_DATA（礼品 / 发现池 / 具名衍生物组）
   *   3. entourage 字段（HearthstoneJSON，历史数据）
   *   4. 炉石 token 命名约定（衍生物 id 以 `<母卡id>t` 开头，如 EDR_100 → EDR_100t8）
   */
  /** 母卡上限：浮窗最多列 8 张「哪些卡会产生这张牌」，再多也看不完 */
  private static readonly RELATED_PARENTS_MAX = 8;

  /**
   * 母卡集合：官方 parentId / childIds 反向索引 + Firestone 反向 related。
   * 按卡名去重（同名多版本只留先到的一张），满 8 张即停。
   */
  private relatedParentsOf(cardId: string, base: CardData | undefined): Map<string, CardData> {
    const parentsByName = new Map<string, CardData>();
    const max = CardsDb.RELATED_PARENTS_MAX;
    const take = (c: CardData | undefined): boolean => {
      if (c && c.id !== cardId && c.type !== 'ENCHANTMENT' && !parentsByName.has(c.name)) {
        parentsByName.set(c.name, c);
      }
      return parentsByName.size >= max;
    };
    if (base?.dbfId) {
      const parentDbfs: number[] = [];
      const direct = this.related.parents[String(base.dbfId)];
      if (direct) parentDbfs.push(direct);
      parentDbfs.push(...(this.relatedReverse.get(base.dbfId) ?? []));
      for (const dbf of parentDbfs) {
        if (take(this.byDbf.get(dbf))) break;
      }
    }
    // Firestone 反向：这张牌被哪些母卡标成 related（含 CORE_/VAN_ 互查）
    const seen = new Set<string>();
    for (const key of cardIdLookupKeys(cardId)) {
      for (const parentId of this.firestoneParents.get(key) ?? []) seen.add(parentId);
    }
    for (const parentId of seen) {
      if (take(this.getByAlias(parentId))) break;
    }
    return parentsByName;
  }

  /**
   * 衍生物集合：官方 childIds + Firestone RELATED_CARDS_DATA + entourage +
   * token 命名约定兜底（查构建期反向索引 tokenByBase，不全表扫描）。
   */
  private relatedTokensOf(cardId: string, base: CardData | undefined): Map<string, CardData> {
    const out = new Map<string, CardData>();
    const add = (
      c: CardData | undefined,
      opts?: { keepSelf?: boolean; keepEnchantment?: boolean },
    ): void => {
      if (!c) return;
      if (!opts?.keepSelf && c.id === cardId) return;
      if (!opts?.keepEnchantment && c.type === 'ENCHANTMENT') return;
      out.set(c.id, c);
    };
    if (base?.dbfId) {
      for (const dbf of this.related.children[String(base.dbfId)] ?? []) add(this.byDbf.get(dbf));
    }
    // Firestone RELATED_CARDS_DATA（礼品 / 发现池 / 具名 token 组）
    for (const id of this.firestoneRelatedIds(cardId)) add(this.getByAlias(id));
    // entourage（历史数据）：既不过滤魔法效果也不排除自身，保持既有口径
    for (const eid of base?.entourage ?? []) {
      add(this.getByAlias(eid), { keepSelf: true, keepEnchantment: true });
    }
    // token 命名约定兜底：索引在构建期已排除魔法效果，这里只需跳过自身
    const stripped = stripSetPrefix(cardId);
    for (const key of stripped === cardId ? [cardId] : [cardId, stripped]) {
      for (const c of this.tokenByBase.get(key) ?? []) add(c, { keepEnchantment: true });
    }
    return out;
  }

  relatedGroupsOf(cardId: string): { parents: CardData[]; tokens: CardData[] } {
    const base = this.getByAlias(cardId);
    const parentsByName = this.relatedParentsOf(cardId, base);
    const out = this.relatedTokensOf(cardId, base);
    const byCostThenName = (a: CardData, b: CardData): number =>
      a.cost - b.cost || compareCardName(a.name, b.name);
    const parents = [...parentsByName.values()].sort(byCostThenName);
    const parentIds = new Set(parents.map((c) => c.id));
    const tokens = [...out.values()].filter((c) => !parentIds.has(c.id)).sort(byCostThenName);
    return { parents, tokens };
  }
}
