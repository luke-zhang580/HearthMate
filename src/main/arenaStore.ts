import * as fs from 'node:fs';
import * as path from 'node:path';
import { pruneCorruptBackups, readTextFileWithRetry, writeJsonAtomic } from './fsSafe';
import { compareKey } from './collate';
import type { StoreIssue } from './types';

/**
 * 竞技场存档问题（P2-16）：形状与 StoreIssue 完全一致，只是 store 判别值多一个 'arena'。
 * shared/types.ts 的 StoreIssue.store 联合类型补上 'arena' 后即可直接并入 storeIssuesOf。
 */
export type ArenaStoreIssue = Omit<StoreIssue, 'store'> & { store: 'arena' };

export interface ArenaPick {
  cardId: string;
  name: string;
}

export interface ArenaRun {
  id: string;
  /** Arena.log 中 Draft Deck ID 派生的稳定键；旧存档可缺省 */
  runKey?: string;
  /** 同一轮在 OnBegin / OnChoicesAndContents 中出现的其他稳定 ID */
  runKeyAliases?: string[];
  startTs: number;
  heroCardId?: string;
  picks: ArenaPick[];
  /**
   * 权威牌集快照。侧车 m_slots / Decks.log 完整开局码一律整表替换（错一帧下一帧即纠正）；
   * 只有 Arena.log contains 快照在非重抽期按 mergeArenaSnapshotCounts 合并（往往缺套牌包复份，
   * 26 行不得压回 30 张），重抽期同样整表替换。
   */
  deck?: { cardId: string; count: number }[];
  /** 地下竞技场重抽进行中（OnRedraftBegin 置位；下一次快照替换牌集时清除） */
  redrafting?: boolean;
  /**
   * 本轮发生过重抽（OnRedraftBegin 置位后不再清除；beginRun resetPicks 整文件重放时删掉重来）。
   * 用于 flushPendingQueuedDecks 的重抽守卫：重抽前的陈旧开局码晚到不得覆盖重抽后的牌组。
   */
  redrafted?: true;
  /**
   * 本轮排队进对局用过的开局卡组码（Decks.log「Starting Arena Game With Deck」，D3）。
   * 对局记录里的 deckCode 就来自同一处，两端用牌表指纹比对即可把对局钉到轮次上，
   * 不再只靠时间窗——应用没开着时开的新一轮，以前会把对局整批记进上一轮。
   * 地下竞技场重抽后开局码会变，因此是数组（按出现顺序，上限 ARENA_RUN_MAX_DECK_CODES）。
   */
  deckCodes?: string[];
  mode?: 'normal' | 'underground';
  done?: boolean;
}

/** 单轮保留的开局码上限：重抽最多几次，8 条足够，超出丢最旧 */
export const ARENA_RUN_MAX_DECK_CODES = 8;

/** 挂起中的开局码上限：轮次还没建起来时先攒着，超出丢最旧 */
const MAX_PENDING_QUEUED_CODES = 16;

function newId(): string {
  return Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** 轮抽记录滚动上限（随使用无限增长，而非卡池封顶） */
export const MAX_ARENA_RUNS = 500;

/** clearCompletedRuns 的备份文件名：`<arena.json 去掉扩展名>.pre-clear-<ts>.json` */
export function arenaPreClearBackupFile(file: string, ts: number): string {
  const base = file.endsWith('.json') ? file.slice(0, -'.json'.length) : file;
  return `${base}.pre-clear-${ts}.json`;
}
const DEFAULT_PERSIST_DEBOUNCE_MS = 250;

function sanitizeArenaRun(raw: unknown): ArenaRun | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const value = raw as Record<string, unknown>;
  if (typeof value.id !== 'string' || !value.id) return null;
  // 旧存档可能缺 startTs；缺省为 0。类型非法则整条丢弃。
  const startTs =
    value.startTs === undefined
      ? 0
      : typeof value.startTs === 'number' && Number.isFinite(value.startTs)
        ? value.startTs
        : null;
  if (startTs === null) return null;
  const picks = Array.isArray(value.picks)
    ? value.picks
        .filter(
          (pick): pick is Record<string, unknown> =>
            !!pick && typeof pick === 'object' && !Array.isArray(pick),
        )
        .filter((pick) => typeof pick.cardId === 'string' && typeof pick.name === 'string')
        .slice(0, 100)
        .map((pick) => ({
          cardId: String(pick.cardId).slice(0, 128),
          name: String(pick.name).slice(0, 500),
        }))
    : [];
  const deck = Array.isArray(value.deck)
    ? value.deck
        .filter(
          (card): card is Record<string, unknown> =>
            !!card &&
            typeof card === 'object' &&
            !Array.isArray(card) &&
            typeof (card as Record<string, unknown>).cardId === 'string' &&
            typeof (card as Record<string, unknown>).count === 'number' &&
            Number.isFinite((card as Record<string, unknown>).count),
        )
        .slice(0, 200)
        .map((card) => ({
          cardId: String(card.cardId).slice(0, 128),
          count: Math.max(0, Math.min(100, Math.floor(Number(card.count)))),
        }))
        .filter((card) => card.count > 0)
    : undefined;
  return {
    id: value.id.slice(0, 128),
    ...(typeof value.runKey === 'string' && value.runKey
      ? { runKey: value.runKey.slice(0, 256) }
      : {}),
    ...(Array.isArray(value.runKeyAliases)
      ? {
          runKeyAliases: value.runKeyAliases
            .filter((key): key is string => typeof key === 'string' && !!key)
            .slice(0, 20)
            .map((key) => key.slice(0, 256)),
        }
      : {}),
    startTs,
    ...(typeof value.heroCardId === 'string' ? { heroCardId: value.heroCardId.slice(0, 128) } : {}),
    picks,
    ...(deck ? { deck } : {}),
    ...(Array.isArray(value.deckCodes)
      ? (() => {
          const codes = value.deckCodes
            .filter((code): code is string => typeof code === 'string' && !!code)
            .map((code) => code.slice(0, 2048))
            .slice(-ARENA_RUN_MAX_DECK_CODES);
          return codes.length ? { deckCodes: codes } : {};
        })()
      : {}),
    ...(value.redrafting === true ? { redrafting: true } : {}),
    ...(value.redrafted === true ? { redrafted: true as const } : {}),
    ...(value.mode === 'normal' || value.mode === 'underground' ? { mode: value.mode } : {}),
    ...(value.done === true ? { done: true } : {}),
  };
}

/** run 数组可能为“当前项置尾”的操作顺序；统计窗口必须按真实开始时间计算。 */
export function sortArenaRunsChronologically(runs: readonly ArenaRun[]): ArenaRun[] {
  return [...runs].sort((a, b) => a.startTs - b.startTs || compareKey(a.id, b.id));
}

export type ArenaMode = 'normal' | 'underground';

/**
 * setRunMode 的三态结果（R-21）：'ok' 已写入、'unchanged' 轮次在但值没变、'notfound' 轮次不存在。
 * 调用方（IPC → 渲染层下拉）只在 'notfound' 时回滚显示值。
 */
export type SetRunModeResult = 'ok' | 'unchanged' | 'notfound';

export function arenaModeFromGameType(gameType: string | undefined): ArenaMode | undefined {
  if (gameType === 'GT_UNDERGROUND_ARENA') return 'underground';
  if (gameType === 'GT_ARENA') return 'normal';
  return undefined;
}

export function arenaModeKnown(mode: ArenaMode | undefined | null): mode is ArenaMode {
  return !!mode;
}

export function isArenaMatchGameType(gameType: string | undefined): boolean {
  return arenaModeFromGameType(gameType) !== undefined;
}

