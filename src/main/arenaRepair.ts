/**
 * 用磁盘上的 Arena.log 重放修复 arena.json 选牌历史。
 * 解决：多次 catchup 叠 picks、以及礼包阶段 Client chooses 把传说记多份。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { ArenaLogParser, arenaDraftModeEndsRun, arenaEventIs } from './hs/arenaLog';
import { splitCatchupLogLines } from './hs/logWatcher';
import type { ArenaStore } from './arenaStore';

/** 最近若干会话目录（按目录名时间序，旧→新），便于按时间重放 */
export function listArenaSessionDirs(logsRoot: string, limit = 40): string[] {
  if (!logsRoot || !fs.existsSync(logsRoot)) return [];
  let names: string[];
  try {
    names = fs
      .readdirSync(logsRoot)
      .filter((d) => d.startsWith('Hearthstone_'))
      .sort();
  } catch {
    return [];
  }
  if (names.length > limit) names = names.slice(-limit);
  return names.map((d) => path.join(logsRoot, d));
}

/** 把单份 Arena.log 以 catchup 口径喂进 store（begin 时 resetPicks） */
export function feedArenaLogFile(store: ArenaStore, arenaLogFile: string): boolean {
  if (!fs.existsSync(arenaLogFile)) return false;
  let text: string;
  try {
    text = fs.readFileSync(arenaLogFile, 'utf8');
  } catch {
    return false;
  }
  const lines = splitCatchupLogLines(text);
  if (!lines.length) return false;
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
  return true;
}

/**
 * 扫描 Logs 下最近会话的 Arena.log，按时间顺序 catchup 重放。
 * 返回成功读入的文件数。调用方随后应 clampAllPicks + flush。
 */
export function repairArenaStoreFromLogs(
  store: ArenaStore,
  logsRoot: string,
  opts?: { sessionLimit?: number },
): number {
  const dirs = listArenaSessionDirs(logsRoot, opts?.sessionLimit ?? 40);
  let n = 0;
  for (const dir of dirs) {
    if (feedArenaLogFile(store, path.join(dir, 'Arena.log'))) n++;
  }
  return n;
}
