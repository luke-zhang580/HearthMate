import * as fs from 'node:fs';
import { readTextFileWithRetry, writeJsonAtomic } from './fsSafe';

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
  /** 权威牌集快照（来自最近一次 OnChoicesAndContents 完整重放；重抽后整体替换） */
  deck?: { cardId: string; count: number }[];
  /** 地下竞技场重抽进行中（OnRedraftBegin 置位；下一次快照替换牌集时清除） */
  redrafting?: boolean;
  mode?: 'normal' | 'underground';
  done?: boolean;
}

function newId(): string {
  return Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
}

/** 轮抽记录滚动上限（随使用无限增长，而非卡池封顶） */
export const MAX_ARENA_RUNS = 500;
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
    ...(typeof value.heroCardId === 'string'
      ? { heroCardId: value.heroCardId.slice(0, 128) }
      : {}),
    picks,
    ...(deck ? { deck } : {}),
    ...(value.redrafting === true ? { redrafting: true } : {}),
    ...(value.mode === 'normal' || value.mode === 'underground' ? { mode: value.mode } : {}),
    ...(value.done === true ? { done: true } : {}),
  };
}

/** run 数组可能为“当前项置尾”的操作顺序；统计窗口必须按真实开始时间计算。 */
export function sortArenaRunsChronologically(runs: readonly ArenaRun[]): ArenaRun[] {
  return [...runs].sort((a, b) => a.startTs - b.startTs || a.id.localeCompare(b.id));
}

export type ArenaMode = 'normal' | 'underground';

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

export function arenaModeShouldApplyOnMatch(catchup: boolean): boolean {
  return !catchup;
}

export function arenaModeDidChange(changed: boolean): boolean {
  return changed;
}