export function arenaStatsModeField<T>(
  mode: T | undefined | null,
  present = true,
): { statsMode?: T } {
  return present && mode ? { statsMode: mode } : {};
}

export function arenaMatchesOf<T extends { gameType?: string }>(matches: readonly T[]): T[] {
  return matches.filter((m) => isArenaMatchGameType(m.gameType));
}

/** 倒序副本；不改动入参（纯函数）。 */
export function arenaRunsNewestFirst<T>(rows: readonly T[]): T[] {
  return [...rows].reverse();
}

export function arenaRunNextStartTs(nextRun: { startTs: number } | undefined): number {
  return nextRun?.startTs ?? Number.POSITIVE_INFINITY;
}

export function arenaHeroDisplayName(
  heroCardId: string | undefined,
  lookup: (id: string) => { name?: string } | undefined,
): string | undefined {
  if (!heroCardId) return undefined;
  return lookup(heroCardId)?.name ?? heroCardId;
}

/**
 * 展示/打分行：有权威 deck 时以 deck 为准（Firestone DeckList）；
 * 名称尽量从 picks 回填。无 deck 时才退回 Client chooses 流水。
 */
export function arenaRunPickRows<T>(opts: {
  picks: readonly { cardId: string; name: string }[];
  deck: readonly { cardId: string; count: number }[] | undefined;
  rowOf: (cardId: string, nameHint: string) => T;
}): T[] {
  const deck = opts.deck ?? [];
  const deckSum = deck.reduce((n, d) => n + Math.max(0, d.count), 0);
  if (deckSum > 0) {
    const nameById = new Map<string, string>();
    for (const p of opts.picks) {
      if (p.cardId && p.name && !nameById.has(p.cardId)) nameById.set(p.cardId, p.name);
    }
    return deck.flatMap((d) =>
      Array.from({ length: Math.max(0, d.count) }, () =>
        opts.rowOf(d.cardId, nameById.get(d.cardId) ?? ''),
      ),
    );
  }
  return opts.picks.map((p) => opts.rowOf(p.cardId, p.name));
}

export function arenaPickDisplayName(
  nameHint: string,
  cardName: string | undefined,
  cardId: string,
): string {
  return nameHint || cardName || cardId;
}

/**
 * Arena.log 的 contains 快照往往不写套牌包复份。
 * 非重抽（replace=false，只有 finishContains 走这条）：快照里的牌取更高张数；快照未列出的牌保留
 * （不得把更完整的权威牌组改短）。replace=true 整表替换（重抽快照、侧车 slots、完整开局码）。
 */
export function mergeArenaSnapshotCounts(
  incoming: ReadonlyMap<string, number>,
  existing: readonly { cardId: string; count: number }[] | undefined,
  replace: boolean,
): Map<string, number> {
  // 重抽才整表替换。非重抽：空 contains / 缺套牌包复份不得把更完整的权威牌组改短。
  if (replace) return new Map(incoming);
  const prev = new Map<string, number>();
  for (const row of existing ?? []) {
    if (!row.cardId) continue;
    prev.set(row.cardId, Math.max(0, row.count));
  }
  if (incoming.size === 0) return prev;
  if (prev.size === 0) return new Map(incoming);
  const out = new Map(prev);
  for (const [id, n] of incoming) {
    out.set(id, Math.max(n, out.get(id) ?? 0));
  }
  return out;
}

/**
 * 重抽守卫（X-01）：incoming 开局码是否「按张数覆盖」当前牌组——existing 每张牌在 incoming 中的
 * 张数 ≥ 当前张数。重抽后 contains 快照缺套牌包复份（26 张）时，重抽后的完整开局码（30 张）仍能
 * 通过；重抽前的陈旧开局码缺少换进来的新牌，判 false，调用方应丢弃而不是覆盖重抽后的牌组。
 * existing 为空视为覆盖（无可比对象）。
 */
export function deckstringCoversDeck(
  incoming: readonly { cardId: string; count: number }[],
  existing: readonly { cardId: string; count: number }[] | undefined,
): boolean {
  if (!existing?.length) return true;
  const have = new Map<string, number>();
  for (const row of incoming) {
    if (!row.cardId) continue;
    have.set(row.cardId, (have.get(row.cardId) ?? 0) + Math.max(0, row.count));
  }
  for (const row of existing) {
    if (!row.cardId || row.count <= 0) continue;
    if ((have.get(row.cardId) ?? 0) < row.count) return false;
  }
  return true;
}

/** 竞技场构筑规则：传说 1 张，其余最多 2 张（无稀有度信息时按 2）。 */
export function arenaPickMaxCopies(rarity: string | undefined): number {
  return (rarity ?? '').toUpperCase() === 'LEGENDARY' ? 1 : 2;
}

export function arenaCardIsLegendary(rarity: string | undefined): boolean {
  return (rarity ?? '').toUpperCase() === 'LEGENDARY';
}

/**
 * 开局「传说随从团队」三选一：预览未选中的两队也会打出 Client chooses。
 * 折叠开头连续多张不同传说，只保留最终确认的那张面卡；其后的非传说/普通选牌不动。
 * - 前缀内出现重复 id → 视为再次点开/确认，取最后一次；
 * - 若提供 packageOwnerOf 且前缀后第一张属于某面卡礼包 → 取该面卡；
 * - 否则无法判断时不折叠（交给快照/日志缓冲路径）；
 * - assumeBrowse（A-22）：调用方已确知这段前缀是在「卡库未就绪、实时缓冲分支未生效」的
 *   重放里落下的，此时按 commitLegendaryBrowse 同口径取最后一张，使结果与卡库就绪时一致。
 */
export function collapseArenaLegendaryBrowsePrefix<T extends { cardId: string }>(
  picks: readonly T[],
  isLegendary: (cardId: string) => boolean,
  opts?: { packageOwnerOf?: (cardId: string) => string | undefined; assumeBrowse?: boolean },
): T[] {
  let i = 0;
  while (i < picks.length && isLegendary(picks[i]!.cardId)) i++;
  if (i < 2) return [...picks];
  const prefix = picks.slice(0, i);
  const ids = prefix.map((p) => p.cardId);
  const unique = new Set(ids);
  if (unique.size < 2) return [...picks];

  let selectedId: string | undefined;
  if (i < picks.length && opts?.packageOwnerOf) {
    const owner = opts.packageOwnerOf(picks[i]!.cardId);
    if (owner && unique.has(owner)) selectedId = owner;
  }
  if (!selectedId) {
    const seen = new Set<string>();
    let hasDup = false;
    for (const id of ids) {
      if (seen.has(id)) hasDup = true;
      seen.add(id);
    }
    if (hasDup) selectedId = ids[ids.length - 1];
  }
  if (!selectedId && opts?.assumeBrowse) selectedId = ids[ids.length - 1];
  if (!selectedId) return [...picks];

  const selected = [...prefix].reverse().find((p) => p.cardId === selectedId);
  if (!selected) return [...picks];
  return [selected, ...picks.slice(i)];
}

/**
 * 按张数上限裁剪选牌历史（保留先出现的）。
 * 用于纠正 Client chooses 在礼包/回放中把传说记多份的情况。
 */
export function clampArenaPicksByCopyLimits<T extends { cardId: string }>(
  picks: readonly T[],
  rarityOf: (cardId: string) => string | undefined,
): T[] {
  const counts = new Map<string, number>();
  const out: T[] = [];
  for (const p of picks) {
    if (!p.cardId) continue;
    const max = arenaPickMaxCopies(rarityOf(p.cardId));
    const n = counts.get(p.cardId) ?? 0;
    if (n >= max) continue;
    counts.set(p.cardId, n + 1);
    out.push(p);
  }
  return out;
}

