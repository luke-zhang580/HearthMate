import * as fs from 'node:fs';
import * as path from 'node:path';
import { EventEmitter } from 'node:events';
import { StringDecoder } from 'node:string_decoder';

/**
 * 监控炉石日志目录：
 * - 客户端每次启动会新建 Logs\Hearthstone_YYYY_MM_DD_HH_MM_SS\ 目录
 * - 我们跟踪最新目录下的 Power.log / Decks.log / LoadingScreen.log / Arena.log 增量内容
 * - 新会话开始时对已有内容做一次"追赶"解析（catchup=true）
 *
 * 轮询自适应：有日志增长时 400ms；炉石未运行或日志静默一段时间后降到 1800ms。
 * 会话目录列表短暂缓存，避免每 tick readdir；文件 stat 仍每 tick。
 */

const ACTIVE_POLL_MS = 400;
const IDLE_POLL_MS = 1800;
/** 无增长超过此时长则视为静默 */
const IDLE_AFTER_MS = 8000;
/** 会话目录列表缓存时长（文件 stat 不受此限制） */
const DIR_CACHE_MS = 4000;
/** 当前会话 Power.log 连续这么多 tick 无增长则强制失效目录缓存 */
const DIR_CACHE_STALL_TICKS = 2;

const CREATE_GAME_MARK = 'GameState.DebugPrintPower() - CREATE_GAME';
/** 重连恢复锚点：GameEntity 定义行只出现在每局实体快照头部（无 CREATE_GAME 的续写日志） */
const GAME_ENTITY_MARK = 'GameEntity EntityID=';
/** 观战标记（独立行，无 GameState 前缀；见 powerLog 观战识别） */
const SPECTATE_BEGIN_MARK = '==== Begin Spectat';
const SPECTATE_END_MARK = '==== End Spectator';
/** 会话追赶阶段的分块读取大小（Power.log 反向扫描 / 行首回溯共用） */
const CATCHUP_CHUNK = 64 * 1024;
/** 反向定位的最大窗口；更老上下文按“不可信 catchup”保守处理。 */
const MAX_REVERSE_SCAN_BYTES = 64 * 1024 * 1024;
/**
 * 一次追赶最多补记的对局数（L1）。窗口内 CREATE_GAME 更多时丢弃最早的若干局：
 * 重放窗口必须有界，而最近的对局对用户最有价值。
 */
export const MAX_CATCHUP_CREATE_GAMES = 200;
/** 追赶进度 emit('status') 的最小间隔：逐块上报会把广播变成新的抖动源 */
const CATCHUP_PROGRESS_MS = 200;
/** 防止损坏/稀疏文件中无换行的超长“行”让流式缓存无界增长 */
const MAX_CATCHUP_LINE_CHARS = 1024 * 1024;
const MAX_TAIL_READ_BYTES = 4 * 1024 * 1024;
const MAX_TAIL_LINE_BYTES = 1024 * 1024;
/** Decks/LoadingScreen/Arena 整读上限；超限只追赶尾部（与 Power.log 64MB 反扫同哲学） */
export const MAX_WHOLE_CATCHUP_BYTES = 8 * 1024 * 1024;
/**
 * 单个日志文件的追赶失败预算：连续失败次数或首次失败起的时长任一超限即降级——
 * 偏移直接放到当前文件尾进入增量模式，并把故障经 ingestError 透出到状态页。
 * 瞬时 EIO/EBUSY（杀毒扫描、网络盘抖动）在预算内照常重试。
 */
export const CATCHUP_MAX_FAILURES = 5;
export const CATCHUP_FAIL_BUDGET_MS = 8000;
/**
 * 增量阶段（追赶收口后）连续读失败达到该次数才透出到状态页（P2-14）。
 * 杀软/备份软件的瞬时独占常在一两个 tick 内自愈，低于阈值不打扰。
 */
export const INCREMENTAL_READ_ALERT_FAILURES = 3;

/**
 * AppState.hs.logIngestError 的合成：LogWatcher 追赶降级文案 + powerLog 本局解析异常摘要，
 * 都没有则 undefined（状态页不显示该行）。
 */
export function logIngestErrorText(
  watcherError: string | undefined,
  parseErrors: { count: number; last: string } | undefined,
): string | undefined {
  const parts: string[] = [];
  if (watcherError) parts.push(watcherError);
  if (parseErrors) {
    parts.push(
      `Power.log: ${parseErrors.count} parse errors this game (${parseErrors.last.slice(0, 120)})`,
    );
  }
  return parts.length ? parts.join('; ') : undefined;
}

/** 解码出口统一剥 BOM：Power.log 首行否则会被行首锚定的正则丢掉（L-13） */
export function stripBom(text: string): string {
  return text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
}

/** 超限整读从尾部窗口开始（行首对齐由调用方 findLineStart） */
export function wholeCatchupStart(size: number, maxBytes = MAX_WHOLE_CATCHUP_BYTES): number {
  if (!Number.isFinite(size) || size <= 0) return 0;
  if (size <= maxBytes) return 0;
  return size - maxBytes;
}

/** 与增量 Tail 同口径：丢空行、NUL、超长行 */
export function splitCatchupLogLines(text: string, maxChars = MAX_CATCHUP_LINE_CHARS): string[] {
  const out: string[] = [];
  for (const raw of stripBom(text).split('\n')) {
    const line = raw.endsWith('\r') ? raw.slice(0, -1) : raw;
    if (!line || line.length > maxChars || line.includes('\0')) continue;
    out.push(line);
  }
  return out;
}
const RE_LOADING_TRANSITION =
  /LoadingScreen\.OnSceneLoaded\(\)\s+-\s+prevMode=(\w+)\s+currMode=(\w+)/;
const RE_LOG_TIME = /^[DWEI] (\d{2}):(\d{2}):(\d{2})\.(\d+)/;
const DAY_TICKS = 24 * 60 * 60 * 10_000_000;

type TimedLogKind = 'power-lines' | 'loading-lines';
type TimedLine<K extends TimedLogKind = TimedLogKind> = {
  kind: K;
  line: string;
  /** 行自身的时间；null 表示 ticks 仅由同文件邻行回填。 */
  rawTicks: number | null;
  ticks: number | null;
  timeSource: 'raw' | 'previous' | 'next' | 'none';
  absoluteMs: number | null;
};

function logTimeTicks(line: string): number | null {
  const m = RE_LOG_TIME.exec(line);
  if (!m) return null;
  const fraction = Number(m[4].slice(0, 7).padEnd(7, '0'));
  return (Number(m[1]) * 60 * 60 + Number(m[2]) * 60 + Number(m[3])) * 10_000_000 + fraction;
}

function anchoredLogTime(line: string, anchorMs: number): number | null {
  const ticks = logTimeTicks(line);
  if (ticks == null || !Number.isFinite(anchorMs) || anchorMs <= 0) return null;
  const anchor = new Date(anchorMs);
  let value =
    new Date(anchor.getFullYear(), anchor.getMonth(), anchor.getDate()).getTime() + ticks / 10_000;
  if (value > anchorMs + 6 * 60 * 60 * 1000) value -= 24 * 60 * 60 * 1000;
  return value;
}

function anchoredTicks(ticks: number | null, anchorMs: number): number | null {
  if (ticks == null || !Number.isFinite(anchorMs) || anchorMs <= 0) return null;
  const anchor = new Date(anchorMs);
  let value =
    new Date(anchor.getFullYear(), anchor.getMonth(), anchor.getDate()).getTime() + ticks / 10_000;
  if (value > anchorMs + 6 * 60 * 60 * 1000) value -= 24 * 60 * 60 * 1000;
  return value;
}

