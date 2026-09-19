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
import { DAY_ROLLBACK_MS, FUTURE_TOLERANCE_MS, RE_LOG_LINE, RE_LOG_TIME_PART } from './logTime';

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

/** 行内时间（与 tracker.logTimestamp 同一解析口径；只有时分秒，无日期） */
const RE_LINE_TIME = RE_LOG_TIME_PART;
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
const RE_SESSION_DIR_START = /Hearthstone_(20\d{2})_(\d{2})_(\d{2})_(\d{2})_(\d{2})_(\d{2})/;
/** 行内时间比上一行回退超过该阈值才视为跨日，避免秒级乱序误加一天 */
const CATCHUP_DAY_ROLLBACK_MS = DAY_ROLLBACK_MS;
const DAY_MS = 24 * 60 * 60 * 1000;
/** catchup 前向推进不得把事件推到"现在"之后超过该容差（时钟偏差 / 秒级乱序留余量，L-10） */
export const CATCHUP_FUTURE_TOLERANCE_MS = FUTURE_TOLERANCE_MS;
/**
 * `Client chooses` 回显窗口：真实日志把同一选择连打两行（毫秒级间隔）；
 * 同名同 id 且相隔不超过该窗口才算回显，之后再选同一张牌是合法的新一轮选择（L-09）。
 */
export const CLIENT_CHOOSE_ECHO_WINDOW_MS = 2000;

/** 行内时间 → 日内毫秒（无日期）；不可解析返回 -1 */
function timeOfDayMs(timePart: string | undefined): number {
  const time = RE_LINE_TIME.exec(timePart ?? '');
  if (!time) return -1;
  const millis = Number(`0.${time[4] ?? '0'}`) * 1000;
  return (
    ((Number(time[1]) * 60 + Number(time[2])) * 60 + Number(time[3])) * 1000 + Math.floor(millis)
  );
}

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

/**
 * catchup 日期对齐的预扫上限（与 logWatcher.MAX_WHOLE_CATCHUP_BYTES 同口径）：
 * 超过该大小的 Arena.log 追赶时只喂尾部，预扫出来的序列与实际喂入不一致，直接放弃对齐。
 */
const MAX_CATCHUP_ALIGN_BYTES = 8 * 1024 * 1024;

/**
 * 预扫 Arena.log，数出「日内时刻回退 > CATCHUP_DAY_ROLLBACK_MS」的次数（判据与逐行前向推进完全相同），
 * 并带回首个带时间的行的日内毫秒供一致性校验。读不了 / 超上限 / 没有带时间的行返回 null。
 *
 * 序列头是会话启动时刻（与 catchupLastTodMs 的初值同源），因此计数覆盖「会话启动 → 首行」那一次比较。
 */