/** 先折叠传说团队预览，再按张数上限裁剪 */
export function normalizeArenaPicks<T extends { cardId: string }>(
  picks: readonly T[],
  rarityOf: (cardId: string) => string | undefined,
  opts?: { packageOwnerOf?: (cardId: string) => string | undefined; assumeBrowse?: boolean },
): T[] {
  const collapsed = collapseArenaLegendaryBrowsePrefix(
    picks,
    (id) => arenaCardIsLegendary(rarityOf(id)),
    opts,
  );
  return clampArenaPicksByCopyLimits(collapsed, rarityOf);
}

export function arenaRunListExtras<TMode, TRef, TOffer>(opts: {
  cloudMap: unknown;
  observedMode: TMode | undefined;
  refCards: TRef | undefined;
  offer: TOffer | undefined;
}): { statsMode?: TMode; refCards?: TRef; offer?: TOffer } {
  return {
    ...arenaStatsModeField(opts.observedMode, !!opts.cloudMap),
    ...(opts.refCards !== undefined ? { refCards: opts.refCards } : {}),
    ...(opts.offer ? { offer: opts.offer } : {}),
  };
}

export function arenaRunHeroClass(
  heroCardId: string | undefined,
  lookup: (id: string) => { cardClass?: string } | undefined,
): string | undefined {
  return heroCardId ? lookup(heroCardId)?.cardClass : undefined;
}

export function arenaRunRefCards<M, T>(
  done: boolean | undefined,
  cloudMap: M | null | undefined,
  runClass: string | undefined,
  make: (map: M, klass: string) => T,
): T | undefined {
  if (done || !cloudMap || !runClass) return undefined;
  return make(cloudMap, runClass);
}

export type ArenaRunRecord = {
  wins: number;
  losses: number;
  observedMode?: ArenaMode;
  /** 每局按自身 gameType 归到各自模式的分账（混模式窗口不再整体丢弃） */
  byMode: {
    normal: { wins: number; losses: number };
    underground: { wins: number; losses: number };
  };
};

/**
 * 把一轮时间窗内的竞技场对局记账：每局按自身 gameType 归到各自模式（byMode）。
 * - run 已标明模式：W/L 只取该模式（普通/地下不可互相回退）；
 * - 未标明：窗口只出现一种模式 → 该模式；两种都有 → 取局数多的一方为 observedMode，
 *   局数相同则 observedMode 未知、W/L 为两模式合计（不再归零）。
 */
export function arenaRunRecordFromMatches(
  storedMode: ArenaMode | undefined,
  windowMatches: readonly { gameType?: string; result: string }[],
): ArenaRunRecord {
  const byMode = {
    normal: { wins: 0, losses: 0 },
    underground: { wins: 0, losses: 0 },
  };
  for (const m of windowMatches) {
    const mode = arenaModeFromGameType(m.gameType ?? '');
    if (!mode) continue;
    if (m.result === 'WON') byMode[mode].wins++;
    else if (m.result === 'LOST') byMode[mode].losses++;
  }
  const games = (mode: ArenaMode) => byMode[mode].wins + byMode[mode].losses;
  let observedMode = storedMode;
  if (!observedMode) {
    const n = games('normal');
    const u = games('underground');
    if (n > u) observedMode = 'normal';
    else if (u > n) observedMode = 'underground';
  }
  if (observedMode) {
    return {
      wins: byMode[observedMode].wins,
      losses: byMode[observedMode].losses,
      observedMode,
      byMode,
    };
  }
  return {
    wins: byMode.normal.wins + byMode.underground.wins,
    losses: byMode.normal.losses + byMode.underground.losses,
    byMode,
  };
}

/** 兼容签名：先按时间窗过滤再记账（批量场景请用 groupArenaMatchesByRun 避免 O(轮次×战绩)）。 */
export function arenaRunWindowRecord(
  startTs: number,
  nextStartTs: number,
  storedMode: ArenaMode | undefined,
  matches: readonly { ts: number; gameType?: string; result: string }[],
): ArenaRunRecord {
  return arenaRunRecordFromMatches(
    storedMode,
    matches.filter((m) => m.ts >= startTs && m.ts < nextStartTs),
  );
}

/**
 * 把竞技场战绩按轮次时间窗分组（双指针，O(runs + matches log matches)）。
 * runs 必须已按 startTs 升序（sortArenaRunsChronologically）；每轮窗口 [startTs, 下一轮 startTs)。
 * 早于首轮的对局不归任何轮。
 */
export function groupArenaMatchesByRun<M extends { ts: number; deckCode?: string }>(
  runs: readonly { startTs: number; deckCodes?: string[] }[],
  matches: readonly M[],
  opts?: { fingerprintOf?: (deckCode: string) => string | undefined },
): M[][] {
  const sorted = [...matches].sort((a, b) => a.ts - b.ts);
  const out: M[][] = runs.map(() => []);
  const byWindow: (number | undefined)[] = sorted.map(() => undefined);
  let j = 0;
  for (let i = 0; i < runs.length; i++) {
    const start = runs[i]!.startTs;
    const end = arenaRunNextStartTs(runs[i + 1]);
    while (j < sorted.length && sorted[j]!.ts < start) j++;
    while (j < sorted.length && sorted[j]!.ts < end) {
      byWindow[j] = i;
      j++;
    }
  }
  const byFp = arenaRunDeckFingerprints(runs, opts?.fingerprintOf);
  for (let k = 0; k < sorted.length; k++) {
    const match = sorted[k]!;
    const target = resolveArenaRunIndex(match, byWindow[k], byFp, runs, opts?.fingerprintOf);
    if (target !== undefined) out[target]!.push(match);
  }
  return out;
}

/** 牌表指纹 → 用过该牌表的轮次下标（D3）。无指纹函数或无开局码时返回空表，行为退回纯时间窗。 */
function arenaRunDeckFingerprints(
  runs: readonly { deckCodes?: string[] }[],
  fingerprintOf?: (deckCode: string) => string | undefined,
): Map<string, number[]> {
  const byFp = new Map<string, number[]>();
  if (!fingerprintOf) return byFp;
  for (let i = 0; i < runs.length; i++) {
    for (const code of runs[i]!.deckCodes ?? []) {
      const fp = fingerprintOf(code);
      if (!fp) continue;
      const arr = byFp.get(fp);
      if (arr) {
        if (!arr.includes(i)) arr.push(i);
      } else {
        byFp.set(fp, [i]);
      }
    }
  }
  return byFp;
}

/**
 * 单局归属：开局码指纹优先，时间窗兜底（D3）。
 * - 指纹唯一命中 → 直接钉到那一轮，哪怕时间窗把它算到了别处（应用没开着时开的新一轮）；
 * - 指纹命中多轮（同一套牌打了好几轮）→ 时间窗结果在候选里就用它，否则取开始时间不晚于
 *   本局、且最靠近的那一轮；
 * - 无 deckCode / 指纹不认识 → 原时间窗口径不变。
 */
function resolveArenaRunIndex(
  match: { ts: number; deckCode?: string },
  windowIndex: number | undefined,
  byFp: Map<string, number[]>,
  runs: readonly { startTs: number }[],
  fingerprintOf?: (deckCode: string) => string | undefined,
): number | undefined {
  if (!fingerprintOf || !match.deckCode) return windowIndex;
  const fp = fingerprintOf(match.deckCode);
  const candidates = fp ? byFp.get(fp) : undefined;
  if (!candidates?.length) return windowIndex;
  if (candidates.length === 1) return candidates[0];
  if (windowIndex !== undefined && candidates.includes(windowIndex)) return windowIndex;
  let best: number | undefined;
  for (const index of candidates) {
    if (runs[index]!.startTs > match.ts) continue;
    if (best === undefined || runs[index]!.startTs > runs[best]!.startTs) best = index;
  }
  return best ?? candidates[0];
}