/** 完整日志按文件内顺序展开日期；无时间行继承邻行，跨多日时不全部挤到 mtime 当天。 */
function unfoldedAnchoredLogTimes(lines: readonly string[], anchorMs: number): (number | null)[] {
  const ticks = lines.map(logTimeTicks);
  let previous: number | null = null;
  for (let i = 0; i < ticks.length; i++) {
    if (ticks[i] == null && previous != null) ticks[i] = previous;
    else if (ticks[i] != null) previous = ticks[i];
  }
  let next: number | null = null;
  for (let i = ticks.length - 1; i >= 0; i--) {
    if (ticks[i] == null && next != null) ticks[i] = next;
    else if (ticks[i] != null) next = ticks[i];
  }
  const out: (number | null)[] = Array(ticks.length).fill(null);
  let nextAbsolute: number | null = null;
  for (let i = ticks.length - 1; i >= 0; i--) {
    const tick = ticks[i];
    if (tick == null) continue;
    if (nextAbsolute == null) {
      nextAbsolute = anchoredTicks(tick, anchorMs);
      out[i] = nextAbsolute;
      continue;
    }
    const date: Date = new Date(nextAbsolute);
    let value: number =
      new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime() + tick / 10_000;
    while (value > nextAbsolute) value -= 24 * 60 * 60 * 1000;
    out[i] = value;
    nextAbsolute = value;
  }
  return out;
}

function sameTimePriority(kind: TimedLogKind, line: string): number {
  if (kind === 'loading-lines') {
    const transition = RE_LOADING_TRANSITION.exec(line);
    if (transition?.[1] === 'GAMEPLAY' && transition[2] !== 'GAMEPLAY') return 20;
    if (transition?.[2] === 'GAMEPLAY' && transition[1] !== 'GAMEPLAY') return 30;
    return 25;
  }
  if (line.includes('tag=STATE value=COMPLETE')) return 10;
  if (line.includes('CREATE_GAME')) return 40;
  return 15;
}

/** 无时间戳的续行继承同文件邻近时间，并保留继承方向供跨文件排序。 */
function timedLines<K extends TimedLogKind>(
  kind: K,
  lines: readonly string[],
  anchorMs = 0,
): TimedLine<K>[] {
  const out: TimedLine<K>[] = lines.map((line): TimedLine<K> => {
    const rawTicks = logTimeTicks(line);
    return {
      kind,
      line,
      rawTicks,
      ticks: rawTicks,
      timeSource: rawTicks == null ? 'none' : 'raw',
      absoluteMs: null,
    };
  });
  let previous: number | null = null;
  for (const item of out) {
    if (item.ticks == null && previous != null) {
      item.ticks = previous;
      item.timeSource = 'previous';
    } else {
      previous = item.ticks;
    }
  }
  let next: number | null = null;
  for (let i = out.length - 1; i >= 0; i--) {
    const item = out[i];
    if (item.ticks == null && next != null) {
      item.ticks = next;
      item.timeSource = 'next';
    } else {
      next = item.ticks;
    }
  }
  for (const item of out) item.absoluteMs = anchoredTicks(item.ticks, anchorMs);
  return out;
}

/** Power/Loading 来自独立文件；同一 poll 必须按日志时间稳定交错，避免旧离场清掉新局。 */
export function mergePowerLoadingLines(
  powerLines: readonly string[],
  loadingLines: readonly string[],
  powerAnchorMs = 0,
  loadingAnchorMs = 0,
): { kind: TimedLogKind; lines: string[] }[] {
  if (powerLines.length === 0) {
    return loadingLines.length ? [{ kind: 'loading-lines', lines: [...loadingLines] }] : [];
  }
  if (loadingLines.length === 0) return [{ kind: 'power-lines', lines: [...powerLines] }];
  const useAbsolute =
    Number.isFinite(powerAnchorMs) &&
    powerAnchorMs > 0 &&
    Number.isFinite(loadingAnchorMs) &&
    loadingAnchorMs > 0;
  const power = timedLines('power-lines', powerLines, useAbsolute ? powerAnchorMs : 0);
  const loading = timedLines('loading-lines', loadingLines, useAbsolute ? loadingAnchorMs : 0);
  let streamWrap = false;
  for (const group of [power, loading]) {
    let previousRaw: number | null = null;
    for (const item of group) {
      if (item.rawTicks == null) continue;
      if (
        previousRaw != null &&
        previousRaw > (DAY_TICKS * 3) / 4 &&
        item.rawTicks < DAY_TICKS / 4
      ) {
        streamWrap = true;
      }
      previousRaw = item.rawTicks;
    }
  }
  // 没有文件日期锚点时只信同一文件内实际观察到的深夜→凌晨回绕；
  // 事件类型优先级只能打破同刻平局，不能用于猜日期。
  const crossesMidnight = !useAbsolute && streamWrap;
  const orderedTicks = (ticks: number | null) =>
    ticks == null
      ? Number.POSITIVE_INFINITY
      : ticks + (crossesMidnight && ticks < DAY_TICKS / 2 ? DAY_TICKS : 0);
  const items: TimedLine[] = [];
  let pi = 0;
  let li = 0;
  while (pi < power.length || li < loading.length) {
    const p = power[pi];
    const l = loading[li];
    if (!p) {
      items.push(l);
      li++;
      continue;
    }
    if (!l) {
      items.push(p);
      pi++;
      continue;
    }
    let pOrder = useAbsolute ? p.absoluteMs : orderedTicks(p.ticks);
    let lOrder = useAbsolute ? l.absoluteMs : orderedTicks(l.ticks);
    const rawPOrder = pOrder;
    const rawLOrder = lOrder;
    // 仅“前缀无时间、向后继承”或整批无锚点的行借用对侧当前时间；
    // 已从前行继承的续行必须保留同文件顺序。
    if (p.timeSource === 'next' || p.timeSource === 'none') pOrder = rawLOrder;
    if (l.timeSource === 'next' || l.timeSource === 'none') lOrder = rawPOrder;
    const pValue = pOrder ?? Number.POSITIVE_INFINITY;
    const lValue = lOrder ?? Number.POSITIVE_INFINITY;
    const cmp =
      pValue - lValue || sameTimePriority(p.kind, p.line) - sameTimePriority(l.kind, l.line);
    if (cmp <= 0) {
      items.push(p);
      pi++;
    } else {
      items.push(l);
      li++;
    }
  }
  const batches: { kind: TimedLogKind; lines: string[] }[] = [];
  for (const item of items) {
    const last = batches[batches.length - 1];
    if (last?.kind === item.kind) last.lines.push(item.line);
    else batches.push({ kind: item.kind, lines: [item.line] });
  }
  return batches;
}

export type MergedLogKind = 'power-lines' | 'loading-lines' | 'decks-lines';

/**
 * Decks 行是否应在该事件时刻之前发出。
 * 与 catchup 交错同口径：无时间的事件不提前带时间的 Decks；同时刻 Decks 在前。
 */
export function deckLineDueAt(deckAt: number | null, eventAt: number | null): boolean {
  if (eventAt == null) return deckAt == null;
  return deckAt == null || deckAt <= eventAt;
}

/**
 * 把 Decks 行按日志时间插入 Power/Loading 批次（实时 tick 与 catchup 共用）。
 * 无 Decks 时原样返回；无 Power/Loading 时整批 Decks 一次发出。
 */
