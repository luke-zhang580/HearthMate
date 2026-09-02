/**
 * Arena.log 解析：轮抽开始、重抽（地下竞技场）、选英雄、选牌、
 * 以及已有牌集重放（OnChoicesAndContents，用于恢复进行中的轮抽）。
 * 行格式带 `D HH:MM:SS.xxxxxxx` 前缀，与其他日志 parser 一致。
 *
 * 真实日志要点（据实机 Arena.log 校准）：
 * - `DraftManager.OnChoicesAndContents - Draft Deck ID: N, Hero Card = HERO_06`
 *   —— 英雄挂在同一行，随后是若干 `Draft deck contains card XXX` 行（完整牌集快照）
 * - `DraftManager.OnRedraftBegin - ...`（地下竞技场败后重抽，随后的快照应整体替换牌集）
 * - `Client chooses: 名字 (CARD_ID)` 会被回显重复打印（相邻重复需去重）；
 *   英雄技能的 id 以 `bp` 结尾（如 HERO_06bp），既不是英雄也不是卡组牌
 * - `SetDraftMode - IN_REWARDS / NO_ACTIVE_DRAFT` 表示本轮结束
 *
 * 【事件时间戳 · P1-5】行内只有时间无日期，与 tracker.logTimestamp 同口径锚定：
 * - 实时行锚到当前墙钟 Date.now()（会话可跨日，会话初始 mtime 会逐渐过期）；
 * - catchup 重放优先用会话目录名 Hearthstone_YYYY_MM_DD_HH_MM_SS 的起始时刻作首行锚，
 *   之后逐行前向推进：行内时间比上一行显著回退（>1h，防秒级乱序）视为跨日 +24h，可累计多日。
 *   目录名解析失败才回退 Arena.log mtime（再退：目录名日期取正午）+ 单次午夜回卷；
 * - 另加单调防御：同一解析器生命周期内事件时间不回退（防多日 catchup 折叠回绕）。
 * 拿不到锚点/无时间前缀时事件不带 ts，由 ArenaStore 回退 Date.now()。
 */

import * as fs from 'node:fs';
import * as path from 'node:path';

export type ArenaEvent =
  | { type: 'begin'; runKey?: string; ts?: number }
  | { type: 'redraftBegin'; ts?: number }
  | { type: 'hero'; heroCardId: string; snapshot?: boolean; ts?: number }
  | { type: 'pick'; cardId: string; name: string; ts?: number }
  | { type: 'containsBegin'; runKey?: string; relatedRunKey?: string; ts?: number }
  | { type: 'contains'; cardId: string; ts?: number }
  | { type: 'mode'; mode: string; ts?: number };

/** OnChoicesAndContents 没有结束行；静默窗内其它事件要先提交快照 */
export const ARENA_CONTAINS_SETTLE_MS = 1500;

export function arenaShouldFlushContainsOnEvent(
  ev: Pick<ArenaEvent, 'type'> & { snapshot?: boolean },
  timerActive: boolean,
): boolean {
  if (!timerActive) return false;
  if (ev.type === 'contains' || ev.type === 'containsBegin' || ev.type === 'mode') return false;
  if (ev.type === 'hero' && ev.snapshot) return false;
  return true;
}

/** SetDraftMode IN_REWARDS / NO_ACTIVE_DRAFT 表示本轮结束 */
export function arenaDraftModeEndsRun(mode: string): boolean {
  return mode === 'IN_REWARDS' || mode === 'NO_ACTIVE_DRAFT';
}

/**
 * 三选一评分 UI：仅 SetDraftMode=DRAFTING 显示。
 * ACTIVE_DRAFT_DECK（做好准备）/ IN_REWARDS / NO_ACTIVE_DRAFT 等一律隐藏；
 * mode 未知时不禁（等 Arena.log 或侧车候选）。
 */
export function arenaOfferUiDrafting(mode?: string | null): boolean {
  if (mode == null || mode === '') return true;
  return mode === 'DRAFTING';
}

export function arenaEventIs<T extends ArenaEvent['type']>(
  ev: ArenaEvent,
  type: T,
): ev is Extract<ArenaEvent, { type: T }> {
  return ev.type === type;
}

