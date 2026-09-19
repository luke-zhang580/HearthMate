/**
 * 用磁盘上的 Arena.log / Decks.log 重放修复 arena.json 的历史。
 * 解决：多次 catchup 叠 picks、礼包阶段 Client chooses 把传说记多份，
 * 以及（v2，D3）历史轮次没有开局卡组码、对局只能按时间窗归属。
 *
 * 这是一次性历史修复，与实时路径「权威牌集改走内存 m_slots、不再整份 Arena.log 重放」不冲突：
 * 启动时若尚无当前版本标记才跑一遍，之后仍由侧车 m_slots 维护进行中牌集。
 */

/**
 * userData 下的一次性修复标记；存在则跳过，缺 Logs 根时也不写（下次再试）。
 * v2（D3）：新增 Decks.log 开局码重绑，因此换标记名让已修过 v1 的用户再跑一次。
 */
export const ARENA_REPAIR_FLAG = 'arena-repaired-v2';

/** 启动门禁：标记已在则跳过；Logs 根拿不到则跳过且不写标记。 */
export function shouldRepairArenaFromLogs(opts: {
  flagExists: boolean;
  logsRoot?: string | null;
}): boolean {
  return !opts.flagExists && !!opts.logsRoot;
}
import * as fs from 'node:fs';
import * as path from 'node:path';
import { ArenaLogParser, arenaDraftModeEndsRun, arenaEventIs } from './hs/arenaLog';
import { DecksLogParser } from './hs/decksLog';
import { splitCatchupLogLines } from './hs/logWatcher';
import type { ArenaStore } from './arenaStore';

export type ArenaRepairCounts = {
  /** 尝试过的会话目录数 */
  scanned: number;
  /** 缺文件 / 空日志（与「本来没有」同类，非异常） */
  skipped: number;
  /** 读目录或读文件抛错 */
  failed: number;
  /** 成功读入并喂进 store 的文件数（与旧返回值相同） */
  ok: number;
};

/** 首个 I/O 异常 warn 限频（ms） */
const REPAIR_WARN_COOLDOWN_MS = 60_000;
let lastRepairWarnAt = 0;

function warnRepairOnce(target: string, err: unknown): void {
  const now = Date.now();
  if (now - lastRepairWarnAt < REPAIR_WARN_COOLDOWN_MS) return;
  lastRepairWarnAt = now;
  const msg = err instanceof Error ? err.message : String(err);
  console.warn(`[arenaRepair] unreadable ${target}: ${msg}`);
}

/** 最近若干会话目录（按目录名时间序，旧→新），便于按时间重放 */
export function listArenaSessionDirs(logsRoot: string, limit = 40): string[] {
  return listArenaSessionDirsEx(logsRoot, limit).dirs;
}

function listArenaSessionDirsEx(logsRoot: string, limit = 40): { dirs: string[]; failed: boolean } {
  if (!logsRoot || !fs.existsSync(logsRoot)) return { dirs: [], failed: false };
  let names: string[];
  try {
    names = fs
      .readdirSync(logsRoot)
      .filter((d) => d.startsWith('Hearthstone_'))
      .sort();
  } catch (err) {
    warnRepairOnce(logsRoot, err);
    return { dirs: [], failed: true };
  }
  if (names.length > limit) names = names.slice(-limit);
  return { dirs: names.map((d) => path.join(logsRoot, d)), failed: false };
}

/** 把单份 Arena.log 以 catchup 口径喂进 store（begin 时 resetPicks）。 */
export function feedArenaLogFile(store: ArenaStore, arenaLogFile: string): boolean {
  return feedArenaLogFileEx(store, arenaLogFile).ok;
}

type FeedResult = { ok: boolean; skipped: boolean; failed: boolean };

/**
 * 已读入的日志文本喂进 store；同步/异步入口共用。
 * 文件结束时 endReplaySession：mode 队列 / 结束边沿 / 传说预览 / 快照暂存都只在单个会话内有意义，
 * 不重置会让相邻会话的信号串连（上一会话未消费的快照队列吞掉本会话的结束信号）。
 */