export function interleaveDecksIntoBatches(
  batches: readonly { kind: 'power-lines' | 'loading-lines'; lines: readonly string[] }[],
  decksLines: readonly string[],
  decksAnchorMs = 0,
  powerAnchorMs = 0,
  loadingAnchorMs = 0,
): { kind: MergedLogKind; lines: string[] }[] {
  if (!decksLines.length) {
    return batches.map((batch) => ({ kind: batch.kind, lines: [...batch.lines] }));
  }
  if (!batches.length) return [{ kind: 'decks-lines', lines: [...decksLines] }];
  const deckTimes = unfoldedAnchoredLogTimes(decksLines, decksAnchorMs);
  const decks = decksLines.map((line, index) => ({ line, at: deckTimes[index] }));
  let deckIndex = 0;
  const out: { kind: MergedLogKind; lines: string[] }[] = [];
  const push = (kind: MergedLogKind, lines: readonly string[]): void => {
    if (!lines.length) return;
    const last = out[out.length - 1];
    if (last?.kind === kind) {
      // 不用 push(...lines)：参数展开在极端行数下栈溢出（L-24）
      for (const line of lines) last.lines.push(line);
    } else {
      out.push({ kind, lines: [...lines] });
    }
  };
  const emitDecksThrough = (at: number | null): void => {
    const due: string[] = [];
    while (deckIndex < decks.length && deckLineDueAt(decks[deckIndex].at, at)) {
      due.push(decks[deckIndex].line);
      deckIndex++;
    }
    push('decks-lines', due);
  };
  for (const batch of batches) {
    const anchor = batch.kind === 'loading-lines' ? loadingAnchorMs : powerAnchorMs;
    let pending: string[] = [];
    const flushPending = (): void => {
      push(batch.kind, pending);
      pending = [];
    };
    for (const line of batch.lines) {
      // Decks 已发完就不再逐行算时间（正则 + 两个 Date 是 catchup 主线程的大头，L-06）
      if (deckIndex < decks.length) {
        const at = anchoredLogTime(line, anchor);
        if (deckLineDueAt(decks[deckIndex].at, at)) {
          flushPending();
          emitDecksThrough(at);
        }
      }
      pending.push(line);
    }
    flushPending();
  }
  if (deckIndex < decks.length) {
    push(
      'decks-lines',
      decks.slice(deckIndex).map((item) => item.line),
    );
  }
  return out;
}

/** 读取 fd 的 [start, end) 字节区间（end 之后的新写入不会被读到） */
function readRange(fd: number, start: number, end: number): Buffer {
  const len = Math.max(0, end - start);
  const buf = Buffer.alloc(len);
  let off = 0;
  while (off < len) {
    const n = fs.readSync(fd, buf, off, len - off, start + off);
    if (n <= 0) break;
    off += n;
  }
  return off === len ? buf : buf.subarray(0, off);
}

/**
 * 分块任务：每处理完一个 64 KiB 窗口 `yield` 一次，返回值是最终结果。
 * 调用方要么同步抽干（小文件 / 导出给测试的纯函数），要么由 LogWatcher 的
 * 追赶泵按 setImmediate 逐块推进——后者是 L1 不阻塞主线程的唯一机制。
 */
type Chunked<T> = Generator<ChunkTick, T, void>;
/** 让出点携带本块处理的字节数，供追赶进度累计（不参与控制流） */
interface ChunkTick {
  bytes: number;
}

/** 同步抽干一个分块任务（小文件路径与纯函数导出用；不得用于 Power.log 追赶） */
function drainChunked<T>(gen: Chunked<T>): T {
  let step = gen.next();
  while (!step.done) step = gen.next();
  return step.value;
}

/**
 * 从文件末尾向前分块扫描 marker（ASCII），返回其最后一次出现的字节偏移；不存在返回 -1。
 * 相邻窗口重叠 marker.length-1 字节，覆盖跨块边界的匹配，同时保证单次读取不超过分块上限。
 * minPos 限定扫描下界（含），用于给回溯扫描设上限，避免超大文件全量反扫。
 */
function* scanLastMarker(fd: number, size: number, marker: string, minPos = 0): Chunked<number> {
  const mark = Buffer.from(marker, 'utf8');
  if (size - minPos < mark.length) return -1;
  const overlap = mark.length - 1;
  let end = size;
  while (end > minPos) {
    const start = Math.max(minPos, end - CATCHUP_CHUNK);
    const buf = readRange(fd, start, end);
    yield { bytes: buf.length };
    const idx = buf.lastIndexOf(mark);
    if (idx >= 0) return start + idx;
    if (start === minPos) break;
    end = start + overlap;
  }
  return -1;
}

/**
 * 正向分块扫描窗口内**全部** CREATE_GAME 偏移（L1）：应用启动前同会话已打完的对局
 * 也要补记，因此追赶起点取窗口内最早的一局而不是最后一局。
 * 超过 maxGames 时丢弃最早的若干局，保证重放窗口有界。
 */
function* scanMarkerOffsets(
  fd: number,
  size: number,
  marker: string,
  minPos: number,
  maxGames: number,
): Chunked<number[]> {
  const mark = Buffer.from(marker, 'utf8');
  const out: number[] = [];
  if (size - minPos < mark.length) return out;
  const overlap = mark.length - 1;
  let pos = minPos;
  while (pos < size) {
    const end = Math.min(size, pos + CATCHUP_CHUNK);
    const buf = readRange(fd, pos, end);
    yield { bytes: buf.length };
    let at = buf.indexOf(mark);
    while (at >= 0) {
      const absolute = pos + at;
      // 重叠窗口会把跨界匹配报两次；偏移单调递增，重复直接跳过
      if (!out.length || absolute > out[out.length - 1]) out.push(absolute);
      at = buf.indexOf(mark, at + 1);
    }
    while (out.length > maxGames) out.shift();
    if (end >= size) break;
    pos = end - overlap;
  }
  return out;
}

/** 一次反扫同时找最近的任一 marker，避免观战 Begin/End 各扫描一遍。 */
function* scanLastAnyMarker(
  fd: number,
  size: number,
  markers: readonly string[],
  minPos = 0,
): Chunked<{ marker: string; pos: number } | null> {
  const marks = markers.map((marker) => ({ marker, bytes: Buffer.from(marker, 'utf8') }));
  let longest = 0;
  for (const item of marks) longest = Math.max(longest, item.bytes.length);
  const overlap = longest - 1;
  let end = size;
  while (end > minPos) {
    const start = Math.max(minPos, end - CATCHUP_CHUNK);
    const buf = readRange(fd, start, end);
    yield { bytes: buf.length };
    let best: { marker: string; pos: number } | null = null;
    for (const item of marks) {
      const idx = buf.lastIndexOf(item.bytes);
      if (idx >= 0 && (!best || start + idx > best.pos)) {
        best = { marker: item.marker, pos: start + idx };
      }
    }
    if (best) return best;
    if (start === minPos) break;
    end = start + overlap;
  }
  return null;
}

/** pos 所在行的行首字节偏移；有界扫描下界可额外回看一个分块以补全跨界行首。 */
function* scanLineStart(fd: number, pos: number, minPos = 0): Chunked<number | null> {
  const lineMin = minPos > 0 ? Math.max(0, minPos - CATCHUP_CHUNK) : 0;
  let end = pos;
  while (end > lineMin) {
    const start = Math.max(lineMin, end - CATCHUP_CHUNK);
    const buf = readRange(fd, start, end);
    yield { bytes: buf.length };
    const nl = buf.lastIndexOf(0x0a);
    if (nl >= 0) return start + nl + 1;
    end = start;
  }
  return lineMin === 0 ? 0 : null;
}

/** 同步版行首定位：小文件整读路径与测试用；Power.log 追赶走 scanLineStart。 */
export function findLineStart(fd: number, pos: number, minPos = 0): number | null {
  return drainChunked(scanLineStart(fd, pos, minPos));
}

/**
 * 行是否超过字节上限。阈值是字节常量而 string.length 是 UTF-16 码元数（中文差 3 倍，L-25）：
 * 码元数 ×3 仍不到上限时免算，否则按真实 UTF-8 字节数判。
 */
