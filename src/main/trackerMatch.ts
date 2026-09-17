/**
 * 战绩：日志时间锚定、MatchRecord 组装、落库失败的受控重试队列。
 * 重试队列字段仍在 Tracker 上（dispose / flushPersistence 走这里冲刷）。
 * 队列策略（限次 / 限长 / 永久失败 / spill 重投）见 pendingMatches.ts。
 */
import * as path from 'node:path';
import type { CardsDb } from './cards';
import { compareCardName } from './collate';
import type { BgSession, ConstructedSession } from './gameSession';
import type { MatchRecord } from './types';
import { snapshotBgBoardExport } from './bgBoardIo';
import type { BgOps } from './trackerBg';
import {
  classifyMatchWriteFailure,
  pendingMatchKey,
  type FailedMatchReason,
  type FailedMatchWrite,
  type MatchDeliverOutcome,
  type PendingMatchSpill,
  type PendingMatchWrite,
} from './pendingMatches';

export interface MatchHost {
  cs: ConstructedSession;
  bg: BgSession;
  bgOps: BgOps;
  cardsDb: CardsDb;
  readonly catchup: boolean;
  readonly logSessionKey: string;
  readonly logSessionAnchorTs: number;
  readonly activeCode: string | null;
  readonly activeName: string;
  readonly gameStartWall: number;
  readonly matchRetryMs: number;
  readonly maxPendingMatchWrites: number;
  readonly maxMatchWriteAttempts: number;
  pendingMatchWrites: PendingMatchWrite[];
  failedMatchWrites: FailedMatchWrite[];
  matchRetryTimer: ReturnType<typeof setTimeout> | null;
  matchRetryAttempt: number;
  matchSpill: PendingMatchSpill | null;
  matchSpillError: string | undefined;
  onMatch(m: MatchRecord, context: { catchup: boolean }): void;
  classOfPlayer(pid: number): string | undefined;
  resolveOppPid(candidates?: number[]): number;
}

export class MatchOps {
  constructor(private readonly host: MatchHost) {}

  private get cs() {
    return this.host.cs;
  }
  private get bg() {
    return this.host.bg;
  }
  private get bgOps() {
    return this.host.bgOps;
  }
  private get cardsDb() {
    return this.host.cardsDb;
  }
  private get catchup() {
    return this.host.catchup;
  }
  private get logSessionKey() {
    return this.host.logSessionKey;
  }
  private get logSessionAnchorTs() {
    return this.host.logSessionAnchorTs;
  }
  private get activeCode() {
    return this.host.activeCode;
  }
  private get activeName() {
    return this.host.activeName;
  }
  private get gameStartWall() {
    return this.host.gameStartWall;
  }
  private get matchRetryMs() {
    return this.host.matchRetryMs;
  }
  private get pendingMatchWrites() {
    return this.host.pendingMatchWrites;
  }
  private set pendingMatchWrites(v: PendingMatchWrite[]) {
    this.host.pendingMatchWrites = v;
  }
  private get failedMatchWrites() {
    return this.host.failedMatchWrites;
  }
  private get matchRetryTimer() {
    return this.host.matchRetryTimer;
  }
  private set matchRetryTimer(v: ReturnType<typeof setTimeout> | null) {
    this.host.matchRetryTimer = v;
  }
  private get matchRetryAttempt() {
    return this.host.matchRetryAttempt;
  }
  private set matchRetryAttempt(v: number) {
    this.host.matchRetryAttempt = v;
  }
  private onMatch(record: MatchRecord, context: { catchup: boolean }) {
    this.host.onMatch(record, context);
  }
  private classOfPlayer(pid: number) {
    return this.host.classOfPlayer(pid);
  }
  private resolveOppPid(candidates?: number[]) {
    return this.host.resolveOppPid(candidates);
  }