function scanCatchupDayRollbacks(
  arenaLogFile: string,
  sessionStartTodMs: number,
): { firstTodMs: number; rollbacks: number } | null {
  let text: string;
  try {
    const stat = fs.statSync(arenaLogFile);
    if (!stat.isFile() || stat.size > MAX_CATCHUP_ALIGN_BYTES) return null;
    text = fs.readFileSync(arenaLogFile, 'utf8');
  } catch {
    return null;
  }
  if (text.charCodeAt(0) === 0xfeff) text = text.slice(1);
  let prev = sessionStartTodMs;
  let firstTodMs = -1;
  let rollbacks = 0;
  for (const raw of text.split('\n')) {
    const line = raw.endsWith('\r') ? raw.slice(0, -1) : raw;
    if (!line) continue;
    const tod = timeOfDayMs(RE_LOG_LINE.exec(line)?.[1]);
    if (tod < 0) continue;
    if (firstTodMs < 0) firstTodMs = tod;
    if (prev >= 0 && prev - tod > CATCHUP_DAY_ROLLBACK_MS) rollbacks++;
    prev = tod;
  }
  if (firstTodMs < 0) return null;
  return { firstTodMs, rollbacks };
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
  private nowMs: () => number;

  /** @param nowMs 可选墙钟（测试注入）；缺省 Date.now */
  constructor(nowMs?: () => number) {
    this.nowMs = nowMs ?? Date.now;
  }

  /** OnChoicesAndContents 之后进入「牌集重放」模式，解析 contains 行 */
  private replaying = false;
  /** OnBegin 后首个快照头可证明两个服务端 ID 属于同一轮；消费一次后清空。 */
  private pendingBeginRunKey?: string;
  /** 上一条 Client chooses 原始内容（日志会相邻回显重复，需去重） */
  private lastChoose = '';
  /** 上一条（非回显的）Client chooses 的日内毫秒；-1 = 无时间前缀 */
  private lastChooseTodMs = -1;
  /** catchup 重放的日期锚（Arena.log mtime / 目录名日期）；0 = 不可用 */
  private sessionAnchorMs = 0;
  /** 会话目录名解析出的启动时刻；>0 时 catchup 走多日前向推进 */
  private sessionStartMs = 0;
  /** 前向推进的当日 00:00；0 = 尚未初始化 */
  private catchupCursorDayMs = 0;
  /** 上一行（或会话启动）的日内毫秒；-1 = 尚无参照 */
  private catchupLastTodMs = -1;
  /**
   * P2-13：待生效的 catchup 日期对齐（reset 时按 Arena.log 全文预扫得到）。
   * 首个带时间的 catchup 行到达时校验 firstTodMs 一致后生效，随即清空。
   */
  private catchupAlign: { firstTodMs: number; baseDayMs: number } | null = null;
  /** 单调防御（仅限 catchup 前向推进）：多日 catchup 折叠错误不得让事件回退 */
  private lastTs = 0;
  /** 单调防御（仅限实时行）：与 catchup 的钳制互不影响，catchup 多次 +24h 不会把实时事件钳到未来 */
  private liveLastTs = 0;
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
    this.lastChooseTodMs = -1;
    this.lastTs = 0;
    this.liveLastTs = 0;
    this.currentLineTs = undefined;
    this.sessionAnchorMs = 0;
    this.sessionStartMs = 0;
    this.catchupCursorDayMs = 0;
    this.catchupLastTodMs = -1;
    this.catchupAlign = null;
    if (!sessionDir) return;
    this.sessionStartMs = parseHearthstoneSessionDirStartMs(sessionDir);
    this.initCatchupCursorFromSessionStart();
    try {
      this.sessionAnchorMs = fs.statSync(path.join(sessionDir, 'Arena.log')).mtimeMs;
      this.prepareCatchupAlignment(path.join(sessionDir, 'Arena.log'));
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

  /**
   * P2-13：把 catchup 前向推进的日期游标对齐到「文件最后一行 = Arena.log mtime」。
   *
   * 前向推进只在「日内时刻回退 >1h」时 +24h，两行真实相差 ≥24h 而时刻不回退
   * （第一天 11:00 抽牌、第三天 12:00 再抽）时游标停在旧日期，整批事件被定早一天以上——
   * 竞技场轮次的 begin/pick 时间戳因此错位，arenaStore 按轮次时间窗归属对局时会串轮丢 W/L。
   *
   * 与 logWatcher.unfoldedAnchoredLogTimes 同口径：以文件尾锚死最后一行。前向与反向展开
   * 只差一个常数天数，所以不必改逐行算法——先整文件数一遍回退次数 R（判据同逐行推进），
   * 起始日设成 anchorDay - R 天，前向跑完最后一行就正好落在 anchorDay。
   *
   * 只在预扫序列与实际喂入一致时生效（首个带时间行的日内毫秒必须相同），
   * 且只把起始日**往后**挪；任何不一致或读不到文件都保持原有前向推进行为。
   */
  private prepareCatchupAlignment(arenaLogFile: string): void {
    this.catchupAlign = null;
    if (!this.sessionStartMs || !this.catchupCursorDayMs || !this.sessionAnchorMs) return;
    const scan = scanCatchupDayRollbacks(arenaLogFile, this.catchupLastTodMs);
    if (!scan) return;
    const anchor = new Date(this.sessionAnchorMs);
    const anchorDayMs = new Date(
      anchor.getFullYear(),
      anchor.getMonth(),
      anchor.getDate(),
    ).getTime();
    const baseDayMs = anchorDayMs - scan.rollbacks * DAY_MS;
    if (baseDayMs <= this.catchupCursorDayMs) return;
    this.catchupAlign = { firstTodMs: scan.firstTodMs, baseDayMs };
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
    const now = this.nowMs();

    if (catchup && this.sessionStartMs && this.catchupCursorDayMs) {
      // P2-13：首个带时间的 catchup 行到达时把起始日对齐到 mtime 锚（校验预扫序列一致）
      if (this.catchupAlign) {
        const align = this.catchupAlign;
        this.catchupAlign = null;
        if (align.firstTodMs === tod && align.baseDayMs > this.catchupCursorDayMs) {
          this.catchupCursorDayMs = align.baseDayMs;
        }
      }
      // 行内时间比上一行（首行则比会话启动时刻）显著回退 → 跨日，可累计多日；
      // 但推进后若落到"现在"之后（超容差）说明回退是误判，拒绝推进
      if (this.catchupLastTodMs >= 0 && this.catchupLastTodMs - tod > CATCHUP_DAY_ROLLBACK_MS) {
        const advanced = this.catchupCursorDayMs + 24 * 60 * 60 * 1000;
        if (advanced + tod <= now + CATCHUP_FUTURE_TOLERANCE_MS) this.catchupCursorDayMs = advanced;
      }
      this.catchupLastTodMs = tod;
      let candidate = this.catchupCursorDayMs + tod;
      if (candidate > now + CATCHUP_FUTURE_TOLERANCE_MS) candidate = now;
      // 钳制只限本次 catchup 内（lastTs 随 reset 清零），实时行另有 liveLastTs
      if (candidate < this.lastTs) candidate = this.lastTs;
      this.lastTs = candidate;
      return candidate;
    }

    // 实时行必须锚到当前墙钟（会话可跨日）；catchup 且目录名失败才用 mtime 单次午夜回卷
    const anchor = catchup ? this.sessionAnchorMs : now;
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
    // 单调防御：文件内行序即时间序；折叠错误不得让事件回退，否则 W/L 窗口串轮。
    // catchup（mtime 兜底）与实时各用各的水位：catchup 推到未来的水位不得钳住实时事件
    if (catchup) {
      if (candidate < this.lastTs) candidate = this.lastTs;
      this.lastTs = candidate;
    } else {
      if (candidate < this.liveLastTs) candidate = this.liveLastTs;
      this.liveLastTs = candidate;
    }
    return candidate;
  }

  private emit(ev: ArenaEvent): void {
    if (this.currentLineTs !== undefined) ev = { ...ev, ts: this.currentLineTs };
    this.onEvent?.(ev);
  }

  handleLine(raw: string, catchup = false): void {
    this.currentCatchup = catchup;
    // BOM 容错（解码出口已统一剥除，这里兜底）
    if (raw.charCodeAt(0) === 0xfeff) raw = raw.slice(1);
    const lm = RE_LOG_LINE.exec(raw);
    const t = (lm ? lm[2] : raw).trim();
    if (!t) return;
    this.currentLineTs = this.resolveLineTs(lm?.[1], catchup);

    let m: RegExpExecArray | null;

    if ((m = RE_CLIENT_CHOOSE.exec(t))) {
      // 回显判定用行内时间：同名同 id 且与上一条真实选择相隔 ≤ 回显窗口才是回显；
      // 回显不成对时（只打了一行）连续两轮选同一张牌不会再被误吞。
      // 无时间前缀的行退回"相邻同 key 吞一次"的旧口径。
      const key = `${m[1]}|${m[2]}`;
      const tod = timeOfDayMs(lm?.[1]);
      if (key === this.lastChoose) {
        if (tod < 0 || this.lastChooseTodMs < 0) {
          this.lastChoose = '';
          return;
        }
        const gap = tod - this.lastChooseTodMs;
        const wrapped = gap < 0 ? gap + 24 * 60 * 60 * 1000 : gap;
        if (wrapped <= CLIENT_CHOOSE_ECHO_WINDOW_MS) return;
      }
      this.lastChoose = key;
      this.lastChooseTodMs = tod;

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