export function lineExceedsBytes(line: string, maxBytes: number): boolean {
  if (line.length * 3 <= maxBytes) return false;
  if (line.length > maxBytes) return true;
  return Buffer.byteLength(line, 'utf8') > maxBytes;
}

/** 关闭 fd 不抛错：读取路径的 finally 里关闭失败不得盖掉主路径的结果。 */
function closeFdQuietly(fd: number | undefined): void {
  if (fd === undefined) return;
  try {
    fs.closeSync(fd);
  } catch {
    /* ignore */
  }
}

class Tail {
  private offset = 0;
  private remainder: Buffer = Buffer.alloc(0);
  private droppingOversizedLine = false;
  /** 最近一次 stat 的文件 mtime，用于把无日期日志时间锚到绝对日期。 */
  anchorMs = 0;
  /** 最近一次 readNew 是否观察到文件变长/截断 */
  grew = false;
  /**
   * 增量读失败的连续次数与最近一条错误码（P2-14）。追赶阶段的失败预算只覆盖 CatchupSlot，
   * 收口进增量模式后 readNew 的两处 catch 原本完全静默——记牌器停住却没有任何可诊断信息。
   * ENOENT 不计（文件尚未生成是常态，与 readCatchupWholeFile 同口径）。
   */
  consecutiveFailures = 0;
  lastError = '';

  constructor(public file: string) {}

  private noteReadFailure(err: unknown): void {
    if ((err as NodeJS.ErrnoException)?.code === 'ENOENT') {
      this.clearReadFailure();
      return;
    }
    this.consecutiveFailures++;
    this.lastError = errorLabel(err);
  }

  private clearReadFailure(): void {
    this.consecutiveFailures = 0;
    this.lastError = '';
  }

  /** 返回新增的完整行 */
  readNew(): string[] {
    this.grew = false;
    let size: number;
    try {
      const stat = fs.statSync(this.file);
      size = stat.size;
      this.anchorMs = stat.mtimeMs;
      // 这里不清零：stat 成功只说明文件存在，随后的 openSync/readSync 仍可能被独占挡住。
      // 清零放在真正读到内容（或确认无新增）之后，否则失败计数每 tick 都被抹平（永远到不了阈值）。
    } catch (err) {
      this.noteReadFailure(err);
      return [];
    }
    if (size < this.offset) {
      // 文件被截断，从头开始
      this.offset = 0;
      this.remainder = Buffer.alloc(0);
      this.droppingOversizedLine = false;
      this.grew = true;
    }
    if (size === this.offset) {
      this.clearReadFailure();
      return [];
    }
    this.grew = true;

    let fd: number | undefined;
    try {
      fd = fs.openSync(this.file, 'r');
      const len = Math.min(size - this.offset, MAX_TAIL_READ_BYTES);
      const buf = Buffer.allocUnsafe(len);
      const read = fs.readSync(fd, buf, 0, len, this.offset);
      this.clearReadFailure();
      if (read <= 0) return [];
      const fromFileStart = this.offset === 0;
      this.offset += read;
      const chunk = buf.subarray(0, read);
      let data = Buffer.concat([this.remainder, chunk]);
      // 从文件头起读时剥 UTF-8 BOM（EF BB BF），否则首行被解析器的行首锚定丢掉
      if (
        fromFileStart &&
        data.length >= 3 &&
        data[0] === 0xef &&
        data[1] === 0xbb &&
        data[2] === 0xbf
      ) {
        data = data.subarray(3);
      }
      this.remainder = Buffer.alloc(0);
      if (this.droppingOversizedLine) {
        const firstNl = data.indexOf(0x0a);
        if (firstNl < 0) return [];
        data = data.subarray(firstNl + 1);
        this.droppingOversizedLine = false;
      }
      const lastNl = data.lastIndexOf(0x0a);
      if (lastNl < 0) {
        if (data.length > MAX_TAIL_LINE_BYTES || data.includes(0)) {
          this.droppingOversizedLine = true;
        } else {
          this.remainder = Buffer.from(data);
        }
        return [];
      }
      const trailing = data.subarray(lastNl + 1);
      if (trailing.length > MAX_TAIL_LINE_BYTES || trailing.includes(0)) {
        this.droppingOversizedLine = true;
      } else {
        this.remainder = Buffer.from(trailing);
      }
      data = data.subarray(0, lastNl);
      return data
        .toString('utf8')
        .split('\n')
        .map((l) => (l.endsWith('\r') ? l.slice(0, -1) : l))
        .filter(
          (l) => l.length > 0 && !lineExceedsBytes(l, MAX_TAIL_LINE_BYTES) && !l.includes('\0'),
        );
    } catch (err) {
      // openSync / readSync 失败（杀软实时扫描 / OneDrive / 备份软件短暂独占 → EBUSY/EACCES）：
      // 计数并留下错误码，由 LogWatcher 连续失败达阈值后经 ingestError 透出（P2-14）
      this.noteReadFailure(err);
      return [];
    } finally {
      closeFdQuietly(fd);
    }
  }

  /** 把增量读取起点定位到指定字节偏移（追赶解析结束的行边界） */
  seekTo(offset: number): void {
    this.offset = Math.max(0, offset);
    this.remainder = Buffer.alloc(0);
    this.droppingOversizedLine = false;
  }
}

/** 单个日志文件的追赶状态（L-02：每文件独立 pending + 失败计数 / 时间预算） */
interface CatchupSlot {
  name: string;
  pending: boolean;
  failures: number;
  /** 首次失败的墙钟（nowMs）；0 = 尚未失败 */
  firstFailureAt: number;
  lastError: string;
  /** 超预算后已跳过追赶、只做增量 */
  degraded: boolean;
}

function newCatchupSlot(name: string): CatchupSlot {
  return { name, pending: false, failures: 0, firstFailureAt: 0, lastError: '', degraded: false };
}

/** 追赶尝试结果：未完成时带错误码 / 文案供失败计数与透出 */
type CatchupAttempt = { completed: true } | { completed: false; error: string };

/** 追赶阶段：scan=反向/正向定位对局锚点；replay=分块回放日志行 */
export type CatchupPhase = 'scan' | 'replay';
export interface CatchupProgress {
  phase: CatchupPhase;
  bytesDone: number;
  bytesTotal: number;
}

function errorLabel(err: unknown): string {
  const e = err as NodeJS.ErrnoException;
  return e?.code || (err instanceof Error ? err.message : String(err));
}

export class LogWatcher extends EventEmitter {
  private timer: ReturnType<typeof setInterval> | null = null;
  private currentDir: string | null = null;
  private tails: Tail[] = [];
  private pollMs = ACTIVE_POLL_MS;
  private lastGrowthAt = 0;
  private dirCache: { root: string; latest: string | null; at: number; rootMtime: number } | null =
    null;
  private powerStillTicks = 0;
  private lastSeenPowerSize = -1;
  private nowMs: () => number;
  /** 四个日志文件各自独立的追赶状态（任一文件持续失败不再卡死其它文件，L-02） */
  private catchup = {
    power: newCatchupSlot('Power.log'),
    decks: newCatchupSlot('Decks.log'),
    loading: newCatchupSlot('LoadingScreen.log'),
    arena: newCatchupSlot('Arena.log'),
  };
  private pendingDecksLines: string[] = [];
  private pendingDecksAnchor = 0;
  /** 已透出的增量读故障签名（P2-14）：变化才 warn + emit('status') */
  private tailReadHealthKey = '';
  logsDir?: string;

  /**
   * 追赶分块泵（L1）。追赶不再在 tick 里同步跑完：每 64 KiB 让出一次，
   * 由 scheduleStep（默认 setImmediate）推进，主线程单次占用限于一个分块。
   */
  private catchupRun: Chunked<void> | null = null;
  private catchupPumping = false;
  private catchupIdleWaiters: (() => void)[] = [];
  /** 会话代际：initSession / detachSession 递增，在途的旧追赶据此作废 */
  private sessionGeneration = 0;
  private catchupProgressState: CatchupProgress | null = null;
  private lastProgressEmitAt = 0;
  private scheduleStep: (step: () => void) => void;