/** 竞技场轮抽记录（arena.json） */
export class ArenaStore {
  /** 本进程最近一次内存读到的三选一评分；选秀中途短暂读空时回放，不落盘。 */
  private _liveOffer?: import('./arenaPickScore').ArenaOfferVM;
  /** Arena.log SetDraftMode；仅进程内，不落盘。 */
  private _draftMode?: string;

  liveOffer(): import('./arenaPickScore').ArenaOfferVM | undefined {
    return this._liveOffer;
  }

  setLiveOffer(offer: import('./arenaPickScore').ArenaOfferVM | undefined): void {
    this._liveOffer = offer;
  }

  draftMode(): string | undefined {
    return this._draftMode;
  }

  setDraftMode(mode: string | undefined): void {
    this._draftMode = mode || undefined;
    if (mode && mode !== 'DRAFTING') this._liveOffer = undefined;
  }

  private runs: ArenaRun[] = [];
  /** OnChoicesAndContents 快照暂存；null 表示没有批次，[] 表示权威空快照 */
  private staging: string[] | null = null;
  /** 当前快照明确绑定的 run；不能借用 current()，延迟旧快照不得切走活跃新轮。 */
  private stagingRunId: string | null = null;
  /** 当前快照批次的日志时间；finishContains 兜底新建 run 时作 startTs */
  private stagingTs: number | undefined;
  /** Decks.log 开局码已解出、但对应 draft:id 轮次尚未出现 */
  private pendingQueuedSlots = new Map<string, { cardId: string; count: number }[]>();
  /** 轮次尚未出现时挂起的开局码（D3）：deckId → 卡组码 */
  private pendingQueuedCodes = new Map<string, string>();
  /** 已提交快照等待 mode 按日志顺序消费的 run；同一 run 的重复快照只排一次。 */
  private modeRunIds: string[] = [];
  /** 相邻 IN_REWARDS→NO_ACTIVE_DRAFT 属于同一结束边沿，不能消费两个 run。 */
  private lastModeSignal: string | undefined;
  private dirty = false;
  private loadFailed = false;
  /**
   * P2-15：磁盘上的档案已判损坏，但保护动作（copy / rename 备份）失败，磁盘上没有任何副本。
   * 与 MatchStore.snapshotUnprotected 同口径：此后一律拒写，绝不用净化后的内存覆盖原始坏档。
   */
  private snapshotUnprotected = false;
  /** P2-16：本次启动以来的存档问题（读失败 / 损坏 / 落盘失败），供状态页透出。 */
  private issueList: ArenaStoreIssue[] = [];
  /** 落盘失败只 console.warn 一次，避免防抖写盘每次刷屏。 */
  private persistWarned = false;
  private persistTimer: ReturnType<typeof setTimeout> | null = null;
  private persistDebounceMs: number;
  private now: () => number;
  /** 稀有度查询：用于选牌张数上限；卡库未就绪时可缺省 */
  private rarityOf: ((cardId: string) => string | undefined) | undefined;
  /** 面卡 → 礼包子卡（内存侧车）；提交团队选择时一并入组 */
  private packageMembersOf: ((faceCardId: string) => readonly string[] | undefined) | undefined;
  /**
   * 传说团队预览缓冲：连续不同传说的 Client chooses 先不落盘，
   * 直到出现非传说选牌 / 快照 / 结束时，只提交最后确认的那一队。
   */
  private legendaryBrowse: ArenaPick[] = [];
  /**
   * A-22：一次性日志重放（arenaRepair）在卡库异步加载前执行，rarityOf 对所有 id 返回 undefined，
   * 于是「传说团队预览」的实时缓冲分支（addPick → legendaryBrowse）整段不生效，
   * 三张互不相同的传说会被原样落成三次选牌，而卡库就绪时只会留最后确认的那张。
   * 重放期间把「读不到稀有度」的轮次记下来，setRarityOf 拿到真表后按同一口径补做折叠，
   * 让结果不再取决于「修复 / 卡库加载」谁先跑（调用顺序仍建议由 M 组挪到卡库就绪后）。
   */
  private replaying = false;
  private rarityBlindRunIds = new Set<string>();
  private readonly onProcessExit = (): void => {
    this.flush();
  };

  private noteRunActivity(): void {
    this.lastModeSignal = undefined;
  }

  constructor(
    private file: string,
    opts?: {
      persistDebounceMs?: number;
      rarityOf?: (cardId: string) => string | undefined;
      /** 备份文件名等墙钟；测试注入固定值，避免用 chmod 猜测 Windows ACL */
      now?: () => number;
    },
  ) {
    this.persistDebounceMs = opts?.persistDebounceMs ?? DEFAULT_PERSIST_DEBOUNCE_MS;
    this.rarityOf = opts?.rarityOf;
    this.now = opts?.now ?? Date.now;
    if (fs.existsSync(file)) {
      let text: string | undefined;
      try {
        text = readTextFileWithRetry(file);
      } catch (error) {
        // 瞬时/持续 I/O 故障不等于 JSON 损坏；不得改名合法存档。
        this.loadFailed = true;
        this.noteIssue({ kind: 'read-error', detail: errorText(error) });
      }
      if (text !== undefined) {
        try {
          const raw = JSON.parse(text);
          if (Array.isArray(raw?.runs) || Array.isArray(raw)) {
            // 兼容旧版"裸数组"与新版 {runs} 两种格式
            const candidates: unknown[] = Array.isArray(raw?.runs) ? raw.runs : raw;
            const sane = candidates
              .map(sanitizeArenaRun)
              .filter((run): run is ArenaRun => run !== null);
            // 通不过清洗的条目算元素级损坏；超上限的滚动裁剪只是容量策略，不是损坏。
            const dropped = candidates.length - sane.length;
            this.runs = sane.length > MAX_ARENA_RUNS ? sane.slice(-MAX_ARENA_RUNS) : sane;
            if (this.runs.length !== candidates.length) {
              // 备份先行（M-01 / D-01 口径）：复制成功才允许用净化结果重写原文件；
              // 复制失败时磁盘上没有第二份副本，本次启动一律拒写（P2-15）——
              // 否则构造函数末尾的 clampAllPicks 或第一次 addPick 就会把丢条后的
              // runs 原子写回，被丢掉的轮次再也找不回来。
              const backup = this.copyCorrupt();
              if (backup) {
                try {
                  writeJsonAtomic(this.file, { runs: this.runs }, 1);
                } catch {
                  /* 原文件仍在（原子写失败不破坏目标）；内存继续使用通过校验的项目 */
                }
              } else {
                this.snapshotUnprotected = true;
              }
              if (dropped > 0) {
                this.noteIssue({
                  kind: 'corrupt',
                  ...(backup ? { backup: path.basename(backup) } : {}),
                  dropped,
                  total: candidates.length,
                });
              }
            }
          } else {
            this.onRootCorrupt();
          }
        } catch {
          this.runs = [];
          this.onRootCorrupt();
        }
      }
    }
    // 进程退出前同步落盘（main 无法改时的兜底）；exit 回调必须同步
    process.on('exit', this.onProcessExit);
    // 旧存档可能叠了多份传说：有稀有度表时立即裁剪
    if (this.rarityOf) this.clampAllPicks();
  }

