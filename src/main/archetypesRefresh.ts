/**
 * archetypes.json 半自动刷新（D6）的纯逻辑层。
 *
 * 原则：云端数据只产**草稿与对账报告**，绝不直接覆盖人工策展的 data/archetypes.json——
 * 权重、excludeCards、中文名、注释都是人工判断，自动生成会把它们冲掉。
 * 工具壳见 tools/refreshArchetypes.ts；数据源与 cloudStats 同一套 Firestone 公开端点。
 */
import { winrateScaleOf, type ConstructedCardDataRow } from './cloudParse';

interface CloudArchetypeRow {
  id: number;
  name: string;
  totalGames: number;
  /** 0–100；缺失时 undefined */
  winrate?: number;
}

/** 概览里带数值 id 且有对局量的原型，按 totalGames 降序。 */
export function parseOverviewArchetypes(json: unknown): CloudArchetypeRow[] {
  if (!json || typeof json !== 'object') return [];
  const list = (json as { archetypeStats?: unknown }).archetypeStats;
  if (!Array.isArray(list)) return [];
  const rows: { id: number; name: string; totalGames: number; wrRaw?: number }[] = [];
  for (const a of list) {
    if (!a || typeof a !== 'object') continue;
    const row = a as { id?: unknown; name?: unknown; totalGames?: unknown; winrate?: unknown };
    if (typeof row.id !== 'number' || !Number.isFinite(row.id)) continue;
    const totalGames =
      typeof row.totalGames === 'number' && Number.isFinite(row.totalGames) ? row.totalGames : 0;
    if (totalGames <= 0) continue;
    const name = typeof row.name === 'string' && row.name ? row.name : String(row.id);
    const wrRaw =
      typeof row.winrate === 'number' && Number.isFinite(row.winrate) ? row.winrate : undefined;
    rows.push({ id: row.id, name, totalGames, wrRaw });
  }
  // 单位按整份 payload 判定（D-14），不再逐行 `<= 1` 启发式
  const scale = winrateScaleOf(rows.map((r) => r.wrRaw));
  const out: CloudArchetypeRow[] = rows.map((r) => ({
    id: r.id,
    name: r.name,
    totalGames: r.totalGames,
    winrate: r.wrRaw === undefined ? undefined : scale(r.wrRaw),
  }));
  return out.sort((a, b) => b.totalGames - a.totalGames);
}

interface CoreCardCandidate {
  id: string;
  /** 平均每局携带份数（inStartingDeck / totalGames，双份卡上限约 2） */
  perGame: number;
}

/**
 * 从原型明细 cardsData 选核心卡候选：按平均携带份数降序，只留 ≥minPerGame
 * 且通过 cardExists 校验的 id（«宁缺毋滥，勿编造»——未知 id 一律丢弃）。
 */