  /**
   * 摄入健康状态：某文件追赶超预算被跳过时给出文案（主进程 buildState 合并进
   * AppState.hs.logIngestError）；会话解除 / 新会话开始时清空。
   */
  get ingestError(): string | undefined {
    const parts: string[] = [];
    for (const slot of Object.values(this.catchup)) {
      if (slot.degraded) {
        parts.push(
          `${slot.name}: ${slot.lastError || 'read failed'} ×${slot.failures}, catchup skipped`,
        );
      }
    }
    // P2-14：增量阶段的读失败与追赶降级同一通道透出，不再只在追赶期才有诊断信息
    parts.push(...this.tailReadErrors());
    return parts.length ? parts.join('; ') : undefined;
  }

  /** 连续失败已达阈值的增量读文案（P2-14）；未达阈值不打扰（瞬时 EBUSY 常见） */
  private tailReadErrors(): string[] {
    const out: string[] = [];
    for (const tail of this.tails) {
      if (tail.consecutiveFailures < INCREMENTAL_READ_ALERT_FAILURES) continue;
      out.push(
        `${path.basename(tail.file)}: ${tail.lastError || 'read failed'} ` +
          `×${tail.consecutiveFailures}, incremental read failing`,
      );
    }
    return out;
  }

  /**
   * 增量读健康度同步（P2-14）：进入 / 离开「持续读失败」状态或错误码变化时
   * console.warn 一次并 emit('status')，稳态不重复打扰。
   */
  private syncTailReadHealth(): void {
    const key = this.tails
      .filter((tail) => tail.consecutiveFailures >= INCREMENTAL_READ_ALERT_FAILURES)
      .map((tail) => `${path.basename(tail.file)}:${tail.lastError}`)
      .join('|');
    if (key === this.tailReadHealthKey) return;
    if (key) console.warn('[logWatcher] incremental read failing:', key);
    this.tailReadHealthKey = key;
    this.emit('status');
  }

  private get anyCatchupPending(): boolean {
    return Object.values(this.catchup).some((slot) => slot.pending);
  }

  private resetCatchupSlots(): void {
    this.catchup = {
      power: newCatchupSlot('Power.log'),
      decks: newCatchupSlot('Decks.log'),
      loading: newCatchupSlot('LoadingScreen.log'),
      arena: newCatchupSlot('Arena.log'),
    };
  }

  /**
   * @param getHsDir 炉石安装目录（含 Logs）
   * @param isHsRunning 可选。返回 false 时降频；未提供或返回 true 时仅按日志静默降频。
   *                    保持可选以兼容既有 `new LogWatcher(getHsDir)` 测试。
   * @param nowMs 可选墙钟（测试注入）；缺省 Date.now。
   */
  constructor(
    private getHsDir: () => string,
    private isHsRunning?: () => boolean,
    nowMs?: () => number,
    scheduleStep?: (step: () => void) => void,
  ) {
    super();
    this.nowMs = nowMs ?? Date.now;
    this.scheduleStep = scheduleStep ?? ((step) => void setImmediate(step));
  }

  /**
   * 追赶进度（L1）：主进程合并进 AppState.hs.catchup，状态页/悬浮层据此显示
   * “正在追赶历史日志”。空闲时 undefined。
   */
  get catchupProgress(): CatchupProgress | undefined {
    return this.catchupProgressState ?? undefined;
  }

  /** 当前这轮分块追赶收口后 resolve（测试用；生产路径由 tick 自行推进）。 */
  catchupIdle(): Promise<void> {
    if (!this.catchupPumping) return Promise.resolve();
    return new Promise<void>((resolve) => this.catchupIdleWaiters.push(resolve));
  }

  /** 启动或继续追赶泵；已在途时直接返回（tick 每 400ms 都会调一次） */
  private pumpCatchup(): void {
    if (this.catchupPumping) return;
    const [powerTail, decksTail, loadingTail, arenaTail] = this.tails;
    if (!powerTail || !decksTail || !loadingTail || !arenaTail) return;
    this.catchupRun = this.runInitialCatchup(powerTail, decksTail, loadingTail, arenaTail);
    this.catchupPumping = true;
    this.stepCatchup(this.sessionGeneration);
  }

  /** 推进一个分块；未完成就把下一块交给 scheduleStep，让出事件循环 */
  private stepCatchup(generation: number): void {
    const run = this.catchupRun;
    if (!run || generation !== this.sessionGeneration) {
      this.finishCatchupPump();
      return;
    }
    let done = true;
    try {
      const step = run.next();
      done = !!step.done;
      if (!done && step.value) this.noteCatchupChunk(step.value.bytes);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      console.warn('[logWatcher] catchup step failed:', msg);
    }
    if (done) {
      this.finishCatchupPump();
      return;
    }
    this.scheduleStep(() => this.stepCatchup(generation));
  }

  private finishCatchupPump(): void {
    this.catchupRun = null;
    this.catchupPumping = false;
    this.setCatchupProgress(null, true);
    const waiters = this.catchupIdleWaiters;
    this.catchupIdleWaiters = [];
    for (const resolve of waiters) resolve();
  }

  /** 会话切换 / 解除：作废在途追赶（生成器 finally 负责关 fd 与配对观战守卫） */
  private cancelCatchup(): void {
    this.sessionGeneration++;
    const run = this.catchupRun;
    this.catchupRun = null;
    if (run) {
      try {
        run.return(undefined);
      } catch (err) {
        console.warn('[logWatcher] catchup cancel failed:', err);
      }
    }
    if (this.catchupPumping) this.finishCatchupPump();
    else this.setCatchupProgress(null, true);
  }

  private setCatchupProgress(next: CatchupProgress | null, force = false): void {
    const had = !!this.catchupProgressState;
    this.catchupProgressState = next;
    if (!next) {
      if (had || force) {
        this.lastProgressEmitAt = 0;
        if (had) this.emit('status');
      }
      return;
    }
    const now = this.nowMs();
    if (!force && !had) {
      this.lastProgressEmitAt = now;
      this.emit('status');
      return;
    }
    if (now - this.lastProgressEmitAt < CATCHUP_PROGRESS_MS) return;
    this.lastProgressEmitAt = now;
    this.emit('status');
  }

  private beginCatchupPhase(phase: CatchupPhase, bytesTotal: number): void {
    this.setCatchupProgress({ phase, bytesDone: 0, bytesTotal: Math.max(0, bytesTotal) });
  }

  private noteCatchupChunk(bytes: number): void {
    const current = this.catchupProgressState;
    if (!current) return;
    this.setCatchupProgress({
      ...current,
      bytesDone: Math.min(current.bytesTotal, current.bytesDone + Math.max(0, bytes)),
    });
  }

  start(): void {
    if (this.timer) return;
    this.pollMs = this.desiredPollMs();
    this.timer = setInterval(() => this.tick(), this.pollMs);
    this.tick();
  }

  stop(): void {
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
  }

  private desiredPollMs(): number {
    const now = this.nowMs();
    // 刚有增长：即使进程检测滞后，也保持高频以免漏行
    if (this.lastGrowthAt > 0 && now - this.lastGrowthAt < IDLE_AFTER_MS) {
      return ACTIVE_POLL_MS;
    }
    if (this.isHsRunning?.() === false) return IDLE_POLL_MS;
    // P2-14：增量读正在失败时 grew 恒 false、lastGrowthAt 不再更新，按原逻辑会降到 IDLE
    // 轮询——表现得像「炉石没在跑」。读失败期间保持高频，恢复后第一时间跟上。
    if (this.tails.some((tail) => tail.consecutiveFailures > 0)) return ACTIVE_POLL_MS;
    if (this.lastGrowthAt > 0 && now - this.lastGrowthAt >= IDLE_AFTER_MS) {
      return IDLE_POLL_MS;
    }
    return ACTIVE_POLL_MS;
  }