const RE_LOG_LINE = /^[DIWE] ([\d:.]+)\s+(.*)$/;
/** 行内时间（与 tracker.logTimestamp 同一解析口径；只有时分秒，无日期） */
const RE_LINE_TIME = /^(\d{1,2}):(\d{2}):(\d{2})(?:\.(\d+))?$/;
/** Client chooses: 名字 (CARD_ID) —— 名字可能含中文/空格 */
const RE_CLIENT_CHOOSE = /^Client chooses:\s*(.+?)\s*\((\S+)\)\s*$/;
const RE_HERO_CARD = /Hero Card\s*=\s*(\S+)/i;
const RE_CONTAINS = /^Draft deck contains card\s+(\S+)\s*$/i;
/** contains 行可能带 `DraftManager.OnChoicesAndContents - ` 前缀（真实日志形态） */
const RE_CONTAINS_ANY = /Draft deck contains card\s+(\S+)\s*$/i;
const RE_DRAFT_MODE = /^SetDraftMode\s*-\s*(\S+)/;
/** OnBegin / OnChoicesAndContents 中稳定的服务端 draft deck id */
const RE_DRAFT_DECK_ID = /(?:Draft Deck ID|draft deck with ID)\s*[:=]?\s*([A-Za-z0-9_-]+)/i;
/** 会话目录名中的日期（Hearthstone_YYYY_MM_DD_HH_MM_SS），锚点兜底 */
const RE_SESSION_DIR_DATE = /(20\d{2})[_-](\d{2})[_-](\d{2})/;
/** 完整会话起始：Hearthstone_YYYY_MM_DD_HH_MM_SS */
const RE_SESSION_DIR_START =
  /Hearthstone_(20\d{2})_(\d{2})_(\d{2})_(\d{2})_(\d{2})_(\d{2})/;
/** 行内时间比上一行回退超过该阈值才视为跨日，避免秒级乱序误加一天 */
const CATCHUP_DAY_ROLLBACK_MS = 60 * 60 * 1000;

/**
 * 从会话目录名解析炉石启动时刻。完整 Hearthstone_YYYY_MM_DD_HH_MM_SS 优先；
 * 只有日期时取当天 00:00（不作正午：正午当下一天 00:xx 会被误判成回退 +24h）。
 * 解析失败返回 0。
 */
export function parseHearthstoneSessionDirStartMs(sessionDir: string): number {
  const base = path.basename(path.normalize(sessionDir));
  const full = RE_SESSION_DIR_START.exec(base);
  if (full) {
    const month = Number(full[2]);
    const day = Number(full[3]);
    const hour = Number(full[4]);
    const minute = Number(full[5]);
    const second = Number(full[6]);
    if (month < 1 || month > 12 || day < 1 || day > 31) return 0;
    if (hour > 23 || minute > 59 || second > 59) return 0;
    return new Date(Number(full[1]), month - 1, day, hour, minute, second).getTime();
  }
  const date = RE_SESSION_DIR_DATE.exec(base);
  if (!date) return 0;
  const month = Number(date[2]);
  const day = Number(date[3]);
  if (month < 1 || month > 12 || day < 1 || day > 31) return 0;
  return new Date(Number(date[1]), month - 1, day, 0, 0, 0).getTime();
}

function draftRunKey(line: string): string | undefined {
  const id = RE_DRAFT_DECK_ID.exec(line)?.[1];
  return id ? `draft:${id}` : undefined;
}

/** 英雄技能 id（HERO_06bp / HERO_03bp2 之类）：不是英雄也不是卡组牌 */
function isHeroPowerId(cardId: string): boolean {
  return /^HERO_.*bp\d*$/i.test(cardId);
}

export class ArenaLogParser {
  onEvent?: (ev: ArenaEvent) => void;

  /** OnChoicesAndContents 之后进入「牌集重放」模式，解析 contains 行 */
  private replaying = false;
  /** OnBegin 后首个快照头可证明两个服务端 ID 属于同一轮；消费一次后清空。 */
  private pendingBeginRunKey?: string;
  /** 上一条 Client chooses 原始内容（日志会相邻回显重复，需去重） */
  private lastChoose = '';
  /** catchup 重放的日期锚（Arena.log mtime / 目录名日期）；0 = 不可用 */
  private sessionAnchorMs = 0;
  /** 会话目录名解析出的启动时刻；>0 时 catchup 走多日前向推进 */
  private sessionStartMs = 0;
  /** 前向推进的当日 00:00；0 = 尚未初始化 */
  private catchupCursorDayMs = 0;
  /** 上一行（或会话启动）的日内毫秒；-1 = 尚无参照 */
  private catchupLastTodMs = -1;
  /** 单调防御：本解析器生命周期内已发出的最大事件时间 */
  private lastTs = 0;
  /** 当前行解析出的绝对时间；handleLine 每行重算，emit 附到事件上 */
  private currentLineTs: number | undefined;
  /** 当前 handleLine 是否处于 catchup（供 store beginRun 重置 picks） */
  private currentCatchup = false;