  /** 卡库就绪后注入/更新稀有度查询，并裁剪已有选牌 */
  setRarityOf(rarityOf: ((cardId: string) => string | undefined) | undefined): boolean {
    this.rarityOf = rarityOf;
    if (!rarityOf) return false;
    // 先补做重放期缺失的团队预览折叠（A-22），再走常规裁剪
    const renormalized = this.renormalizeRarityBlindRuns();
    return this.clampAllPicks() || renormalized;
  }

  /** 重放期读不到稀有度的轮次：卡库就绪后按 commitLegendaryBrowse 同口径补折叠（A-22）。 */
  private renormalizeRarityBlindRuns(): boolean {
    const rarityOf = this.rarityOf;
    if (!rarityOf || this.rarityBlindRunIds.size === 0) return false;
    let changed = false;
    for (const run of this.runs) {
      if (!this.rarityBlindRunIds.has(run.id)) continue;
      const next = normalizeArenaPicks(run.picks, rarityOf, { assumeBrowse: true });
      if (
        next.length !== run.picks.length ||
        next.some((p, idx) => p.cardId !== run.picks[idx]?.cardId)
      ) {
        run.picks = next;
        changed = true;
      }
    }
    this.rarityBlindRunIds.clear();
    if (changed) this.persist();
    return changed;
  }

  /** 内存侧车礼包表：面卡 id → 子卡 id 列表 */
  setPackageMembersOf(
    lookup: ((faceCardId: string) => readonly string[] | undefined) | undefined,
  ): void {
    this.packageMembersOf = lookup;
  }

  /** 对全部 run：折叠传说团队预览 + 张数上限；有改动则落盘并返回 true */
  clampAllPicks(): boolean {
    if (!this.rarityOf) return false;
    this.commitLegendaryBrowse();
    let changed = false;
    for (const run of this.runs) {
      const next = normalizeArenaPicks(run.picks, this.rarityOf);
      if (
        next.length !== run.picks.length ||
        next.some((p, idx) => p.cardId !== run.picks[idx]?.cardId)
      ) {
        run.picks = next;
        changed = true;
      }
    }
    if (changed) this.persist();
    return changed;
  }

  private isLegendaryId(cardId: string): boolean {
    return arenaCardIsLegendary(this.rarityOf?.(cardId));
  }

  /** 把缓冲中的传说团队预览结算为「最后确认的那一队」（可附带礼包子卡） */
  commitLegendaryBrowse(): void {
    if (!this.legendaryBrowse.length) return;
    const buffered = this.legendaryBrowse;
    this.legendaryBrowse = [];
    const unique = new Set(buffered.map((p) => p.cardId));
    if (unique.size >= 2) {
      const face = buffered[buffered.length - 1]!;
      this.pushPickRaw(face.cardId, face.name);
      const members = this.packageMembersOf?.(face.cardId) ?? [];
      for (const id of members) {
        if (!id || id === face.cardId) continue;
        this.pushPickRaw(id, '');
      }
      return;
    }
    for (const p of buffered) this.pushPickRaw(p.cardId, p.name);
  }

  /** 直接写入当前 run（已过团队预览判断）；仍受张数上限约束 */
  private pushPickRaw(cardId: string, name: string, ts?: number): void {
    let run = this.current();
    // 不用 beginRun：避免再次 commitLegendaryBrowse 打断正在结算的缓冲
    if (!run) {
      run = this.appendRun(undefined, ts);
      this.persist();
    }
    const safeCardId = String(cardId ?? '').slice(0, 128);
    if (!safeCardId || run.picks.length >= 100) return;
    // A-22：重放期卡库还没就绪，读不到稀有度；记下该轮，setRarityOf 后补做团队预览折叠
    if (this.replaying && this.rarityOf?.(safeCardId) === undefined) {
      this.rarityBlindRunIds.add(run.id);
    }
    const max = arenaPickMaxCopies(this.rarityOf?.(safeCardId));
    const have = run.picks.reduce((n, p) => n + (p.cardId === safeCardId ? 1 : 0), 0);
    if (have >= max) return;
    run.picks.push({ cardId: safeCardId, name: String(name ?? '').slice(0, 500) });
    this.persist();
  }

  /** 冲刷并注销 exit 钩子（测试/多实例场景防监听器堆积；生产单例可不调） */
  dispose(): void {
    this.flush();
    process.off('exit', this.onProcessExit);
  }

  /**
   * 根级损坏（形状不认识 / JSON 解析失败）：先改名备份让位，备份失败即进入拒写模式（P2-15）。
   * 备份成功时原文件已改名 .corrupt-<ts>，后续写盘不会毁掉任何东西。
   */
  private onRootCorrupt(): void {
    const backup = this.backupCorrupt();
    if (!backup) this.snapshotUnprotected = true;
    this.noteIssue({
      kind: 'corrupt',
      ...(backup ? { backup: path.basename(backup) } : {}),
    });
  }

  /** 损坏档案改名备份（不阻断启动），便于用户/排查找回数据；成功返回备份路径。 */
  private backupCorrupt(): string | undefined {
    try {
      if (!fs.existsSync(this.file)) return undefined;
      const dest = `${this.file}.corrupt-${Date.now()}`;
      fs.renameSync(this.file, dest);
      pruneCorruptBackups(this.file);
      return dest;
    } catch {
      /* 备份失败不阻断启动，但调用方据此进入拒写模式 */
      return undefined;
    }
  }

  /** 部分记录损坏时先复制备份；原文件保留到净化后的原子写成功。成功返回备份路径。 */
  private copyCorrupt(): string | undefined {
    try {
      if (!fs.existsSync(this.file)) return undefined;
      const dest = `${this.file}.corrupt-${Date.now()}`;
      fs.copyFileSync(this.file, dest);
      pruneCorruptBackups(this.file);
      return dest;
    } catch {
      // 没有可恢复副本时绝不覆盖原始坏档。
      return undefined;
    }
  }

  private noteIssue(issue: Omit<ArenaStoreIssue, 'store' | 'ts'>): void {
    this.issueList = this.issueList.filter((item) => item.kind !== issue.kind);
    this.issueList.push({ store: 'arena', ts: Date.now(), ...issue });
  }

  private clearIssue(kind: ArenaStoreIssue['kind']): void {
    this.issueList = this.issueList.filter((item) => item.kind !== kind);
  }

  /**
   * 本次启动以来的存档问题（P2-16）：读失败 / 损坏已备份 / 落盘失败。
   * main.ts 的 storeIssuesOf 把它与 matches / decks / quality 一并聚合后即可在状态页显示。
   */
  issues(): ArenaStoreIssue[] {
    return this.issueList.map((item) => ({ ...item }));
  }

  list(): ArenaRun[] {
    return this.runs;
  }

  /** 当前未完成的 run（最后一个 done 不为 true 的） */
  current(): ArenaRun | undefined {
    for (let i = this.runs.length - 1; i >= 0; i--) {
      if (!this.runs[i].done) return this.runs[i];
    }
    return undefined;
  }

  /**
   * startTs 口径（P1-5）：优先日志事件时间——W/L 窗口按对局日志时间 m.ts 过滤，
   * 两者必须同钟，否则冷启动 catchup 快放历史日志时轮次窗口整体错位、W/L 绑错轮。
   * 拿不到可靠日志时间（无时间前缀 / 无日期锚 / 非法值）时回退墙钟 Date.now()。
   */
  private runStartTs(ts?: number): number {
    return typeof ts === 'number' && Number.isFinite(ts) && ts > 0 ? ts : Date.now();
  }

  /** 新建 run 的内部原语；调用方负责处理旧 run 和持久化 */
  private appendRun(runKey?: string, startTs?: number): ArenaRun {
    const key = runKey?.trim() || undefined;
    const run: ArenaRun = {
      id: newId(),
      ...(key ? { runKey: key } : {}),
      startTs: this.runStartTs(startTs),
      picks: [],
    };
    this.runs.push(run);
    if (this.runs.length > MAX_ARENA_RUNS) {
      this.runs = this.runs.slice(-MAX_ARENA_RUNS);
    }
    return run;
  }