  private syncPollInterval(): void {
    if (!this.timer) return;
    const ms = this.desiredPollMs();
    if (ms === this.pollMs) return;
    clearInterval(this.timer);
    this.pollMs = ms;
    this.timer = setInterval(() => this.tick(), ms);
  }

  /** 当前日志根失效时彻底解除旧会话，避免路径恢复/切换后继续使用旧 Tail。 */
  private detachSession(): void {
    const hadSession =
      this.currentDir !== null || this.tails.length > 0 || this.logsDir !== undefined;
    this.cancelCatchup();
    this.currentDir = null;
    this.tails = [];
    this.logsDir = undefined;
    this.dirCache = null;
    this.lastGrowthAt = 0;
    this.resetPowerStall();
    this.resetCatchupSlots();
    this.pendingDecksLines = [];
    this.pendingDecksAnchor = 0;
    this.tailReadHealthKey = '';
    if (hadSession) {
      this.emit('session-detached');
      this.emit('status');
    }
  }

  private resetPowerStall(): void {
    this.powerStillTicks = 0;
    this.lastSeenPowerSize = -1;
  }

  private logsRootMtime(logsRoot: string): number {
    try {
      return fs.statSync(logsRoot).mtimeMs;
    } catch {
      return 0;
    }
  }

  /** 当前会话 Power.log 无增长则累加 stall，供缓存期内决定是否强制 readdir */
  private notePowerLogStill(sessionDir: string): void {
    const powerFile = path.join(sessionDir, 'Power.log');
    let size: number;
    try {
      size = fs.statSync(powerFile).size;
    } catch {
      size = -1;
    }
    if (size === this.lastSeenPowerSize) this.powerStillTicks++;
    else {
      this.powerStillTicks = 0;
      this.lastSeenPowerSize = size;
    }
  }

  private latestSessionDir(logsRoot: string): string | null {
    const now = this.nowMs();
    // 已锁定会话后才缓存目录列表；尚未找到会话时每 tick 重扫，避免启动漏检。
    // 缓存期内仍做轻量 Logs mtime 探测 + Power 静止 stall，避免漏切新局。
    if (
      this.currentDir &&
      this.dirCache &&
      this.dirCache.root === logsRoot &&
      now - this.dirCache.at < DIR_CACHE_MS
    ) {
      const rootChanged = this.logsRootMtime(logsRoot) !== this.dirCache.rootMtime;
      const stalled = this.powerStillTicks >= DIR_CACHE_STALL_TICKS;
      if (!rootChanged && !stalled) return this.dirCache.latest;
    }
    // 每次真实 readdir 后重置 stall：静止只触发一次强制扫描并重新计数，
    // 否则日志一停（菜单/局间）stall 会闩住缓存旁路，退化成每 tick readdir。
    this.powerStillTicks = 0;
    let dirs: string[];
    try {
      dirs = fs
        .readdirSync(logsRoot)
        .filter((d) => d.startsWith('Hearthstone_'))
        .sort();
    } catch {
      this.dirCache = {
        root: logsRoot,
        latest: null,
        at: now,
        rootMtime: this.logsRootMtime(logsRoot),
      };
      return null;
    }
    const latest = dirs.length === 0 ? null : path.join(logsRoot, dirs[dirs.length - 1]);
    this.dirCache = { root: logsRoot, latest, at: now, rootMtime: this.logsRootMtime(logsRoot) };
    return latest;
  }

  /** 上一次 tick 失败的消息；相同错误只告警一次，防 400ms 轮询刷屏（D7 复核） */
  private lastTickErrorMsg = '';

  private tick(): void {
    try {
      this.tickInner();
      this.lastTickErrorMsg = '';
    } catch (err) {
      // 单次失败不中断轮询；但必须留痕——静默吞掉会让整批日志丢失不可诊断
      const msg = err instanceof Error ? err.message : String(err);
      if (msg !== this.lastTickErrorMsg) {
        this.lastTickErrorMsg = msg;
        console.warn('[logWatcher] tick failed:', err);
      }
    } finally {
      this.syncPollInterval();
    }
  }

  private tickInner(): void {
    let hsDir: string;
    try {
      hsDir = this.getHsDir();
    } catch {
      this.detachSession();
      return;
    }
    if (!hsDir) {
      this.detachSession();
      return;
    }
    const logsRoot = path.join(hsDir, 'Logs');
    if (!fs.existsSync(logsRoot)) {
      this.detachSession();
      return;
    }
    if (this.currentDir) this.notePowerLogStill(this.currentDir);
    const latest = this.latestSessionDir(logsRoot);
    if (!latest) {
      this.detachSession();
      return;
    }

    if (latest !== this.currentDir) {
      this.currentDir = latest;
      this.logsDir = latest;
      this.lastGrowthAt = this.nowMs();
      this.resetPowerStall();
      this.initSession(latest);
      return;
    }

    // 增量读取。Power/Loading 是独立文件：按各行日志时间稳定归并，
    // 不能因一个离场事件把整批 Loading 延后，否则同批的新局会被旧离场清空。
    // Decks 同样按时间交错进该流，与 catchup 同口径（不能整批 Decks 先于 Power）。
    const [powerTail, decksTail, loadingTail, arenaTail] = this.tails;
    if (!powerTail || !decksTail || !loadingTail || !arenaTail) return;
    // 追赶未全部收口（完成或超预算降级）前不做增量读：每个文件都有失败预算，等待有界
    if (this.anyCatchupPending) {
      this.pumpCatchup();
      return;
    }

    const decksLines = decksTail.readNew();
    const loadingLines = loadingTail.readNew();
    const arenaLines = arenaTail.readNew();
    const powerLines = powerTail.readNew();

    if (arenaLines.length) this.emit('arena-lines', arenaLines, false);
    for (const batch of interleaveDecksIntoBatches(
      mergePowerLoadingLines(powerLines, loadingLines, powerTail.anchorMs, loadingTail.anchorMs),
      decksLines,
      decksTail.anchorMs,
      powerTail.anchorMs,
      loadingTail.anchorMs,
    )) {
      this.emit(batch.kind, batch.lines, false);
    }

    if (powerTail.grew || decksTail.grew || loadingTail.grew || arenaTail.grew) {
      this.lastGrowthAt = this.nowMs();
    }
    this.syncTailReadHealth();
  }

  /**
   * 新会话：对已有内容做一次追赶解析，然后进入增量模式。
   *
   * 两条不变式（修复历史丢行/大文件问题）：
   * 1. 每个文件先记录读取时刻的大小，追赶后把增量偏移设到"已解析的最后一个行边界"，
   *    而不是无条件 seek 到当前文件末尾——追赶期间炉石新写入的字节留给增量轮询，
   *    否则这些行会被永久跳过；
   * 2. Power.log 长会话可达数百 MB，不整读进内存：从文件末尾分块反向扫描
   *    最近一局 CREATE_GAME，只读取该行到记录大小之间的尾部。
   */
  private initSession(dir: string): void {
    const powerFile = path.join(dir, 'Power.log');
    const decksFile = path.join(dir, 'Decks.log');
    const loadingFile = path.join(dir, 'LoadingScreen.log');
    const arenaFile = path.join(dir, 'Arena.log');
    this.tails = [
      new Tail(powerFile),
      new Tail(decksFile),
      new Tail(loadingFile),
      new Tail(arenaFile),
    ];
    // 上一会话的追赶必须先作废：生成器 finally 关 fd 并配对观战守卫，
    // 否则旧 fd 的分块还会往新会话里喷行
    this.cancelCatchup();
    this.emit('session', dir);

    this.resetCatchupSlots();
    for (const slot of Object.values(this.catchup)) slot.pending = true;
    this.pendingDecksLines = [];
    this.pendingDecksAnchor = 0;
    this.tailReadHealthKey = '';
    this.pumpCatchup();
    this.emit('status');
  }