  /** 最近一次 handleLine 的 catchup 标志（onEvent 同步回调内可读） */
  get isCatchup(): boolean {
    return this.currentCatchup;
  }

  /**
   * 会话重建时调用；传入日志会话目录可为 catchup 重放建立日期锚
   * （与 tracker.resetSession 捕获 Power.log mtime 的先例同口径）。
   */
  reset(sessionDir?: string): void {
    this.replaying = false;
    this.pendingBeginRunKey = undefined;
    this.lastChoose = '';
    this.lastTs = 0;
    this.currentLineTs = undefined;
    this.sessionAnchorMs = 0;
    this.sessionStartMs = 0;
    this.catchupCursorDayMs = 0;
    this.catchupLastTodMs = -1;
    if (!sessionDir) return;
    this.sessionStartMs = parseHearthstoneSessionDirStartMs(sessionDir);
    this.initCatchupCursorFromSessionStart();
    try {
      this.sessionAnchorMs = fs.statSync(path.join(sessionDir, 'Arena.log')).mtimeMs;
    } catch {
      // Arena.log 尚不存在：目录名已写入 sessionStartMs 时走前向推进；
      // 目录名也失败才用日期正午兜底旧 mtime 口径
      if (!this.sessionStartMs) {
        const date = RE_SESSION_DIR_DATE.exec(path.basename(path.normalize(sessionDir)));
        if (date) {
          this.sessionAnchorMs = new Date(
            Number(date[1]),
            Number(date[2]) - 1,
            Number(date[3]),
            12,
          ).getTime();
        }
      }
    }
  }

  private initCatchupCursorFromSessionStart(): void {
    if (!this.sessionStartMs) {
      this.catchupCursorDayMs = 0;
      this.catchupLastTodMs = -1;
      return;
    }
    const start = new Date(this.sessionStartMs);
    this.catchupCursorDayMs = new Date(
      start.getFullYear(),
      start.getMonth(),
      start.getDate(),
    ).getTime();
    this.catchupLastTodMs =
      ((start.getHours() * 60 + start.getMinutes()) * 60 + start.getSeconds()) * 1000 +
      start.getMilliseconds();
  }

  /** 行内时间 → 绝对 ms（口径见文件头注释）；不可得返回 undefined */
  private resolveLineTs(timePart: string | undefined, catchup: boolean): number | undefined {
    const time = RE_LINE_TIME.exec(timePart ?? '');
    if (!time) return undefined;
    const millis = Number(`0.${time[4] ?? '0'}`) * 1000;
    const tod =
      ((Number(time[1]) * 60 + Number(time[2])) * 60 + Number(time[3])) * 1000 + Math.floor(millis);

    if (catchup && this.sessionStartMs && this.catchupCursorDayMs) {
      // 行内时间比上一行（首行则比会话启动时刻）显著回退 → 跨日，可累计多日
      if (this.catchupLastTodMs >= 0 && this.catchupLastTodMs - tod > CATCHUP_DAY_ROLLBACK_MS) {
        this.catchupCursorDayMs += 24 * 60 * 60 * 1000;
      }
      this.catchupLastTodMs = tod;
      let candidate = this.catchupCursorDayMs + tod;
      if (candidate < this.lastTs) candidate = this.lastTs;
      this.lastTs = candidate;
      return candidate;
    }

    // 实时行必须锚到当前墙钟（会话可跨日）；catchup 且目录名失败才用 mtime 单次午夜回卷
    const anchor = catchup ? this.sessionAnchorMs : Date.now();
    if (!anchor) return undefined;
    const base = new Date(anchor);
    let candidate = new Date(
      base.getFullYear(),
      base.getMonth(),
      base.getDate(),
      Number(time[1]),
      Number(time[2]),
      Number(time[3]),
      Math.floor(millis),
    ).getTime();
    // 锚点刚过午夜时，前一晚 23:xx 的行应归到前一天（跨午夜回卷）
    if (candidate > anchor + 6 * 60 * 60 * 1000) candidate -= 24 * 60 * 60 * 1000;
    // 单调防御：文件内行序即时间序；折叠错误不得让事件回退，否则 W/L 窗口串轮
    if (candidate < this.lastTs) candidate = this.lastTs;
    this.lastTs = candidate;
    return candidate;
  }

