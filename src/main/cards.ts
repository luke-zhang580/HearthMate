import * as fs from 'node:fs';
import * as path from 'node:path';
import { normalizeSecretId, SECRET_TRIGGERS } from './hs/secrets';
import { emptyRelatedData, fetchRelatedFromBlizzard, RelatedData } from './relatedData';

export interface CardData {
  id: string;
  dbfId: number;
  name: string;
  cost: number;
  type?: string;
  rarity?: string;
  cardClass?: string;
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
  /** 是否当前随从池成员（HearthstoneJSON isBattlegroundsPoolMinion） */
  bgPool?: boolean;
}

export type CardsDbStatus = 'idle' | 'downloading' | 'ready' | 'error';

/**
 * 已退环境、仅狂野可用的系列代码（黑名单）。
 * 随退环境轮换更新此表；未知新系列默认视为标准。
 */
export const WILD_ONLY_SETS: Set<string> = new Set([
  'EXPERT1',
  'NAXX',
  'GVG',
  'TGT',
  'OG',
  'KARA',
  'GANGS',
  'UNGORO',
  'ICECROWN',
  'LOOTAPALOOZA',
  'GILNEAS',
  'BOOMSDAY',
  'TROLL',
  'DALARAN',
  'ULDUM',
  'DRAGONS',
  'BLACK_TEMPLE',
  'SCHOLOMANCE',
  'DARKMOON_FAIRE',
  'THE_BARRENS',
  'STORMWIND',
  'ALTERAC_VALLEY',
  'THE_SUNKEN_CITY',
  'REVENDRETH',
  'RETURN_OF_THE_LICH_KING',
  'BATTLE_OF_THE_BANDS',
  'TITANS',
  'WILD_WEST',
]);

/** 卡牌数据库：来自 HearthstoneJSON（https://hearthstonejson.com），按语言缓存到本地 */
export class CardsDb {
  private byId = new Map<string, CardData>();
  private byDbf = new Map<number, CardData>();
  status: CardsDbStatus = 'idle';
  locale = 'zhCN';
  count = 0;
  error?: string;
  onChange?: () => void;

  constructor(private cacheDir: string) {}

  static localeOf(lang: string): string {
    return lang.toLowerCase().startsWith('zh') ? 'zhCN' : 'enUS';
  }

  private cachePath(locale: string): string {
    // v5：在 v4（techLevel/races/bgPool）基础上增加死亡骑士 runeCost
    return path.join(this.cacheDir, `cards-${locale}-v5.json`);
  }

  hasCache(locale: string): boolean {
    return fs.existsSync(this.cachePath(locale));
  }

  /** 优先读本地缓存；无缓存或强制刷新时从 HearthstoneJSON 下载 */
  async load(locale: string, forceDownload = false): Promise<void> {
    this.locale = locale;
    const cache = this.cachePath(locale);
    try {
      let raw: CardData[];
      if (!forceDownload && fs.existsSync(cache)) {
        this.status = 'downloading';
        this.onChange?.();
        raw = JSON.parse(fs.readFileSync(cache, 'utf8'));
      } else {
        this.status = 'downloading';
        this.onChange?.();
        const url = `https://api.hearthstonejson.com/v1/latest/${locale}/cards.json`;
        const res = await fetch(url);
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        const json = (await res.json()) as Record<string, unknown>[];
        raw = json.map((c) => {
          const racesRaw = c.races as string[] | undefined;
          const raceSingle = c.race as string | undefined;
          const races =
            racesRaw && racesRaw.length > 0 ? racesRaw : raceSingle ? [raceSingle] : undefined;
          const mapped: CardData = {
            id: String(c.id),
            dbfId: Number(c.dbfId ?? 0),
            name: String(c.name ?? c.id),
            cost: Number(c.cost ?? 0),
            type: c.type as string | undefined,
            rarity: c.rarity as string | undefined,
            cardClass: c.cardClass as string | undefined,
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
          return mapped;
        });
        fs.mkdirSync(this.cacheDir, { recursive: true });
        fs.writeFileSync(cache, JSON.stringify(raw));
      }
      this.index(raw);
      this.status = 'ready';
      this.error = undefined;
    } catch (e) {
      // 下载失败但有旧缓存时仍然可用
      if (fs.existsSync(cache) && this.count === 0) {
        try {
          this.index(JSON.parse(fs.readFileSync(cache, 'utf8')));
          this.status = 'ready';
          this.onChange?.();
          return;
        } catch {
          /* fallthrough */
        }
      }
      this.status = this.count > 0 ? 'ready' : 'error';
      this.error = e instanceof Error ? e.message : String(e);
    }
    this.onChange?.();
  }

  /** 测试/离线场景：不经网络与缓存，直接注入卡牌数据 */
  loadFromArray(raw: CardData[]): void {
    this.index(raw);
    this.status = 'ready';
    this.onChange?.();
  }

  private index(raw: CardData[]): void {
    this.byId.clear();
    this.byDbf.clear();
    this.secretPool.clear();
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
  secretsOfClass(klass: string, format?: 'standard' | 'wild'): CardData[] {
    const cacheKey = `${klass}|${format ?? 'wild'}`;
    const cached = this.secretPool.get(cacheKey);
    if (cached) return cached;
    const byName = new Map<string, CardData>();
    for (const c of this.byId.values()) {
      if (!c.collectible || c.type !== 'SPELL' || c.cardClass !== klass || !c.mechanics?.includes('SECRET')) continue;
      if (c.set === 'VANILLA') continue; // 经典模式专用系列
      if (format === 'standard' && c.set && WILD_ONLY_SETS.has(c.set)) continue;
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

  /** 按优先级加载衍生关系数据（用户目录的最新版 > 应用内置快照） */
  loadRelated(files: string[]): void {
    for (const f of files) {
      try {
        if (fs.existsSync(f)) {
          this.related = JSON.parse(fs.readFileSync(f, 'utf8'));
          this.buildRelatedReverse();
          return;
        }
      } catch {
        /* 尝试下一个 */
      }
    }
  }

  /** 从官网卡牌库 API 重新抓取衍生关系并缓存；失败时保留旧数据 */
  async refreshRelated(saveTo: string): Promise<boolean> {
    try {
      const data = await fetchRelatedFromBlizzard();
      if (Object.keys(data.children).length === 0) return false;
      this.related = data;
      this.buildRelatedReverse();
      fs.mkdirSync(path.dirname(saveTo), { recursive: true });
      fs.writeFileSync(saveTo, JSON.stringify(data));
      return true;
    } catch {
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
    const stripped = cardId.replace(/^CORE_/, '');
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

  /** relatedGroupsOf 的扁平形式（母卡排在最前） */
  relatedOf(cardId: string): CardData[] {
    const { parents, tokens } = this.relatedGroupsOf(cardId);
    return [...parents, ...tokens];
  }
}