  private hasRunKey(run: ArenaRun, key: string): boolean {
    return run.runKey === key || run.runKeyAliases?.includes(key) === true;
  }

  /**
   * 开始新一轮；若传入稳定 runKey，则对已有轮次 upsert。
   * 不传 key 保持旧 API 语义：总是开始新轮并结束此前未完成轮次。
   * ts = 日志事件时间（新建轮次的 startTs；已有轮次不改写历史，见 runStartTs 口径）。
   * resetPicks：catchup 整文件重放时清空 picks/deck/redrafting/redrafted，避免多次启动把同一选择
   * 叠成传说多份；重放会再次经过 OnRedraftBegin，redrafted 由 beginRedraft 重新置位。
   */
  beginRun(runKey?: string, ts?: number, opts?: { resetPicks?: boolean }): ArenaRun {
    this.noteRunActivity();
    this.commitLegendaryBrowse();
    this.finishContains();
    const key = runKey?.trim() || undefined;
    if (key) {
      let found = -1;
      for (let i = this.runs.length - 1; i >= 0; i--) {
        if (this.hasRunKey(this.runs[i], key)) {
          found = i;
          break;
        }
      }
      if (found >= 0) {
        const run = this.runs[found];
        let changed = false;
        for (const other of this.runs) {
          if (other !== run && !other.done) {
            other.done = true;
            changed = true;
          }
        }
        // 重放期间让后续 hero/pick/contains 仍落到同一 run；结算 mode 会恢复 done。
        if (run.done) {
          delete run.done;
          changed = true;
        }
        if (opts?.resetPicks) {
          if (run.picks.length || run.deck || run.redrafting || run.redrafted) {
            run.picks = [];
            delete run.deck;
            delete run.redrafting;
            delete run.redrafted;
            changed = true;
          }
        }
        if (found !== this.runs.length - 1) {
          this.runs.splice(found, 1);
          this.runs.push(run);
          changed = true;
        }
        if (changed) this.persist();
        this.flushPendingQueuedDecks();
        return run;
      }
    }
    const cur = this.current();
    if (cur) {
      cur.done = true;
    }
    const run = this.appendRun(key, ts);
    this.persist();
    this.flushPendingQueuedDecks();
    return run;
  }

  /** 当前 run 结束（IN_REWARDS / NO_ACTIVE_DRAFT） */
  markDone(mode?: string): void {
    this.commitLegendaryBrowse();
    // 先提交当前快照，modeRunIds 才能反映本信号到达时真正可消费的队列。
    this.finishContains();
    if (mode) {
      if (this.lastModeSignal === 'IN_REWARDS' && mode === 'NO_ACTIVE_DRAFT') {
        this.lastModeSignal = mode;
        return;
      }
      // 相邻轮的同类信号在队列仍有项时必须继续消费；队列已空则是同轮重复，
      // 不得回退 current() 误结束一个尚无快照的新 run。
      if (this.lastModeSignal === mode && this.modeRunIds.length === 0) return;
      this.lastModeSignal = mode;
    } else {
      this.lastModeSignal = undefined;
    }
    // mode 与 contains 按日志顺序对应；连续延迟快照必须逐个消费，不能让后者覆盖前者。
    const pendingRunId = this.modeRunIds.shift();
    const run = pendingRunId ? this.runs.find((item) => item.id === pendingRunId) : this.current();
    if (!run) return;
    run.done = true;
    this.persist();
  }

  setHero(heroCardId: string, withinContains = false, ts?: number): void {
    this.noteRunActivity();
    if (!withinContains) this.finishContains();
    let run =
      withinContains && this.stagingRunId
        ? this.runs.find((item) => item.id === this.stagingRunId)
        : this.current();
    if (!run) run = this.beginRun(undefined, ts);
    if (run.heroCardId === heroCardId) return;
    run.heroCardId = heroCardId;
    this.persist();
  }

  addPick(cardId: string, name: string, ts?: number): void {
    this.noteRunActivity();
    this.finishContains();
    const safeCardId = String(cardId ?? '').slice(0, 128);
    if (!safeCardId) return;
    // 卡库未就绪时无法识别传说：直接落盘，待 clampAllPicks / 日志重放纠正
    if (this.rarityOf && this.isLegendaryId(safeCardId)) {
      if (!this.current()) this.beginRun(undefined, ts);
      this.legendaryBrowse.push({
        cardId: safeCardId,
        name: String(name ?? '').slice(0, 500),
      });
      if (this.legendaryBrowse.length > 40) this.legendaryBrowse = this.legendaryBrowse.slice(-40);
      return;
    }
    this.commitLegendaryBrowse();
    if (!this.current()) this.beginRun(undefined, ts);
    this.pushPickRaw(safeCardId, name);
  }

  /**
   * 重抽开始（OnRedraftBegin）：当前 run 显式置位 redrafting（快照替换牌集时自动清除），
   * 并永久标记 redrafted（供开局码重抽守卫使用，只在 resetPicks 重放时删掉）。
   */
  beginRedraft(ts?: number): void {
    this.noteRunActivity();
    this.commitLegendaryBrowse();
    this.finishContains();
    let run = this.current();
    if (!run) run = this.beginRun(undefined, ts);
    run.mode = 'underground';
    run.redrafted = true;
    if (run.redrafting) {
      this.persist();
      return;
    }
    run.redrafting = true;
    this.persist();
  }

  /**
   * 对局 gameType 回写轮次模式。给了 matchTs 时按时间窗定位轮次
   * （[startTs, 下一轮 startTs)，与 W/L 归档同口径），冷启动 catchup 重放历史对局也能回写；
   * 早于首轮的对局不落任何轮。不给 matchTs 时写 current()。
   */
  setCurrentMode(mode: 'normal' | 'underground', matchTs?: number): boolean {
    let run: ArenaRun | undefined;
    if (matchTs != null) {
      if (!Number.isFinite(matchTs)) return false;
      run = this.runForMatchTs(matchTs);
    } else {
      run = this.current();
    }
    if (!run || run.mode === mode) return false;
    run.mode = mode;
    this.persist();
    return true;
  }

  /** 时间窗包含 matchTs 的轮次；早于首轮返回 undefined。 */
  runForMatchTs(matchTs: number): ArenaRun | undefined {
    const ordered = sortArenaRunsChronologically(this.runs);
    for (let i = ordered.length - 1; i >= 0; i--) {
      if (ordered[i]!.startTs <= matchTs) return ordered[i];
    }
    return undefined;
  }

  /**
   * 开始一份日志文件的重放（arenaRepair）。只用于标记「重放期读不到稀有度的轮次」（A-22），
   * 不改变任何解析行为。
   */
  beginReplaySession(): void {
    this.replaying = true;
  }

  /**
   * 结束一份日志文件的重放（arenaRepair 跨文件重放）：提交缓冲，并清掉只在单个会话内
   * 有意义的状态——mode 队列、结束边沿、传说预览、快照暂存——避免相邻会话的信号串连。
   */
  endReplaySession(): void {
    this.replaying = false;
    this.commitLegendaryBrowse();
    this.finishContains();
    this.modeRunIds = [];
    this.lastModeSignal = undefined;
    this.legendaryBrowse = [];
    this.staging = null;
    this.stagingRunId = null;
    this.stagingTs = undefined;
  }