  private emit(ev: ArenaEvent): void {
    if (this.currentLineTs !== undefined) ev = { ...ev, ts: this.currentLineTs };
    this.onEvent?.(ev);
  }

  handleLine(raw: string, catchup = false): void {
    this.currentCatchup = catchup;
    const lm = RE_LOG_LINE.exec(raw);
    const t = (lm ? lm[2] : raw).trim();
    if (!t) return;
    this.currentLineTs = this.resolveLineTs(lm?.[1], catchup);

    let m: RegExpExecArray | null;

    if ((m = RE_CLIENT_CHOOSE.exec(t))) {
      // 相邻回显只吞一次：真实日志会把同一选择连打两行，但连续两轮选同一张
      // 普通卡时，两条 pick 之间不一定夹杂其他行。吞掉回显后清空 lastChoose，
      // 第三条同名同 id 视为新一轮选择。
      const key = `${m[1]}|${m[2]}`;
      if (key === this.lastChoose) {
        this.lastChoose = '';
        return;
      }
      this.lastChoose = key;

      const name = m[1].trim();
      const cardId = m[2].trim();
      this.replaying = false;
      if (isHeroPowerId(cardId)) return; // 英雄技能选择，忽略
      if (cardId.startsWith('HERO_')) {
        this.emit({ type: 'hero', heroCardId: cardId });
      } else {
        this.emit({ type: 'pick', cardId, name });
      }
      return;
    }
    // 任何非 chooses 行都会打断回显序列
    this.lastChoose = '';

    if (t.includes('DraftManager.OnRedraftBegin')) {
      this.replaying = false;
      this.emit({ type: 'redraftBegin' });
      return;
    }

    if (t.includes('DraftManager.OnBegin')) {
      this.replaying = false;
      const runKey = draftRunKey(t);
      this.pendingBeginRunKey = runKey;
      this.emit({ type: 'begin', ...(runKey ? { runKey } : {}) });
      return;
    }

    if (t.includes('DraftManager.OnChoicesAndContents')) {
      // 快照的每一行都带同一前缀：可能是「Deck ID + Hero」头行，也可能是 contains 行
      const cm = RE_CONTAINS_ANY.exec(t);
      if (cm) {
        if (!this.replaying) {
          this.emit({ type: 'containsBegin' });
          this.replaying = true;
        }
        this.emit({ type: 'contains', cardId: cm[1].trim() });
        return;
      }
      // 头行必须先按稳定 key 选中轮次，再写英雄，避免延迟快照串改当前轮。
      const runKey = draftRunKey(t);
      const relatedRunKey =
        runKey && this.pendingBeginRunKey && runKey !== this.pendingBeginRunKey
          ? this.pendingBeginRunKey
          : undefined;
      this.emit({
        type: 'containsBegin',
        ...(runKey ? { runKey } : {}),
        ...(relatedRunKey ? { relatedRunKey } : {}),
      });
      this.pendingBeginRunKey = undefined;
      const hm = RE_HERO_CARD.exec(t);
      if (hm?.[1] && !isHeroPowerId(hm[1])) {
        this.emit({ type: 'hero', heroCardId: hm[1], snapshot: true });
      }
      this.replaying = true;
      return;
    }

    if (t.includes('DraftManager.OnHeroChosen') || (!this.replaying && RE_HERO_CARD.test(t))) {
      const hm = RE_HERO_CARD.exec(t);
      if (hm?.[1] && !isHeroPowerId(hm[1])) {
        this.emit({ type: 'hero', heroCardId: hm[1] });
      }
      return;
    }

    if ((m = RE_DRAFT_MODE.exec(t))) {
      this.replaying = false;
      if (arenaDraftModeEndsRun(m[1])) {
        this.pendingBeginRunKey = undefined;
      }
      this.emit({ type: 'mode', mode: m[1] });
      return;
    }

    if (this.replaying && (m = RE_CONTAINS.exec(t))) {
      this.emit({ type: 'contains', cardId: m[1].trim() });
    }
    // 无法识别的行忽略
  }
}
