/**
 * 战绩：日志时间锚定、MatchRecord 组装、落库失败的受控重试队列。
 * 重试队列字段仍在 Tracker 上（dispose / flushPersistence 走这里冲刷）。
 */
import * as path from 'node:path';
import type { CardsDb } from './cards';
import { compareCardName } from './collate';
import type { BgSession, ConstructedSession } from './gameSession';
import type { MatchRecord } from './types';
import { snapshotBgBoardExport } from './bgBoardIo';
import type { BgOps } from './trackerBg';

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
  pendingMatchWrites: { record: MatchRecord; context: { catchup: boolean } }[];
  matchRetryTimer: ReturnType<typeof setTimeout> | null;
  matchRetryAttempt: number;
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
  private set pendingMatchWrites(v: { record: MatchRecord; context: { catchup: boolean } }[]) {
    this.host.pendingMatchWrites = v;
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

  deliverMatch(record: MatchRecord, context: { catchup: boolean }): boolean {
    try {
      this.onMatch(record, context);
      return true;
    } catch (err) {
      console.warn('[tracker] persist match', err);
      return false;
    }
  }

  queueMatchWrite(record: MatchRecord, context: { catchup: boolean }): void {
    const duplicate = this.pendingMatchWrites.some(
      (item) => JSON.stringify(item.record) === JSON.stringify(record),
    );
    if (!duplicate) this.pendingMatchWrites.push({ record, context });
    this.scheduleMatchRetry();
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
      if (!this.deliverMatch(item.record, item.context)) this.pendingMatchWrites.push(item);
    }
    if (this.pendingMatchWrites.length) this.matchRetryAttempt++;
    else this.matchRetryAttempt = 0;
    if (reschedule) this.scheduleMatchRetry();
  }

  /** 把已打牌 Map 转成战绩条目（name 在记录时刻从卡库补齐） */
  playedList(map: Map<string, number>): { cardId: string; name: string; count: number }[] {
    const list = [...map.entries()].map(([cardId, count]) => {
      const card = this.cardsDb.get(cardId);
      return {
        cardId,
        name: card?.name ?? cardId,
        count,
      };
    });
    // count 降序，同 count 按费用再按名
    list.sort((a, b) => {
      if (b.count !== a.count) return b.count - a.count;
      const ca = this.cardsDb.get(a.cardId)?.cost ?? 0;
      const cb = this.cardsDb.get(b.cardId)?.cost ?? 0;
      return ca - cb || compareCardName(a.name, b.name);
    });
    return list;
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
      oppName: this.cs.oppName,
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