  /**
   * UI 显式选择当前/历史轮次模式；以 run id 定位，避免异步点击误改后来新建的轮次。
   * 返回三态（R-21）：'ok' 写入成功、'unchanged' 轮次存在但值没变（UI 不必回滚下拉）、
   * 'notfound' 轮次已不存在（UI 必须回滚下拉，否则显示一个从未生效的选择）。
   */
  setRunMode(runId: string, mode: 'normal' | 'underground'): SetRunModeResult {
    const run = this.runs.find((item) => item.id === runId);
    if (!run) return 'notfound';
    if (run.mode === mode) return 'unchanged';
    run.mode = mode;
    this.persist();
    return 'ok';
  }

  /**
   * 开始一批牌集快照（OnChoicesAndContents）。
   * 新批次会显式提交上一批；可选 runKey 供调用方把仅有快照的恢复日志绑定到稳定轮次。
   * ts = 日志事件时间（本批兜底新建 run 时作 startTs）。
   */
  beginContains(runKey?: string, relatedRunKey?: string, ts?: number): void {
    this.noteRunActivity();
    this.commitLegendaryBrowse();
    this.finishContains();
    this.stagingTs = ts;
    const key = runKey?.trim() || undefined;
    if (key) {
      let keyed: ArenaRun | undefined;
      for (let i = this.runs.length - 1; i >= 0; i--) {
        if (this.hasRunKey(this.runs[i], key)) {
          keyed = this.runs[i];
          break;
        }
      }
      if (keyed) {
        const cur = this.current();
        // 只有快照头、没有 OnBegin 的恢复日志会先由 hero 事件建一个匿名 run。
        // 若稳定键已存在，把这个瞬时匿名 run 合回原轮次，避免重放留下空重复轮次。
        if (cur && cur !== keyed && !cur.runKey && cur.deck === undefined && !cur.redrafting) {
          if (cur.heroCardId) keyed.heroCardId = cur.heroCardId;
          if (cur.picks.length) keyed.picks.push(...cur.picks);
          const curIndex = this.runs.indexOf(cur);
          if (curIndex >= 0) this.runs.splice(curIndex, 1);
        }
        this.stagingRunId = keyed.id;
      } else {
        const cur = this.current();
        const relatedKey = relatedRunKey?.trim();
        const related = relatedKey
          ? this.runs.find((run) => this.hasRunKey(run, relatedKey))
          : undefined;
        if (related) {
          if (!this.hasRunKey(related, key)) {
            related.runKeyAliases = [...(related.runKeyAliases ?? []), key];
            this.persist();
          }
          this.stagingRunId = related.id;
        } else if (cur && !cur.runKey) {
          cur.runKey = key;
          this.stagingRunId = cur.id;
          this.persist();
        } else if (!cur) {
          this.stagingRunId = this.beginRun(key, ts).id;
        } else if (!this.hasRunKey(cur, key)) {
          // 无 parser 同轮关联证据的新 key 必须新建轮次，不能污染当前 run 的 alias。
          this.stagingRunId = this.beginRun(key, ts).id;
        }
      }
    }
    if (!this.stagingRunId) this.stagingRunId = this.current()?.id ?? null;
    this.staging = [];
    this.flushPendingQueuedDecks();
  }

  /** 追加快照中的一张牌 */
  addContains(cardId: string): void {
    if (!this.staging) this.staging = [];
    const safeCardId = String(cardId ?? '').slice(0, 128);
    if (safeCardId && this.staging.length < 100) this.staging.push(safeCardId);
  }

  /**
   * 显式结束当前 contains 批次并写入权威牌集。
   * 重抽：整表替换（空批次会清空旧 deck/picks），并结束 redrafting。
   * 非重抽：按 mergeArenaSnapshotCounts 合并——空快照保留旧牌组；非空则张数只升不降、不删未列出的牌
   * （contains 往往缺套牌包复份，26 行不得把 30 张权威牌组压短）。合并语义只在这条路径使用（X-01）。
   */
  finishContains(): void {
    if (this.staging === null) return;
    const ids = this.staging;
    this.staging = null;
    const stagingTs = this.stagingTs;
    this.stagingTs = undefined;
    const run = this.stagingRunId
      ? this.runs.find((item) => item.id === this.stagingRunId)
      : undefined;
    if (run && !this.modeRunIds.includes(run.id)) this.modeRunIds.push(run.id);
    this.stagingRunId = null;
    // 日志快照是权威来源：没有可绑定的轮次时兜底新建（内存侧车路径不建轮，见 A-01）。
    // 目标轮次与 applyAuthoritativeCardIds 同口径（绑定轮 → current → 兜底新建）：重抽期整表替换，否则合并。
    const replace = !!(run ?? this.current())?.redrafting;
    this.applyAuthoritativeCardIds(ids, {
      run,
      ts: stagingTs,
      clearRedrafting: true,
      createRun: true,
      replace,
    });
    this.flushPendingQueuedDecks();
  }

  /**
   * 用权威 cardId 列表（侧车 slots / 开局码 / 日志 contains）写入当前 run 的 deck，
   * 并按数量对齐 picks。返回是否写入。
   * replace 默认 true：整表替换，错一帧下一帧即纠正（X-01）；只有 finishContains 的非重抽
   * contains 快照显式传 replace:false 走 mergeArenaSnapshotCounts 合并。
   * 默认不新建轮次（A-01：侧车每帧调用，无进行中轮次时建幽灵轮会截胡后续 addPick）；
   * 只有日志快照路径显式传 createRun 才兜底建轮。
   */
  applyAuthoritativeCardIds(
    ids: readonly string[],
    opts?: {
      run?: ArenaRun;
      ts?: number;
      clearRedrafting?: boolean;
      createRun?: boolean;
      replace?: boolean;
    },
  ): boolean {
    let run = opts?.run;
    if (!run) run = this.current();
    if (!run) {
      if (!opts?.createRun) return false;
      run = this.appendRun(undefined, opts?.ts);
    }
    const safeIds = ids
      .map((id) => String(id ?? '').slice(0, 128))
      .filter(Boolean)
      .slice(0, 100);
    const incoming = new Map<string, number>();
    for (const id of safeIds) incoming.set(id, (incoming.get(id) ?? 0) + 1);
    const replace = opts?.replace ?? true;
    const counts = mergeArenaSnapshotCounts(incoming, run.deck, replace);
    const nextDeck = [...counts.entries()].map(([cardId, count]) => ({ cardId, count }));
    const prevFp = (run.deck ?? []).map((d) => `${d.cardId}x${d.count}`).join('|');
    const nextFp = nextDeck.map((d) => `${d.cardId}x${d.count}`).join('|');
    // 快照是权威牌集：按数量裁掉不在牌集中的 picks，再把缺失的补到尾部。
    const budget = new Map(counts);
    const nextPicks = run.picks.filter((p) => {
      const left = budget.get(p.cardId) ?? 0;
      if (left <= 0) return false;
      budget.set(p.cardId, left - 1);
      return true;
    });
    for (const [cardId, left] of budget) {
      for (let i = 0; i < left && nextPicks.length < 100; i++) {
        nextPicks.push({ cardId, name: '' });
      }
    }
    const picksSame =
      nextPicks.length === run.picks.length &&
      nextPicks.every((p, i) => p.cardId === run!.picks[i]?.cardId);
    const clearedRedraft = opts?.clearRedrafting !== false && !!run.redrafting;
    if (prevFp === nextFp && picksSame && !clearedRedraft) return false;
    run.deck = nextDeck;
    run.picks = nextPicks;
    if (clearedRedraft) delete run.redrafting;
    this.persist();
    return true;
  }