  /**
   * 投递一次：ok=已落库；retry=瞬时失败可重试；permanent=记录非法或重试耗尽（已进 failed）。
   * attemptsSoFar 为本条此前已尝试次数（用于限次）。
   */
  deliverMatch(
    record: MatchRecord,
    context: { catchup: boolean },
    attemptsSoFar = 0,
  ): MatchDeliverOutcome {
    try {
      this.onMatch(record, context);
      return 'ok';
    } catch (err) {
      const verdict = classifyMatchWriteFailure(
        err,
        attemptsSoFar,
        this.host.maxMatchWriteAttempts,
      );
      if (verdict.outcome === 'permanent') {
        console.warn(`[tracker] persist match: giving up (${verdict.reason})`, err);
        this.noteFailedMatch(record, verdict.reason ?? 'invalid');
        return 'permanent';
      }
      console.warn('[tracker] persist match (will retry)', err);
      return 'retry';
    }
  }

  /** 进入受控重试队列：按 sourceKey 去重、限长（溢出最旧转 failed）。 */
  queueMatchWrite(record: MatchRecord, context: { catchup: boolean }, attempts = 1): void {
    const key = pendingMatchKey(record);
    const existing = this.pendingMatchWrites.find((item) => pendingMatchKey(item.record) === key);
    if (existing) {
      existing.attempts = Math.max(existing.attempts, attempts);
    } else {
      this.pendingMatchWrites.push({ record, context, attempts });
      while (this.pendingMatchWrites.length > this.host.maxPendingMatchWrites) {
        const dropped = this.pendingMatchWrites.shift();
        if (dropped) this.noteFailedMatch(dropped.record, 'overflow');
      }
    }
    this.scheduleMatchRetry();
  }

  private noteFailedMatch(record: MatchRecord, reason: FailedMatchReason): void {
    const key = pendingMatchKey(record);
    if (this.failedMatchWrites.some((item) => pendingMatchKey(item.record) === key)) return;
    this.failedMatchWrites.push({ record, reason, at: Date.now() });
  }

  private scheduleMatchRetry(): void {
    if (this.matchRetryTimer || this.pendingMatchWrites.length === 0) return;
    this.matchRetryTimer = setTimeout(
      () => {
        this.matchRetryTimer = null;
        this.flushPendingMatchWrites(true);
      },
      Math.max(1, this.matchRetryMs * 2 ** Math.min(this.matchRetryAttempt, 5)),
    );
    this.matchRetryTimer.unref?.();
  }

  flushPendingMatchWrites(reschedule: boolean): void {
    if (this.matchRetryTimer) {
      clearTimeout(this.matchRetryTimer);
      this.matchRetryTimer = null;
    }
    if (!this.pendingMatchWrites.length) return;
    const pending = this.pendingMatchWrites;
    this.pendingMatchWrites = [];
    for (const item of pending) {
      const outcome = this.deliverMatch(item.record, item.context, item.attempts);
      if (outcome === 'retry') {
        item.attempts++;
        this.pendingMatchWrites.push(item);
      }
    }
    if (this.pendingMatchWrites.length) this.matchRetryAttempt++;
    else this.matchRetryAttempt = 0;
    if (reschedule) this.scheduleMatchRetry();
  }

  /**
   * 退出 / 显式冲刷：先再投一次，仍失败的连同 failed 列表写入 spill 文件。
   * 写失败（含本次启动读盘失败后的拒写，P1-1）只记 matchSpillError 透出状态页——
   * 退出路径无法再做别的，但绝不会为了「写干净」去覆盖 / 删除读不动的原文件。
   */
  /** 退出 / 显式冲刷。成功或无需 spill 返回 undefined；写失败返回错误串。 */
  spillPendingMatchWrites(): string | undefined {
    this.flushPendingMatchWrites(false);
    const spill = this.host.matchSpill;
    if (!spill) return undefined;
    const error = spill.write(this.pendingMatchWrites, this.failedMatchWrites);
    if (error) console.warn('[tracker] spill pending matches failed:', error);
    this.host.matchSpillError = error;
    return error;
  }