  /**
   * 初始化追赶：每个文件独立重试、独立失败预算（L-02）。
   * 顺序约束只保留必要的：Power 等 Decks（交错需要存量 Decks 行）与 Loading（离场事件须先于
   * 对局回放）收口后再追；Arena 与三者无关，独立进行。瞬时 EIO 在预算内照常重试，不降级成实时重放；
   * 超预算才 seekTo(size) 进增量并经 ingestError 透出。
   */
  private *runInitialCatchup(
    powerTail: Tail,
    decksTail: Tail,
    loadingTail: Tail,
    arenaTail: Tail,
  ): Chunked<void> {
    const { power, decks, loading, arena } = this.catchup;
    if (decks.pending) {
      const result = this.readCatchupWholeFile(decksTail);
      if (result.completed) {
        decks.pending = false;
        this.pendingDecksLines = result.lines;
        this.pendingDecksAnchor = decksTail.anchorMs;
      } else if (this.noteCatchupFailure(decks, result.error, decksTail)) {
        this.pendingDecksLines = [];
        this.pendingDecksAnchor = decksTail.anchorMs;
      }
    }
    if (loading.pending) {
      const result = this.catchupWholeFile(loadingTail, 'loading-lines');
      if (result.completed) loading.pending = false;
      else this.noteCatchupFailure(loading, result.error, loadingTail);
    }
    if (arena.pending) {
      const result = this.catchupWholeFile(arenaTail, 'arena-lines');
      if (result.completed) arena.pending = false;
      else this.noteCatchupFailure(arena, result.error, arenaTail);
    }
    if (power.pending && !decks.pending && !loading.pending) {
      const result = yield* this.catchupPowerLog(
        powerTail,
        this.pendingDecksLines,
        this.pendingDecksAnchor,
      );
      if (result.completed) {
        power.pending = false;
        this.pendingDecksLines = [];
        this.pendingDecksAnchor = 0;
      } else if (this.noteCatchupFailure(power, result.error, powerTail)) {
        // 存量 Decks 仍整批下发（卡组绑定不依赖 Power 回放）；Power 的追赶阶段就此结束
        if (this.pendingDecksLines.length)
          this.emit('decks-lines', [...this.pendingDecksLines], true);
        this.pendingDecksLines = [];
        this.pendingDecksAnchor = 0;
        this.emit('power-catchup-end');
      }
    }
  }

  /**
   * 记一次追赶失败；超过次数或时间预算即降级：偏移放到当前文件尾（读不到大小则 0），
   * 标记 degraded 并发 status 让状态页立即显示。返回是否已降级（调用方据此收口）。
   */
  private noteCatchupFailure(slot: CatchupSlot, error: string, tail: Tail): boolean {
    const now = this.nowMs();
    slot.failures++;
    slot.lastError = error;
    if (!slot.firstFailureAt) slot.firstFailureAt = now;
    const overBudget =
      slot.failures >= CATCHUP_MAX_FAILURES || now - slot.firstFailureAt >= CATCHUP_FAIL_BUDGET_MS;
    if (!overBudget) return false;
    let size: number;
    try {
      size = fs.statSync(tail.file).size;
    } catch {
      // 连 stat 都失败：偏移放到 0，后续增量读会按"文件变短"重新从头追
      size = 0;
    }
    tail.seekTo(size);
    slot.pending = false;
    slot.degraded = true;
    console.warn(
      `[logWatcher] ${slot.name} catchup failed ${slot.failures}× (${error}); skipped to offset ${size}, incremental only`,
    );
    this.emit('status');
    return true;
  }

  /**
   * 固定大小分块流式回放 Power.log 的 [start, end)。
   * 只发出以 LF 结束的完整行，返回最后一个完整行后的绝对字节偏移；
   * 尾部半行不缓存于此，Tail 会从该偏移重新读取并在后续写完时拼接。
   */
  private *streamCatchupPower(
    fd: number,
    start: number,
    end: number,
    decksLines: readonly string[] = [],
    decksAnchor = 0,
    powerAnchor = 0,
  ): Chunked<number> {
    if (end <= start) return start;
    const readBuf = Buffer.allocUnsafe(CATCHUP_CHUNK);
    const decoder = new StringDecoder('utf8');
    let pending = '';
    let droppingOversizedLine = false;
    let pos = start;
    let lineBoundary = start;
    let firstChunk = true;
    let deckIndex = 0;
    const deckTimes = unfoldedAnchoredLogTimes(decksLines, decksAnchor);
    const decks = decksLines.map((line, index) => ({
      line,
      at: deckTimes[index],
    }));
    const emitDecksThrough = (at: number | null) => {
      const due: string[] = [];
      while (deckIndex < decks.length && deckLineDueAt(decks[deckIndex].at, at)) {
        due.push(decks[deckIndex].line);
        deckIndex++;
      }
      if (due.length) this.emit('decks-lines', due, true);
    };

    while (pos < end) {
      const wanted = Math.min(readBuf.length, end - pos);
      const n = fs.readSync(fd, readBuf, 0, wanted, pos);
      if (n <= 0) break;
      const chunk = readBuf.subarray(0, n);
      const lastNlByte = chunk.lastIndexOf(0x0a);
      if (lastNlByte >= 0) lineBoundary = pos + lastNlByte + 1;

      // 从文件头起读的首块可能带 BOM；只可能出现在文件开头
      const text =
        firstChunk && start === 0 ? stripBom(decoder.write(chunk)) : decoder.write(chunk);
      firstChunk = false;
      const lines: string[] = [];
      let cursor = 0;
      while (cursor < text.length) {
        const nl = text.indexOf('\n', cursor);
        const terminated = nl >= 0;
        const segment = text.slice(cursor, terminated ? nl : text.length);

        if (droppingOversizedLine) {
          if (terminated) droppingOversizedLine = false;
        } else if (
          segment.includes('\0') ||
          pending.length + segment.length > MAX_CATCHUP_LINE_CHARS
        ) {
          // 正常 Power.log 不含 NUL，单行也远小于 1MiB；损坏行整行丢弃而不拆成伪行。
          pending = '';
          droppingOversizedLine = !terminated;
        } else {
          pending += segment;
          if (terminated) {
            const line = pending.endsWith('\r') ? pending.slice(0, -1) : pending;
            if (line.length > 0) lines.push(line);
            pending = '';
          }
        }

        if (!terminated) break;
        cursor = nl + 1;
      }
      if (lines.length) {
        let pendingPower: string[] = [];
        const flushPower = () => {
          if (!pendingPower.length) return;
          this.emit('power-lines', pendingPower, true, false);
          pendingPower = [];
        };
        for (const line of lines) {
          // Decks 已发完就不再逐行算时间：30 万行 catchup 里这一步占解析器耗时的 30–44%（L-06）
          const nextDeck = decks[deckIndex];
          if (nextDeck) {
            const at = anchoredLogTime(line, powerAnchor);
            if (deckLineDueAt(nextDeck.at, at)) {
              flushPower();
              emitDecksThrough(at);
            }
          }
          pendingPower.push(line);
        }
        flushPower();
      }
      pos += n;
      // 每块让出一次：追赶期间主线程单次占用 = 一个 64 KiB 块的解析（L1）
      yield { bytes: n };
    }
    if (deckIndex < decks.length) {
      this.emit(
        'decks-lines',
        decks.slice(deckIndex).map((item) => item.line),
        true,
      );
    }

    return lineBoundary;
  }