function feedArenaLogText(store: ArenaStore, arenaLogFile: string, text: string): FeedResult {
  const lines = splitCatchupLogLines(text);
  if (!lines.length) return { ok: false, skipped: true, failed: false };
  const parser = new ArenaLogParser();
  parser.reset(path.dirname(arenaLogFile));
  parser.onEvent = (ev) => {
    if (arenaEventIs(ev, 'begin')) {
      store.beginRun(ev.runKey, ev.ts, { resetPicks: true });
    } else if (arenaEventIs(ev, 'redraftBegin')) {
      store.beginRedraft(ev.ts);
    } else if (arenaEventIs(ev, 'hero')) {
      store.setHero(ev.heroCardId, ev.snapshot, ev.ts);
    } else if (arenaEventIs(ev, 'pick')) {
      store.addPick(ev.cardId, ev.name, ev.ts);
    } else if (arenaEventIs(ev, 'containsBegin')) {
      store.beginContains(ev.runKey, ev.relatedRunKey, ev.ts);
    } else if (arenaEventIs(ev, 'contains')) {
      store.addContains(ev.cardId);
    } else if (arenaEventIs(ev, 'mode') && arenaDraftModeEndsRun(ev.mode)) {
      store.markDone(ev.mode);
    }
  };
  store.beginReplaySession();
  try {
    for (const line of lines) parser.handleLine(line, true);
  } finally {
    store.endReplaySession();
  }
  return { ok: true, skipped: false, failed: false };
}

/**
 * 一次性重绑（D3）：把会话里 Decks.log 的竞技场排队块的开局码记到对应轮次上。
 * 只存码不解牌，卡库未就绪也安全；轮次还没被 Arena.log 建起来时 store 会挂起，
 * 同会话的 Arena.log 重放（先于本步）已经建好轮次，因此顺序上不会漏。
 */
function feedDecksLogText(store: ArenaStore, text: string): FeedResult {
  const lines = splitCatchupLogLines(text);
  if (!lines.length) return { ok: false, skipped: true, failed: false };
  const parser = new DecksLogParser();
  parser.reset();
  parser.onQueued = (block) => {
    if (block.queueKind !== 'arena' || !block.deckId || !block.code) return;
    store.noteQueuedArenaDeckCode(block.deckId, block.code);
  };
  for (const line of lines) parser.handleLine(line);
  return { ok: true, skipped: false, failed: false };
}

async function feedDecksLogFileAsyncEx(
  store: ArenaStore,
  decksLogFile: string,
): Promise<FeedResult> {
  let text: string;
  try {
    text = await fs.promises.readFile(decksLogFile, 'utf8');
  } catch (err) {
    if ((err as NodeJS.ErrnoException)?.code === 'ENOENT') {
      return { ok: false, skipped: true, failed: false };
    }
    warnRepairOnce(decksLogFile, err);
    return { ok: false, skipped: false, failed: true };
  }
  return feedDecksLogText(store, text);
}

function feedDecksLogFileEx(store: ArenaStore, decksLogFile: string): FeedResult {
  if (!fs.existsSync(decksLogFile)) return { ok: false, skipped: true, failed: false };
  let text: string;
  try {
    text = fs.readFileSync(decksLogFile, 'utf8');
  } catch (err) {
    warnRepairOnce(decksLogFile, err);
    return { ok: false, skipped: false, failed: true };
  }
  return feedDecksLogText(store, text);
}

/** 单份 Decks.log 的竞技场开局码喂进 store（测试 / 工具入口）。 */
export function feedDecksLogFile(store: ArenaStore, decksLogFile: string): boolean {
  return feedDecksLogFileEx(store, decksLogFile).ok;
}

function feedArenaLogFileEx(store: ArenaStore, arenaLogFile: string): FeedResult {
  if (!fs.existsSync(arenaLogFile)) return { ok: false, skipped: true, failed: false };
  let text: string;
  try {
    text = fs.readFileSync(arenaLogFile, 'utf8');
  } catch (err) {
    warnRepairOnce(arenaLogFile, err);
    return { ok: false, skipped: false, failed: true };
  }
  return feedArenaLogText(store, arenaLogFile, text);
}

async function feedArenaLogFileAsyncEx(
  store: ArenaStore,
  arenaLogFile: string,
): Promise<FeedResult> {
  let text: string;
  try {
    text = await fs.promises.readFile(arenaLogFile, 'utf8');
  } catch (err) {
    if ((err as NodeJS.ErrnoException)?.code === 'ENOENT') {
      return { ok: false, skipped: true, failed: false };
    }
    warnRepairOnce(arenaLogFile, err);
    return { ok: false, skipped: false, failed: true };
  }
  return feedArenaLogText(store, arenaLogFile, text);
}