  /**
   * 丢弃内存里全部挂起写入（X-04，「手动清除战绩」成功后调用）：
   * 取消重投定时器、清空 pending / failed 两队列、重置退避计数。
   * MatchStore.clearAll 只清磁盘 pending-matches.json；若内存队列不动，下一次重投 /
   * 退出 spill 会把刚清掉的对局重新 append 回空库、状态页「挂起战绩 N」也不变。
   * 之后 spillPendingMatchWrites() 写出的是空的 v1 结构（PendingMatchSpill.write 对空队列
   * 不会保留旧内容，也不删文件）。只清队列本身，不清 matchSpillError——那是 spill 文件
   * 读写故障的诊断信息，与队列内容无关。调用方必须保证已完成磁盘备份（clearAll 成功之后）。
   */
  discardPendingMatchWrites(): void {
    if (this.matchRetryTimer) {
      clearTimeout(this.matchRetryTimer);
      this.matchRetryTimer = null;
    }
    this.pendingMatchWrites = [];
    this.failedMatchWrites.length = 0;
    this.matchRetryAttempt = 0;
  }

  /** 启动重投：读取上次退出 spill 的队列，按原 attempts 继续限次重试。 */
  replayPendingMatchSpill(): void {
    const spill = this.host.matchSpill;
    if (!spill) return;
    const { pending, failed, error } = spill.read();
    this.host.matchSpillError = error;
    for (const item of failed) {
      if (
        !this.failedMatchWrites.some(
          (f) => pendingMatchKey(f.record) === pendingMatchKey(item.record),
        )
      ) {
        this.failedMatchWrites.push(item);
      }
    }
    // 重投一律按 catchup 语义：不重放竞技场模式切换等实时副作用。
    for (const item of pending) {
      this.queueMatchWrite(item.record, { catchup: true }, item.attempts);
    }
    if (this.pendingMatchWrites.length) {
      if (this.matchRetryTimer) {
        clearTimeout(this.matchRetryTimer);
        this.matchRetryTimer = null;
      }
      this.flushPendingMatchWrites(true);
    }
    // 已消费的 spill 立即回写（成功投递的不再留在磁盘；失败的保留待下次）。
    // 读失败时 spill 自身会拒写（P1-1）；此处保留更具体的读错误原文透出给状态页。
    const writeError = spill.write(this.pendingMatchWrites, this.failedMatchWrites);
    if (writeError) this.host.matchSpillError = error ?? writeError;
  }

  pendingMatchWritesVM(): { retrying: number; failed: number; spillError?: string } | undefined {
    const retrying = this.pendingMatchWrites.length;
    const failed = this.failedMatchWrites.length;
    const spillError = this.host.matchSpillError;
    if (!retrying && !failed && !spillError) return undefined;
    return { retrying, failed, ...(spillError ? { spillError } : {}) };
  }

  /** 把已打牌 Map 转成战绩条目（name 在记录时刻从卡库补齐） */
  playedList(map: Map<string, number>): { cardId: string; name: string; count: number }[] {
    // 每张牌只查一次卡库（T-06）：排序用的费用随条目暂存，输出形状不变。
    const list = [...map.entries()].map(([cardId, count]) => {
      const card = this.cardsDb.get(cardId);
      return { cardId, name: card?.name ?? cardId, count, cost: card?.cost ?? 0 };
    });
    // count 降序，同 count 按费用再按名
    list.sort((a, b) => b.count - a.count || a.cost - b.cost || compareCardName(a.name, b.name));
    return list.map(({ cardId, name, count }) => ({ cardId, name, count }));
  }