  private readCatchupWholeFile(
    tail: Tail,
  ): { completed: true; lines: string[] } | { completed: false; error: string } {
    let fd: number | undefined;
    try {
      fd = fs.openSync(tail.file, 'r');
      const stat = fs.fstatSync(fd);
      const size = stat.size;
      tail.anchorMs = stat.mtimeMs;
      const hinted = wholeCatchupStart(size);
      const start =
        hinted > 0 ? (findLineStart(fd, hinted, Math.max(0, hinted - CATCHUP_CHUNK)) ?? hinted) : 0;
      const buf = readRange(fd, start, size);
      const lastNl = buf.lastIndexOf(0x0a);
      if (lastNl < 0) {
        tail.seekTo(start);
        return { completed: true, lines: [] };
      }
      tail.seekTo(start + lastNl + 1);
      return {
        completed: true,
        lines: splitCatchupLogLines(buf.subarray(0, lastNl).toString('utf8')),
      };
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code === 'ENOENT') {
        tail.seekTo(0);
        return { completed: true, lines: [] };
      }
      // EACCES / EBUSY / EIO 等：交给调用方计数，预算内重试、超限降级
      return { completed: false, error: errorLabel(err) };
    } finally {
      closeFdQuietly(fd);
    }
  }

  /** 小日志（Decks/LoadingScreen/Arena）：有上限的整读，偏移设到行边界 */
  private catchupWholeFile(tail: Tail, event: string): CatchupAttempt {
    const result = this.readCatchupWholeFile(tail);
    if (!result.completed) return result;
    if (result.lines.length) this.emit(event, result.lines, true, false);
    return { completed: true };
  }

  /**
   * Power.log：定位窗口内**最早**一局的 CREATE_GAME，再从行首固定分块流式追赶（L1）。
   * 只重放最后一局会把应用启动前同会话已打完的对局永久丢掉；改为从最早一局开始重放，
   * 靠 matchSourceKey（会话目录名 + CREATE_GAME 日志时刻）在落库侧幂等去重。
   */
  private *catchupPowerLog(
    tail: Tail,
    decksLines: readonly string[] = [],
    decksAnchor = 0,
  ): Chunked<CatchupAttempt> {
    let fd: number | undefined;
    let untrustedCatchupGuard = false;
    let completed = false;
    // 没有可流式追赶的 Power 内容：偏移直接放到 offset，Decks 存量照常整批下发。
    const finishSkip = (offset: number): CatchupAttempt => {
      tail.seekTo(offset);
      if (decksLines.length) this.emit('decks-lines', [...decksLines], true);
      completed = true;
      return { completed: true };
    };
    try {
      fd = fs.openSync(tail.file, 'r');
      const stat = fs.fstatSync(fd);
      const size = stat.size;
      const powerAnchor = stat.mtimeMs;
      const scanMin = Math.max(0, size - MAX_REVERSE_SCAN_BYTES);
      this.beginCatchupPhase('scan', size - scanMin);
      const createGames = yield* scanMarkerOffsets(
        fd,
        size,
        CREATE_GAME_MARK,
        scanMin,
        MAX_CATCHUP_CREATE_GAMES,
      );
      const markPos = createGames.length ? createGames[0] : -1;
      if (markPos < 0) {
        // 无 CREATE_GAME。崩溃重连的新会话目录可能直接以对局中的实体快照续写
        // （GameEntity/FULL_ENTITY 段）：从最后一个 GameEntity 所在行流式追赶，
        // powerLog 会合成伪对局开始接管（该局按 catchup/合成语义不记战绩）。
        const gameEntityPos =
          size > 0 ? yield* scanLastMarker(fd, size, GAME_ENTITY_MARK, scanMin) : -1;
        if (gameEntityPos >= 0) {
          untrustedCatchupGuard = yield* this.replaySpectateMarker(fd, gameEntityPos);
          const lineStart = yield* scanLineStart(fd, gameEntityPos, scanMin);
          if (lineStart == null) return finishSkip(size);
          this.beginCatchupPhase('replay', size - lineStart);
          tail.seekTo(
            yield* this.streamCatchupPower(
              fd,
              lineStart,
              size,
              decksLines,
              decksAnchor,
              powerAnchor,
            ),
          );
          completed = true;
          return { completed: true };
        }
        // 纯噪声（本会话尚无对局）：跳过存量内容，但只跳到记录的大小，
        // 扫描期间新写入的字节仍会被增量轮询读到
        return finishSkip(size);
      }
      untrustedCatchupGuard = yield* this.replaySpectateMarker(fd, markPos);
      const lineStart = yield* scanLineStart(fd, markPos, scanMin);
      if (lineStart == null) return finishSkip(size);
      this.beginCatchupPhase('replay', size - lineStart);
      tail.seekTo(
        yield* this.streamCatchupPower(fd, lineStart, size, decksLines, decksAnchor, powerAnchor),
      );
      completed = true;
      return { completed: true };
    } catch (err) {
      if ((err as NodeJS.ErrnoException)?.code === 'ENOENT') {
        return finishSkip(0);
      }
      return { completed: false, error: errorLabel(err) };
    } finally {
      // Begin/End 是作用域：流式回放中途抛错 / 会话切换取消也必须配对，否则 spectating
      // 会话级悬挂，之后所有对局静默不记战绩（L-08）。重试时会重新 Begin。
      if (untrustedCatchupGuard) this.emitSpectateControl(false);
      closeFdQuietly(fd);
      if (completed) this.emit('power-catchup-end');
    }
  }

  /**
   * 追赶期观战守卫的唯一出口（L-16）：显式事件而非合成日志行。
   * begin=true 让 powerLog 在"更老观战状态无法有界确认"的追赶里不记战绩，
   * begin=false 在追赶收尾（含抛错路径）无条件配对（L-08）。
   * 不再借道 power-lines：控制信号与真实日志行分开，也就不会碰 catchupFinal 语义。
   */
  private emitSpectateControl(begin: boolean): void {
    this.emit('spectate-guard', begin);
  }

  /**
   * CREATE_GAME 追赶窗口不含更早的"==== Begin Spectating ===="标记：
   * 观战会话第二局起、应用中途启动时会漏识别观战。分块反扫到文件开头，
   * 找最近一个 Begin/End 标记；若为未关闭的 Begin，则先单独回放该标记行，
   * 让 powerLog 的观战状态在追赶开始前就正确（观战局不记战绩）。
   */
  private *replaySpectateMarker(fd: number, beforePos: number): Chunked<boolean> {
    const minPos = Math.max(0, beforePos - MAX_REVERSE_SCAN_BYTES);
    const latest = yield* scanLastAnyMarker(
      fd,
      beforePos,
      [SPECTATE_BEGIN_MARK, SPECTATE_END_MARK],
      minPos,
    );
    if (!latest) {
      if (minPos > 0) {
        // 更老观战状态无法在主线程有界确认：只禁用本次 catchup 记战绩，随后恢复实时解析。
        this.emitSpectateControl(true);
        return true;
      }
      return false;
    }
    if (latest.marker === SPECTATE_END_MARK) return false;
    const lineStart = yield* scanLineStart(fd, latest.pos, minPos);
    if (lineStart == null) {
      this.emitSpectateControl(true);
      return true;
    }
    const chunk = readRange(fd, lineStart, Math.min(beforePos, lineStart + 512));
    const nl = chunk.indexOf(0x0a);
    const line = (nl >= 0 ? chunk.subarray(0, nl) : chunk).toString('utf8').replace(/\r$/, '');
    // 真实观战标记行：追赶的开头而非结尾，catchupFinal 必须显式 false
    if (line) this.emit('power-lines', [line], true, false);
    return false;
  }
}