export function arenaFlushOk(ok: boolean): boolean {
  return ok;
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

export function arenaRunsNewestFirst<T>(rows: T[]): T[] {
  return rows.reverse();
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

export function arenaRunPickRows<T>(opts: {
  picks: readonly { cardId: string; name: string }[];
  deck: readonly { cardId: string; count: number }[] | undefined;
  rowOf: (cardId: string, nameHint: string) => T;
}): T[] {
  if (opts.picks.length) return opts.picks.map((p) => opts.rowOf(p.cardId, p.name));
  return (opts.deck ?? []).flatMap((d) =>
    Array.from({ length: Math.max(0, d.count) }, () => opts.rowOf(d.cardId, '')),
  );
}

export function arenaPickDisplayName(
  nameHint: string,
  cardName: string | undefined,
  cardId: string,
): string {
  return nameHint || cardName || cardId;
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

/**
 * 把时间窗内的竞技场对局记到一轮：普通/地下不可互相回退；
 * 窗口里出现两种模式且 run 未标明时，不记 W/L。
 */
export function arenaRunWindowRecord(
  startTs: number,
  nextStartTs: number,
  storedMode: ArenaMode | undefined,
  matches: readonly { ts: number; gameType?: string; result: string }[],
): { wins: number; losses: number; observedMode?: ArenaMode } {
  const windowMatches = matches.filter((m) => m.ts >= startTs && m.ts < nextStartTs);
  const inferred = new Set<ArenaMode>();
  for (const m of windowMatches) {
    const mode = arenaModeFromGameType(m.gameType ?? '');
    if (mode) inferred.add(mode);
  }
  const observedMode = storedMode ?? (inferred.size === 1 ? [...inferred][0] : undefined);
  let wins = 0;
  let losses = 0;
  for (const m of windowMatches) {
    const matchMode = arenaModeFromGameType(m.gameType ?? '');
    if (!observedMode || matchMode !== observedMode) continue;
    if (m.result === 'WON') wins++;
    else if (m.result === 'LOST') losses++;
  }
  return { wins, losses, observedMode };
}

/** 竞技场轮抽记录（arena.json） */
export class ArenaStore {
  /** 本进程最近一次内存读到的三选一评分；选秀中途短暂读空时回放，不落盘。 */
  private _liveOffer?: import('./arenaPickScore').ArenaOfferVM;

  liveOffer(): import('./arenaPickScore').ArenaOfferVM | undefined {
    return this._liveOffer;
  }

  setLiveOffer(offer: import('./arenaPickScore').ArenaOfferVM | undefined): void {
    this._liveOffer = offer;
  }

  private runs: ArenaRun[] = [];
  /** OnChoicesAndContents 快照暂存；null 表示没有批次，[] 表示权威空快照 */
  private staging: string[] | null = null;
  /** 当前快照明确绑定的 run；不能借用 current()，延迟旧快照不得切走活跃新轮。 */
  private stagingRunId: string | null = null;
  /** 当前快照批次的日志时间；finishContains 兜底新建 run 时作 startTs */
  private stagingTs: number | undefined;
  /** 已提交快照等待 mode 按日志顺序消费的 run；同一 run 的重复快照只排一次。 */
  private modeRunIds: string[] = [];
  /** 相邻 IN_REWARDS→NO_ACTIVE_DRAFT 属于同一结束边沿，不能消费两个 run。 */
  private lastModeSignal: string | undefined;
  private dirty = false;
  private loadFailed = false;
  private persistTimer: ReturnType<typeof setTimeout> | null = null;
  private persistDebounceMs: number;
  private readonly onProcessExit = (): void => {
    this.flush();
  };

  private noteRunActivity(): void {
    this.lastModeSignal = undefined;
  }

  constructor(private file: string, opts?: { persistDebounceMs?: number }) {
    this.persistDebounceMs = opts?.persistDebounceMs ?? DEFAULT_PERSIST_DEBOUNCE_MS;
    if (fs.existsSync(file)) {
      let text: string | undefined;
      try {
        text = readTextFileWithRetry(file);
      } catch {
        // 瞬时/持续 I/O 故障不等于 JSON 损坏；不得改名合法存档。
        this.loadFailed = true;
      }
      if (text !== undefined) {
        try {
          const raw = JSON.parse(text);
          if (Array.isArray(raw?.runs) || Array.isArray(raw)) {
            // 兼容旧版"裸数组"与新版 {runs} 两种格式
            const candidates: unknown[] = Array.isArray(raw?.runs) ? raw.runs : raw;
            this.runs = candidates
              .map(sanitizeArenaRun)
              .filter((run): run is ArenaRun => run !== null);
            if (this.runs.length > MAX_ARENA_RUNS) this.runs = this.runs.slice(-MAX_ARENA_RUNS);
            if (this.runs.length !== candidates.length) {
              if (this.copyCorrupt()) {
                try {
                  writeJsonAtomic(this.file, { runs: this.runs }, 1);
                } catch {
                  /* 原文件仍在；内存继续使用通过校验的项目 */
                }
              }
            }
          } else {
            this.backupCorrupt();
          }
        } catch {
          this.runs = [];
          this.backupCorrupt();
        }
      }
    }
    // 进程退出前同步落盘（main 无法改时的兜底）；exit 回调必须同步
    process.on('exit', this.onProcessExit);
  }

  /** 冲刷并注销 exit 钩子（测试/多实例场景防监听器堆积；生产单例可不调） */
  dispose(): void {
    this.flush();
    process.off('exit', this.onProcessExit);
  }

  /** 损坏档案改名备份（不阻断启动），便于用户/排查找回数据 */
  private backupCorrupt(): void {
    try {
      if (fs.existsSync(this.file)) {
        fs.renameSync(this.file, `${this.file}.corrupt-${Date.now()}`);
      }
    } catch {
      /* 备份失败不阻断 */
    }
  }

  /** 部分记录损坏时先复制备份；原文件保留到净化后的原子写成功。 */
  private copyCorrupt(): boolean {
    try {
      if (fs.existsSync(this.file)) {
        fs.copyFileSync(this.file, `${this.file}.corrupt-${Date.now()}`);
      }
      return true;
    } catch {
      // 没有可恢复副本时绝不覆盖原始坏档。
      return false;
    }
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
   */
  beginRun(runKey?: string, ts?: number): ArenaRun {
    this.noteRunActivity();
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
        if (found !== this.runs.length - 1) {
          this.runs.splice(found, 1);
          this.runs.push(run);
          changed = true;
        }
        if (changed) this.persist();
        return run;
      }
    }
    const cur = this.current();
    if (cur) {
      cur.done = true;
    }
    const run = this.appendRun(key, ts);
    this.persist();
    return run;
  }

  /** 当前 run 结束（IN_REWARDS / NO_ACTIVE_DRAFT） */
  markDone(mode?: string): void {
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
    const run = pendingRunId
      ? this.runs.find((item) => item.id === pendingRunId)
      : this.current();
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
    let run = this.current();
    if (!run) run = this.beginRun(undefined, ts);
    const safeCardId = String(cardId ?? '').slice(0, 128);
    if (!safeCardId || run.picks.length >= 100) return;
    run.picks.push({ cardId: safeCardId, name: String(name ?? '').slice(0, 500) });
    this.persist();
  }

  /** 重抽开始（OnRedraftBegin）：当前 run 显式置位；快照替换牌集时自动清除 */
  beginRedraft(ts?: number): void {
    this.noteRunActivity();
    this.finishContains();
    let run = this.current();
    if (!run) run = this.beginRun(undefined, ts);
    run.mode = 'underground';
    if (run.redrafting) {
      this.persist();
      return;
    }
    run.redrafting = true;
    this.persist();
  }

  setCurrentMode(mode: 'normal' | 'underground', matchTs?: number): boolean {
    const run = this.current();
    if (
      !run ||
      run.mode === mode ||
      (matchTs != null && (!Number.isFinite(matchTs) || matchTs < run.startTs))
    ) {
      return false;
    }
    run.mode = mode;
    this.persist();
    return true;
  }

  /** UI 显式选择当前/历史轮次模式；以 run id 定位，避免异步点击误改后来新建的轮次。 */
  setRunMode(runId: string, mode: 'normal' | 'underground'): boolean {
    const run = this.runs.find((item) => item.id === runId);
    if (!run || run.mode === mode) return false;
    run.mode = mode;
    this.persist();
    return true;
  }

  /**
   * 开始一批牌集快照（OnChoicesAndContents）。
   * 新批次会显式提交上一批；可选 runKey 供调用方把仅有快照的恢复日志绑定到稳定轮次。
   * ts = 日志事件时间（本批兜底新建 run 时作 startTs）。
   */
  beginContains(runKey?: string, relatedRunKey?: string, ts?: number): void {
    this.noteRunActivity();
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
  }

  /** 追加快照中的一张牌 */
  addContains(cardId: string): void {
    if (!this.staging) this.staging = [];
    const safeCardId = String(cardId ?? '').slice(0, 128);
    if (safeCardId && this.staging.length < 100) this.staging.push(safeCardId);
  }

  /**
   * 显式结束当前 contains 批次并整体替换权威牌集。
   * 空批次同样有效：它会清空旧 deck/picks，并结束 redrafting。
   */
  finishContains(): void {
    if (this.staging === null) return;
    const ids = this.staging;
    this.staging = null;
    const stagingTs = this.stagingTs;
    this.stagingTs = undefined;
    let run = this.stagingRunId
      ? this.runs.find((item) => item.id === this.stagingRunId)
      : undefined;
    if (run && !this.modeRunIds.includes(run.id)) this.modeRunIds.push(run.id);
    this.stagingRunId = null;
    if (!run) run = this.current();
    if (!run) run = this.appendRun(undefined, stagingTs);
    const counts = new Map<string, number>();
    for (const id of ids) counts.set(id, (counts.get(id) ?? 0) + 1);
    run.deck = [...counts.entries()].map(([cardId, count]) => ({ cardId, count }));
    // 快照是服务端权威牌集：正常恢复重放必然包含全部已选牌（裁剪无损），
    // 只有地下竞技场重抽（redraft）会让 picks 里的牌不在快照——按数量裁掉，
    // 避免被重抽移除的牌残留在选牌历史里（OnRedraftBegin 信号不经过本 store）。
    const budget = new Map(counts);
    run.picks = run.picks.filter((p) => {
      const left = budget.get(p.cardId) ?? 0;
      if (left <= 0) return false;
      budget.set(p.cardId, left - 1);
      return true;
    });
    // 恢复日志可能只有最终权威快照、缺少部分 pick 事件；保留已知 pick 顺序，
    // 再把快照中缺失的牌补到尾部，确保 UI 不丢最终牌集。
    for (const [cardId, left] of budget) {
      for (let i = 0; i < left && run.picks.length < 100; i++) {
        run.picks.push({ cardId, name: '' });
      }
    }
    // 新快照即重抽后的权威牌集：重抽进行中标记随之解除
    if (run.redrafting) delete run.redrafting;
    this.persist();
  }

  /** 立即同步写盘并取消防抖；测试与进程退出时调用 */
  flush(): boolean {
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
    // 未成功加载原存档时禁止以空/部分内存覆盖它；留待下次启动恢复。
    if (this.loadFailed) return false;
    try {
      writeJsonAtomic(this.file, { runs: this.runs }, 1);
      this.dirty = false;
      return true;
    } catch {
      this.dirty = true;
      return false;
    }
  }
}