  logTimestamp(logTime?: string): number | undefined {
    const time = /^(\d{1,2}):(\d{2}):(\d{2})(?:\.(\d+))?$/.exec(logTime ?? '');
    if (!time) return undefined;
    // 实时会话可持续跨日，初始化时的 Power.log mtime 会逐渐过期；实时行必须锚到当前墙钟。
    // catchup 才使用读取时的文件 mtime，以保证重启后同一日志仍得到稳定日期。
    let anchor = this.catchup ? this.logSessionAnchorTs : Date.now();
    if (!anchor && this.logSessionKey) {
      const date = /(20\d{2})[_-](\d{2})[_-](\d{2})/.exec(
        path.basename(path.normalize(this.logSessionKey)),
      );
      if (date) {
        anchor = new Date(Number(date[1]), Number(date[2]) - 1, Number(date[3]), 12).getTime();
      }
    }
    if (!anchor) return undefined;
    const base = new Date(anchor);
    const millis = Number(`0.${time[4] ?? '0'}`) * 1000;
    let candidate = new Date(
      base.getFullYear(),
      base.getMonth(),
      base.getDate(),
      Number(time[1]),
      Number(time[2]),
      Number(time[3]),
      Math.floor(millis),
    ).getTime();
    // 文件最后写入刚过午夜时，前一晚 23:xx 的 CREATE_GAME 应归到前一天。
    if (candidate > anchor + 6 * 60 * 60 * 1000) candidate -= 24 * 60 * 60 * 1000;
    return candidate;
  }

  buildMatchRecord(
    result: string,
    turns: number,
    recordedAt?: number,
    durationOverrideSec?: number,
  ): MatchRecord {
    const now = Date.now();
    const rec: MatchRecord = {
      ts: recordedAt ?? now,
      ...(this.cs.matchSourceKey ? { sourceKey: this.cs.matchSourceKey } : {}),
      gameType: this.cs.meta.gameType,
      formatType: this.cs.meta.formatType,
      scenarioId: this.cs.meta.scenarioId,
      myClass: this.classOfPlayer(this.cs.myPlayerId),
      oppClass: this.classOfPlayer(this.resolveOppPid()),
      myName: this.cs.myName,
      // 战棋大厅 8 人无「对手」概念（L-21）：不写 oppName，交手记录不被无关 BattleTag 污染
      oppName: this.bg.bgMode ? undefined : this.cs.oppName,
      result,
      turns,
      deckName: this.activeName || undefined,
      deckCode: this.activeCode ?? undefined,
      durationSec:
        durationOverrideSec ??
        (this.gameStartWall ? Math.round((now - this.gameStartWall) / 1000) : 0),
      myPlayed: this.playedList(this.cs.myPlayed),
      oppPlayed: this.playedList(this.cs.oppPlayed),
      ...(!this.bg.bgMode ? { timeline: this.cs.playTimeline.map((play) => ({ ...play })) } : {}),
      ...(this.cs.openingCoinPlay ? { coinPlay: this.cs.openingCoinPlay } : {}),
    };

    // 战棋：从 heroesBg 取我方英雄的名次与 cardId
    if (this.bg.bgMode) {
      // 战棋 TURN 每个"商店+战斗"循环推进 2：战绩记商店回合数（除 2 向上取整），
      // 与玩家感知的"第 N 回合"一致
      rec.turns = Math.ceil(turns / 2);
      const myHero = [...this.bg.heroesBg.values()].find((h) => h.playerId === this.cs.myPlayerId);
      if (myHero?.heroCardId) {
        rec.bgHeroCardId = myHero.heroCardId;
        rec.bgHeroName = this.cardsDb.get(myHero.heroCardId)?.name ?? myHero.heroCardId;
      }
      if (myHero?.place != null) {
        rec.bgPlace = myHero.place;
        // 战棋以前四为胜，沿用现有胜率统计口径（WON/LOST 对 8 人局语义弱）
        rec.result = myHero.place <= 4 ? 'WON' : 'LOST';
      }
      const snap = snapshotBgBoardExport(this.bgOps.bgVM() ?? { heroes: [] });
      if (snap && (snap.mine.length || snap.opp.length)) {
        const { v: _v, ...combat } = snap;
        rec.bgLastCombat = combat;
      }
    }

    return rec;
  }
}
