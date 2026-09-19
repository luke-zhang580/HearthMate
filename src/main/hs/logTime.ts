/**
 * 炉石日志的时间锚（L7）。Power / Decks / Arena / LogWatcher 四处此前各带一份
 * `RE_LOG_LINE` 与一份「时分秒 → 绝对毫秒」的折叠逻辑，口径还不一致：
 * Arena 已能跨多日前向推进，Power 只回卷一天，跨多日会话追赶的对局日期因此全挤到
 * 文件 mtime 当天。本模块是这两件事的唯一出处。
 *
 * 日志行只有时分秒、没有日期，所以任何绝对时刻都要靠一个「锚」：
 * - 实时行锚当前墙钟（会话可跨日，启动时的 mtime 会逐渐过期）；
 * - 追赶行锚会话起始日（目录名日期）并按时刻回退前向推进，推不动时才回落 mtime 单次回卷。
 */

/** 日志行：级别 + 时分秒 + 正文。四份合一（Power / Decks / Arena / LogWatcher 共用）。 */
export const RE_LOG_LINE = /^[DIWE] ([\d:.]+)\s+(.*)$/;
/** 行内时间：只有时分秒（小数秒位数不定，炉石为 7 位 100ns） */
export const RE_LOG_TIME_PART = /^(\d{1,2}):(\d{2}):(\d{2})(?:\.(\d+))?$/;

export const DAY_MS = 24 * 60 * 60 * 1000;
/** 时刻回退超过此阈值才判跨日（乱序几分钟不算） */
export const DAY_ROLLBACK_MS = 60 * 60 * 1000;
/** 推进结果允许比"现在"超前的容差（时区 / 时钟漂移） */
export const FUTURE_TOLERANCE_MS = 60 * 60 * 1000;
/** 锚点刚过午夜时，前一晚 23:xx 的行应归到前一天 */
export const MIDNIGHT_ROLLBACK_WINDOW_MS = 6 * 60 * 60 * 1000;

/** 行内时间 → 日内毫秒；无法解析返回 null */
export function logTimeOfDayMs(timePart: string | undefined): number | null {
  const time = RE_LOG_TIME_PART.exec(timePart ?? '');
  if (!time) return null;
  const millis = Number(`0.${time[4] ?? '0'}`) * 1000;
  return (
    ((Number(time[1]) * 60 + Number(time[2])) * 60 + Number(time[3])) * 1000 + Math.floor(millis)
  );
}

/** 整行 → 日内毫秒（行首级别与时间由 RE_LOG_LINE 剥离）；无时间返回 null */
export function lineTimeOfDayMs(line: string): number | null {
  return logTimeOfDayMs(RE_LOG_LINE.exec(line)?.[1]);
}

/** 整行 → 日内 100ns ticks（LogWatcher 的归并排序口径）；无时间返回 null */
export function logTimeTicks(line: string): number | null {
  const time = RE_LOG_TIME_PART.exec(RE_LOG_LINE.exec(line)?.[1] ?? '');
  if (!time) return null;
  const fraction = Number((time[4] ?? '').slice(0, 7).padEnd(7, '0'));
  return (
    (Number(time[1]) * 60 * 60 + Number(time[2]) * 60 + Number(time[3])) * 10_000_000 + fraction
  );
}

/** 某个时刻所在自然日的 00:00（本地时区） */
export function dayStartMs(atMs: number): number {
  const at = new Date(atMs);
  return new Date(at.getFullYear(), at.getMonth(), at.getDate()).getTime();
}

/** 会话目录名 `Hearthstone_YYYY_MM_DD_HH_MM_SS` 里的日期 → 当日 00:00；解析不出返回 0 */
export function sessionDayStartMs(sessionKey: string): number {
  const date = /(20\d{2})[_-](\d{2})[_-](\d{2})/.exec(sessionKey);
  if (!date) return 0;
  return new Date(Number(date[1]), Number(date[2]) - 1, Number(date[3])).getTime();
}

/**
 * 锚定折叠：把日内时刻贴到锚点所在的自然日；落在锚点之后太远就回卷一天。
 * 只处理单日回卷，多日会话请用 LogDayCursor。
 */
export function anchoredLogTimeMs(todMs: number, anchorMs: number): number | null {
  if (!Number.isFinite(anchorMs) || anchorMs <= 0) return null;
  let candidate = dayStartMs(anchorMs) + todMs;
  if (candidate > anchorMs + MIDNIGHT_ROLLBACK_WINDOW_MS) candidate -= DAY_MS;
  return candidate;
}

/**
 * 跨多日前向推进的日期游标（追赶用）。日志行按文件顺序到达，时刻回退超阈值即跨日；
 * 推进后若落到"现在"之后（超容差）说明回退是乱序而非跨日，拒绝推进。
 * 单调水位保证同一次追赶内事件不回退（否则战绩 / 轮次窗口会串）。
 */
export class LogDayCursor {
  private dayMs = 0;
  private lastTodMs = -1;
  private lastTs = 0;

  /** 以 startDayMs（会话起始日 00:00）开始计。0 表示未就绪。 */
  reset(startDayMs: number): void {
    this.dayMs = startDayMs > 0 ? startDayMs : 0;
    this.lastTodMs = -1;
    this.lastTs = 0;
  }

  get active(): boolean {
    return this.dayMs > 0;
  }

  /** todMs → 绝对毫秒；limitMs 是"不该超过"的上界（文件 mtime 或当前墙钟）。 */
  resolve(todMs: number, limitMs: number): number {
    if (this.lastTodMs >= 0 && this.lastTodMs - todMs > DAY_ROLLBACK_MS) {
      const advanced = this.dayMs + DAY_MS;
      if (advanced + todMs <= limitMs + FUTURE_TOLERANCE_MS) this.dayMs = advanced;
    }
    this.lastTodMs = todMs;
    let candidate = this.dayMs + todMs;
    if (candidate > limitMs + FUTURE_TOLERANCE_MS) candidate = limitMs;
    if (candidate < this.lastTs) candidate = this.lastTs;
    this.lastTs = candidate;
    return candidate;
  }
}