  /** 按 Firestone slots（cardId×count）写入权威牌集；默认整表替换（见 applyAuthoritativeCardIds）。 */
  applyAuthoritativeSlots(
    slots: readonly { cardId: string; count: number }[],
    opts?: { clearRedrafting?: boolean; run?: ArenaRun; replace?: boolean },
  ): boolean {
    const ids: string[] = [];
    for (const s of slots) {
      const id = String(s.cardId ?? '').slice(0, 128);
      if (!id) continue;
      const n = Math.max(0, Math.min(30, Math.floor(s.count)));
      for (let i = 0; i < n && ids.length < 100; i++) ids.push(id);
    }
    return this.applyAuthoritativeCardIds(ids, {
      clearRedrafting: opts?.clearRedrafting,
      run: opts?.run,
      replace: opts?.replace,
    });
  }

  /**
   * Decks.log「Starting Arena Game With Deck」：按 Draft Deck ID 整表写入匹配轮次。
   * 轮次尚未出现时先挂起，beginRun / 快照绑定后再冲刷。返回是否有写入
   * （被重抽守卫丢弃的陈旧开局码返回 false，且不再挂起）。
   */
  /**
   * 记下某个 Draft Deck ID 排队时用的开局卡组码（D3）。只存码，不解牌——
   * 因此卡库未就绪、一次性修复重放时都能用。轮次尚未出现时挂起，beginRun 后冲刷。
   * 返回是否真的写进了某一轮。
   */
  noteQueuedArenaDeckCode(deckId: string, code: string): boolean {
    const id = String(deckId ?? '').trim();
    const deckCode = String(code ?? '').trim();
    if (!id || !deckCode) return false;
    this.pendingQueuedCodes.set(id, deckCode);
    if (this.pendingQueuedCodes.size > MAX_PENDING_QUEUED_CODES) {
      this.pendingQueuedCodes.delete(this.pendingQueuedCodes.keys().next().value!);
    }
    return this.flushPendingQueuedCodes();
  }

  /** 把挂起的开局码落到对应轮次；同一码不重复追加，超过上限丢最旧。 */
  private flushPendingQueuedCodes(): boolean {
    if (this.pendingQueuedCodes.size === 0) return false;
    let any = false;
    for (const [deckId, code] of [...this.pendingQueuedCodes]) {
      const key = `draft:${deckId}`;
      let run: ArenaRun | undefined;
      for (let i = this.runs.length - 1; i >= 0; i--) {
        if (this.hasRunKey(this.runs[i]!, key)) {
          run = this.runs[i];
          break;
        }
      }
      if (!run) continue;
      this.pendingQueuedCodes.delete(deckId);
      const codes = run.deckCodes ?? [];
      if (codes.includes(code)) continue;
      codes.push(code);
      run.deckCodes = codes.slice(-ARENA_RUN_MAX_DECK_CODES);
      any = true;
    }
    if (any) this.persist();
    return any;
  }

  applyQueuedArenaDeck(
    deckId: string,
    slots: readonly { cardId: string; count: number }[],
  ): boolean {
    const id = String(deckId ?? '').trim();
    if (!id || !slots.length) return false;
    this.pendingQueuedSlots.set(id, [...slots]);
    return this.flushPendingQueuedDecks();
  }

  /**
   * 把已解出的开局码牌集整表落到 `draft:<Deck ID>` 轮次。
   * - 含已结束轮：重启后 Arena.log 整文件重放先把历史轮收敛成 26 张（contains 缺复份），
   *   Decks.log 随后补到 30；deckId → `draft:<id>` 精确定位，不会跨轮污染。
   * - run.redrafting 期间保持挂起，等重抽快照落地后再冲刷。
   * - 重抽守卫（X-01）：轮次重抽过且已有牌组时，开局码必须按张数覆盖当前牌组
   *   （只允许补复份 / 补全）；否则是重抽前的陈旧开局码（catchup 顺序 Arena.log → Decks.log、
   *   卡库晚就绪后冲刷都会晚到），直接丢弃，不得把换掉的牌加回来。
   */
  flushPendingQueuedDecks(): boolean {
    // 开局码与牌集来自同一条 Decks.log 记录，冲刷时机一致（beginRun / 绑定后）
    const codesWritten = this.flushPendingQueuedCodes();
    if (this.pendingQueuedSlots.size === 0) return codesWritten;
    let any = false;
    for (const [deckId, slots] of [...this.pendingQueuedSlots]) {
      const key = `draft:${deckId}`;
      let run: ArenaRun | undefined;
      for (let i = this.runs.length - 1; i >= 0; i--) {
        if (this.hasRunKey(this.runs[i]!, key)) {
          run = this.runs[i];
          break;
        }
      }
      if (!run || run.redrafting) continue;
      this.pendingQueuedSlots.delete(deckId);
      if (run.redrafted && run.deck?.length && !deckstringCoversDeck(slots, run.deck)) continue;
      if (this.applyAuthoritativeSlots(slots, { run, clearRedrafting: false, replace: true })) {
        any = true;
      }
    }
    return any || codesWritten;
  }

  /** 最近一次 clearCompletedRuns 的备份失败原因；成功或从未清理时 undefined。 */
  lastClearError: string | undefined;

  /**
   * 移除已结束轮次的历史记录（保留进行中）；返回删除条数。
   * 破坏性操作：先把当前全量写到 `<file>.pre-clear-<ts>.json`，备份失败即放弃（返回 0，
   * lastClearError 透出原因），绝不在无备份的情况下删数据（§3.1）。
   */
  clearCompletedRuns(): number {
    this.lastClearError = undefined;
    const doomed = this.runs.filter((r) => !!r.done).length;
    if (doomed === 0) return 0;
    try {
      writeJsonAtomic(arenaPreClearBackupFile(this.file, this.now()), { runs: this.runs }, 1);
    } catch (err) {
      this.lastClearError = err instanceof Error ? err.message : String(err);
      console.warn(
        '[arena] clearCompletedRuns: backup failed, nothing removed:',
        this.lastClearError,
      );
      return 0;
    }
    const before = this.runs.length;
    this.runs = this.runs.filter((r) => !r.done);
    const removed = before - this.runs.length;
    if (removed > 0) this.persist();
    return removed;
  }

  /** 立即同步写盘并取消防抖；测试与进程退出时调用 */
  flush(): boolean {
    this.commitLegendaryBrowse();
    this.finishContains();
    if (this.persistTimer) {
      clearTimeout(this.persistTimer);
      this.persistTimer = null;
    }
    if (!this.dirty) return true;
    return this.writeNow();
  }

  private persist(): void {
    this.dirty = true;
    if (this.persistDebounceMs <= 0) {
      this.writeNow();
      return;
    }
    if (this.persistTimer) return;
    this.persistTimer = setTimeout(() => {
      this.persistTimer = null;
      this.writeNow();
    }, this.persistDebounceMs);
    this.persistTimer.unref?.();
  }

  private writeNow(): boolean {
    // 未成功加载原存档、或损坏档案没能留下备份时，禁止以空/部分内存覆盖它（P2-15）；
    // 留待下次启动恢复，用户也还能从原文件 / .corrupt-<ts> 里捞回历史轮次。
    if (this.loadFailed || this.snapshotUnprotected) return false;
    try {
      writeJsonAtomic(this.file, { runs: this.runs }, 1);
      this.dirty = false;
      this.clearIssue('persist-failed');
      this.persistWarned = false;
      return true;
    } catch (error) {
      // P2-16：写盘失败此前只留一个内存标志，状态页完全看不到。
      this.dirty = true;
      this.noteIssue({ kind: 'persist-failed', detail: errorText(error) });
      if (!this.persistWarned) {
        this.persistWarned = true;
        console.warn('[arena] persist failed:', errorText(error));
      }
      return false;
    }
  }
}