/** 异步读单份 Arena.log（A-14：不在主线程同步读最多 40 个文件）。 */
export async function feedArenaLogFileAsync(
  store: ArenaStore,
  arenaLogFile: string,
): Promise<boolean> {
  return (await feedArenaLogFileAsyncEx(store, arenaLogFile)).ok;
}

/**
 * 扫描 Logs 下最近会话的 Arena.log，按时间顺序 catchup 重放。
 * 返回成功读入的文件数（与旧签名兼容，main.ts 的 files=${n} / if (files) 无需改）。
 * 结构化计数见 repairArenaFromLogs。
 * @deprecated 同步读盘会冻结主进程；启动路径请改用 repairArenaFromLogsAsync（A-14）。
 */
export function repairArenaStoreFromLogs(
  store: ArenaStore,
  logsRoot: string,
  opts?: { sessionLimit?: number },
): number {
  return repairArenaFromLogs(store, logsRoot, opts).ok;
}

/** 一次性修复的结构化结果：scanned / skipped / failed / ok（同步版；见 repairArenaFromLogsAsync）。 */
export function repairArenaFromLogs(
  store: ArenaStore,
  logsRoot: string,
  opts?: { sessionLimit?: number },
): ArenaRepairCounts {
  const listed = listArenaSessionDirsEx(logsRoot, opts?.sessionLimit ?? 40);
  const counts: ArenaRepairCounts = {
    scanned: listed.dirs.length,
    skipped: 0,
    failed: listed.failed ? 1 : 0,
    ok: 0,
  };
  for (const dir of listed.dirs) {
    const r = feedArenaLogFileEx(store, path.join(dir, 'Arena.log'));
    if (r.ok) counts.ok++;
    else if (r.failed) counts.failed++;
    else counts.skipped++;
    // Arena.log 之后再喂 Decks.log：轮次已建好，开局码可以直接落到对应轮（D3）
    if (feedDecksLogFileEx(store, path.join(dir, 'Decks.log')).failed) counts.failed++;
  }
  return counts;
}

async function listArenaSessionDirsAsync(
  logsRoot: string,
  limit: number,
): Promise<{ dirs: string[]; failed: boolean }> {
  if (!logsRoot) return { dirs: [], failed: false };
  let names: string[];
  try {
    names = (await fs.promises.readdir(logsRoot))
      .filter((d) => d.startsWith('Hearthstone_'))
      .sort();
  } catch (err) {
    if ((err as NodeJS.ErrnoException)?.code === 'ENOENT') return { dirs: [], failed: false };
    warnRepairOnce(logsRoot, err);
    return { dirs: [], failed: true };
  }
  if (names.length > limit) names = names.slice(-limit);
  return { dirs: names.map((d) => path.join(logsRoot, d)), failed: false };
}

/**
 * 异步版一次性修复（A-14）：目录与文件都用 fs.promises，文件间让出事件循环；
 * 语义与 repairArenaFromLogs 相同。调用方应在窗口创建后再跑（M 组接线）。
 * 卡库尚未就绪也安全：重放期读不到稀有度的轮次会被 store 记下，
 * 卡库就绪调用 setRarityOf 时补做传说团队预览折叠（A-22）。
 */
export async function repairArenaFromLogsAsync(
  store: ArenaStore,
  logsRoot: string,
  opts?: { sessionLimit?: number },
): Promise<ArenaRepairCounts> {
  const listed = await listArenaSessionDirsAsync(logsRoot, opts?.sessionLimit ?? 40);
  const counts: ArenaRepairCounts = {
    scanned: listed.dirs.length,
    skipped: 0,
    failed: listed.failed ? 1 : 0,
    ok: 0,
  };
  for (const dir of listed.dirs) {
    const r = await feedArenaLogFileAsyncEx(store, path.join(dir, 'Arena.log'));
    if (r.ok) counts.ok++;
    else if (r.failed) counts.failed++;
    else counts.skipped++;
    if ((await feedDecksLogFileAsyncEx(store, path.join(dir, 'Decks.log'))).failed) counts.failed++;
  }
  return counts;
}
