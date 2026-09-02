/**
 * 用磁盘上的 Arena.log 重放修复 arena.json 选牌历史。
 * 解决：多次 catchup 叠 picks、以及礼包阶段 Client chooses 把传说记多份。
 *
 * 这是一次性历史修复，与实时路径「权威牌集改走内存 m_slots、不再整份 Arena.log 重放」不冲突：
 * 启动时若尚无 arena-repaired-v1 标记才跑一遍，之后仍由侧车 m_slots 维护进行中牌集。
 */

/** userData 下的一次性修复标记；存在则跳过，缺 Logs 根时也不写（下次再试） */
export const ARENA_REPAIR_FLAG = 'arena-repaired-v1';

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

function listArenaSessionDirsEx(
  logsRoot: string,
  limit = 40,
): { dirs: string[]; failed: boolean } {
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

/** 把单份 Arena.log 以 catchup 口径喂进 store（begin 时 resetPicks） */
export function feedArenaLogFile(store: ArenaStore, arenaLogFile: string): boolean {
  return feedArenaLogFileEx(store, arenaLogFile).ok;
}

function feedArenaLogFileEx(
  store: ArenaStore,
  arenaLogFile: string,
): { ok: boolean; skipped: boolean; failed: boolean } {
  if (!fs.existsSync(arenaLogFile)) return { ok: false, skipped: true, failed: false };
  let text: string;
  try {
    text = fs.readFileSync(arenaLogFile, 'utf8');
  } catch (err) {
    warnRepairOnce(arenaLogFile, err);
    return { ok: false, skipped: false, failed: true };
  }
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
  for (const line of lines) parser.handleLine(line, true);
  store.finishContains();
  return { ok: true, skipped: false, failed: false };
}

/**
 * 扫描 Logs 下最近会话的 Arena.log，按时间顺序 catchup 重放。
 * 返回成功读入的文件数（与旧签名兼容，main.ts 的 files=${n} / if (files) 无需改）。
 * 结构化计数见 repairArenaFromLogs。
 */
export function repairArenaStoreFromLogs(
  store: ArenaStore,
  logsRoot: string,
  opts?: { sessionLimit?: number },
): number {
  return repairArenaFromLogs(store, logsRoot, opts).ok;
}

/** 一次性修复的结构化结果：scanned / skipped / failed / ok。 */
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
  }
  return counts;
}