export function coreCardCandidates(
  rows: readonly ConstructedCardDataRow[],
  totalGames: number,
  cardExists: (id: string) => boolean,
  opts: { limit?: number; minPerGame?: number } = {},
): CoreCardCandidate[] {
  if (!Array.isArray(rows) || totalGames <= 0) return [];
  const limit = opts.limit ?? 8;
  const minPerGame = opts.minPerGame ?? 0.5;
  const seen = new Map<string, number>();
  for (const r of rows) {
    if (!r?.cardId || typeof r.cardId !== 'string') continue;
    const n =
      typeof r.inStartingDeck === 'number' && Number.isFinite(r.inStartingDeck)
        ? r.inStartingDeck
        : 0;
    if (n <= 0) continue;
    seen.set(r.cardId, (seen.get(r.cardId) ?? 0) + n);
  }
  const out: CoreCardCandidate[] = [];
  for (const [id, n] of seen) {
    const perGame = n / totalGames;
    if (perGame < minPerGame) continue;
    if (!cardExists(id)) continue;
    out.push({ id, perGame: Math.round(perGame * 100) / 100 });
  }
  return out
    .sort((a, b) => b.perGame - a.perGame || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
    .slice(0, limit);
}

/** 核心卡多数职业（忽略 NEUTRAL/未知）；并列或全中立返回 null，交人工判定。 */
export function majorityClass(
  cardIds: readonly string[],
  classOf: (id: string) => string | undefined,
): string | null {
  const votes = new Map<string, number>();
  for (const id of cardIds) {
    const k = classOf(id);
    if (!k || k === 'NEUTRAL') continue;
    votes.set(k, (votes.get(k) ?? 0) + 1);
  }
  let best: string | null = null;
  let bestN = 0;
  let tie = false;
  for (const [k, n] of votes) {
    if (n > bestN) {
      best = k;
      bestN = n;
      tie = false;
    } else if (n === bestN) tie = true;
  }
  return tie ? null : best;
}

/** 原型名归一化（比对本地 en 名与云端名用）：小写、去非字母数字。 */
export function normalizeArchetypeName(name: string): string {
  return name.toLowerCase().replace(/[^a-z0-9]+/g, '');
}

/**
 * 比对用规范名：在归一化之上做常见缩写展开与噪声词剔除
 * （dh→demonhunter、dk→deathknight、词尾 lock→warlock、xl 前缀去掉）。
 * 展开表宁少勿滥——错误合并比漏配更糟，漏配还有 cloudId 与核心卡重叠兜底。
 */
export function canonicalArchetypeName(name: string): string {
  const raw = name
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter((t) => t.length > 0 && t !== 'xl');
  // 相邻词合并成职业单 token（death knight / demon hunter 两种写法归一）
  const tokens: string[] = [];
  for (const t of raw) {
    const prev = tokens[tokens.length - 1];
    if ((prev === 'death' && t === 'knight') || (prev === 'demon' && t === 'hunter')) {
      tokens[tokens.length - 1] = prev + t;
    } else tokens.push(t);
  }
  const out: string[] = [];
  for (const t of tokens) {
    if (t === 'dh') out.push('demonhunter');
    else if (t === 'dk') out.push('deathknight');
    else if (t !== 'warlock' && t.length > 4 && t.endsWith('lock'))
      out.push(t.slice(0, -4), 'warlock');
    else out.push(t);
  }
  return out.sort().join('');
}

interface LocalArchetypeLite {
  id: string;
  klass?: string;
  nameEn?: string;
  coreCards: string[];
  /** 云端原型 id（人工从草稿的 cloud.archetypeId 合并入正式文件后可稳定对账） */
  cloudId?: number;
  /** 与本地同一原型合并展示的云端变体 id；避免刷新报告把已覆盖变体误报为新增。 */
  cloudIds?: number[];
}

/** 从 data/archetypes.json 的 JSON 值提取对账所需字段（结构错误的条目跳过）。 */
export function localArchetypesLite(json: unknown): LocalArchetypeLite[] {
  if (!json || typeof json !== 'object') return [];
  const list = (json as { archetypes?: unknown }).archetypes;
  if (!Array.isArray(list)) return [];
  const out: LocalArchetypeLite[] = [];
  for (const a of list) {
    if (!a || typeof a !== 'object') continue;
    const row = a as {
      id?: unknown;
      klass?: unknown;
      name?: { en?: unknown };
      coreCards?: unknown;
    };
    if (typeof row.id !== 'string' || !row.id) continue;
    const cores: string[] = [];
    if (Array.isArray(row.coreCards)) {
      for (const c of row.coreCards) {
        if (typeof c === 'string') cores.push(c);
        else if (c && typeof c === 'object' && typeof (c as { id?: unknown }).id === 'string')
          cores.push((c as { id: string }).id);
      }
    }
    const cloudIdRaw = (a as { cloudId?: unknown }).cloudId;
    const cloudIdsRaw = (a as { cloudIds?: unknown }).cloudIds;
    const cloudIds = Array.isArray(cloudIdsRaw)
      ? [
          ...new Set(
            cloudIdsRaw.filter(
              (id): id is number => typeof id === 'number' && Number.isSafeInteger(id) && id > 0,
            ),
          ),
        ]
      : [];
    out.push({
      id: row.id,
      klass: typeof row.klass === 'string' ? row.klass : undefined,
      nameEn: typeof row.name?.en === 'string' ? row.name.en : undefined,
      coreCards: cores,
      ...(typeof cloudIdRaw === 'number' && Number.isFinite(cloudIdRaw)
        ? { cloudId: cloudIdRaw }
        : {}),
      ...(cloudIds.length ? { cloudIds } : {}),
    });
  }
  return out;
}

interface ArchetypeDiffReport {
  /** 本地条目在云端 top 中找不到同名者——环境版本可能已翻篇 */
  likelyStale: { id: string; nameEn?: string }[];
  /** 云端 top 中本地没有的原型——候选新增 */
  missingLocally: { cloudId: number; name: string; totalGames: number }[];
  /** 本地 coreCards 里 HSJSON 查不到的 id——多半是笔误或已轮换 */
  unknownCoreCards: { archetypeId: string; cardId: string }[];
}

/**
 * 三级匹配：cloudId 精确 → 规范名（含缩写展开）→ 核心卡重叠（≥3 张）。
 * 名字启发式有已知局限（云端 slug 与人写 en 名口径不同），报告只作人工核对线索。
 */
export function diffArchetypes(
  local: readonly LocalArchetypeLite[],
  cloudTop: readonly CloudArchetypeRow[],
  cardExists: (id: string) => boolean,
  cloudCoreIds?: ReadonlyMap<number, readonly string[]>,
): ArchetypeDiffReport {
  const cloudById = new Map(cloudTop.map((c) => [c.id, c]));
  // 规范名碰撞时保留样本量更大的一个（cloudTop 已按 totalGames 降序），不静默覆盖
  const cloudByName = new Map<string, CloudArchetypeRow>();
  for (const c of cloudTop) {
    const key = canonicalArchetypeName(c.name);
    if (!cloudByName.has(key)) cloudByName.set(key, c);
  }
  // 重叠兜底取「最大重叠」且要求与次优拉开 ≥2 张差距——同职业两套牌共享
  // 三张泛用卡时宁可漏配也不错并（错误合并比漏配更糟）
  const overlapMatch = (l: LocalArchetypeLite): CloudArchetypeRow | undefined => {
    if (!cloudCoreIds || l.coreCards.length === 0) return undefined;
    let best: CloudArchetypeRow | undefined;
    let bestN = 0;
    let secondN = 0;
    for (const c of cloudTop) {
      const ids = cloudCoreIds.get(c.id);
      if (!ids || ids.length === 0) continue;
      const set = new Set(ids);
      let n = 0;
      for (const cardId of l.coreCards) if (set.has(cardId)) n++;
      if (n > bestN) {
        secondN = bestN;
        bestN = n;
        best = c;
      } else if (n > secondN) secondN = n;
    }
    return bestN >= 3 && bestN - secondN >= 2 ? best : undefined;
  };
  const matchedCloudIds = new Set<number>();
  const likelyStale: { id: string; nameEn?: string }[] = [];
  for (const l of local) {
    const exactIds = new Set([...(l.cloudId != null ? [l.cloudId] : []), ...(l.cloudIds ?? [])]);
    let exact = false;
    for (const id of exactIds) {
      if (!cloudById.has(id)) continue;
      matchedCloudIds.add(id);
      exact = true;
    }
    if (exact) continue;

    const fallback =
      (l.nameEn ? cloudByName.get(canonicalArchetypeName(l.nameEn)) : undefined) ?? overlapMatch(l);
    if (fallback) matchedCloudIds.add(fallback.id);
    else likelyStale.push({ id: l.id, nameEn: l.nameEn });
  }
  const missingLocally = cloudTop
    .filter((c) => !matchedCloudIds.has(c.id))
    .map((c) => ({ cloudId: c.id, name: c.name, totalGames: c.totalGames }));
  const unknownCoreCards: { archetypeId: string; cardId: string }[] = [];
  for (const l of local) {
    for (const cardId of l.coreCards) {
      if (!cardExists(cardId)) unknownCoreCards.push({ archetypeId: l.id, cardId });
    }
  }
  return { likelyStale, missingLocally, unknownCoreCards };
}

interface DraftArchetype {
  id: string;
  klass: string | null;
  name: { zh: string; en: string };
  coreCards: { id: string; perGame: number; nameEn?: string; nameZh?: string }[];
  minMatches: number;
  cloud: { archetypeId: number; totalGames: number; winrate?: number };
}

/** 云端原型 → 草稿条目。klass 推断失败置 null，minMatches 固定 2，交人工定稿。 */
export function draftArchetype(
  cloud: CloudArchetypeRow,
  candidates: readonly CoreCardCandidate[],
  lookup: {
    classOf: (id: string) => string | undefined;
    nameEn?: (id: string) => string | undefined;
    nameZh?: (id: string) => string | undefined;
  },
): DraftArchetype {
  const slug = normalizeArchetypeName(cloud.name) || `cloud-${cloud.id}`;
  return {
    id: `draft-${slug}`,
    klass: majorityClass(
      candidates.map((c) => c.id),
      lookup.classOf,
    ),
    // zh 先复制 en，人工翻译后再入正式文件
    name: { zh: cloud.name, en: cloud.name },
    coreCards: candidates.map((c) => ({
      id: c.id,
      perGame: c.perGame,
      nameEn: lookup.nameEn?.(c.id),
      nameZh: lookup.nameZh?.(c.id),
    })),
    minMatches: 2,
    cloud: { archetypeId: cloud.id, totalGames: cloud.totalGames, winrate: cloud.winrate },
  };
}
