/**
 * 「手动清除战绩」的纯逻辑（无 electron 依赖，可单测）：
 * 确认框选项、备份文件名、先备份后清空的顺序与结果形态。
 *
 * 破坏性动作原则（REVIEW §3.1）：备份先于清空；备份失败即放弃，不碰 store；
 * 结果里带上备份路径，用户随时能把 matches.pre-clear-<ts>.json 改名回 matches.json 恢复。
 */
import * as path from 'node:path';

export const MATCHES_FILE_NAME = 'matches.json';
export const MATCHES_WAL_SUFFIX = '.wal';

export interface ClearMatchesDialogOpts {
  type: 'warning';
  buttons: string[];
  defaultId: number;
  cancelId: number;
  title: string;
  message: string;
  detail: string;
  noLink: true;
}

/** 二次确认框：默认焦点与 Esc 都落在「取消」（index 1），只有显式点第 0 个按钮才算确认 */
export function clearMatchesDialogOpts(
  t: (key: string, fallback: string) => string,
): ClearMatchesDialogOpts {
  return {
    type: 'warning',
    buttons: [
      t('dialog.clearMatches.confirm', '清除全部战绩'),
      t('dialog.clearMatches.cancel', '取消'),
    ],
    defaultId: 1,
    cancelId: 1,
    title: t('dialog.clearMatches.title', '清除战绩'),
    message: t('dialog.clearMatches.message', '确定要清除全部本地战绩吗？'),
    detail: t(
      'dialog.clearMatches.detail',
      '清除前会先把 matches.json 备份为 matches.pre-clear-<时间戳>.json；备份失败则不会清除。',
    ),
    noLink: true,
  };
}

export function clearMatchesConfirmed(response: number, opts: { cancelId: number }): boolean {
  return response === 0 && response !== opts.cancelId;
}

/** 备份文件名：matches.pre-clear-<ts>.json（WAL 同名加 .wal 后缀），与 matches.json 同目录 */
export function clearMatchesBackupPaths(
  matchesFile: string,
  nowMs: number,
): { json: string; wal: string } {
  const dir = path.dirname(matchesFile);
  const json = path.join(dir, `matches.pre-clear-${nowMs}.json`);
  return { json, wal: `${json}${MATCHES_WAL_SUFFIX}` };
}

export interface ClearMatchesIo {
  exists(p: string): boolean;
  copy(src: string, dest: string): void;
}

/**
 * 清空前备份：matches.json 与 WAL 各自存在才复制（从未有战绩时两者都可缺）。
 * 任一复制抛错即向上抛（调用方据此放弃清空）。返回实际写出的备份路径（主文件优先）。
 */
export function backupMatchesBeforeClear(
  matchesFile: string,
  nowMs: number,
  io: ClearMatchesIo,
): { backupPath: string | undefined; copied: string[] } {
  const paths = clearMatchesBackupPaths(matchesFile, nowMs);
  const walFile = `${matchesFile}${MATCHES_WAL_SUFFIX}`;
  const copied: string[] = [];
  if (io.exists(matchesFile)) {
    io.copy(matchesFile, paths.json);
    copied.push(paths.json);
  }
  if (io.exists(walFile)) {
    io.copy(walFile, paths.wal);
    copied.push(paths.wal);
  }
  return { backupPath: copied[0], copied };
}

export type ClearMatchesResult =
  | {
      ok: true;
      cleared: number;
      backupPath?: string;
      backups?: string[];
      steps?: string[];
      detail?: string;
    }
  | {
      ok: false;
      cleared: 0;
      error: 'cancel' | 'backup' | 'write' | 'flush';
      backupPath?: string;
      backups?: string[];
      steps?: string[];
      detail?: string;
    };

/** 把 store 事务步骤与全部备份路径附到清除结果上，供 UI 展示（N07） */
export function attachClearDiagnostics(
  result: ClearMatchesResult,
  extra: { steps?: string[]; backups?: string[]; detail?: string },
): ClearMatchesResult {
  const backups = [
    ...new Set(
      [
        ...(result.backupPath ? [result.backupPath] : []),
        ...(result.backups ?? []),
        ...(extra.backups ?? []),
      ].filter(Boolean),
    ),
  ];
  return {
    ...result,
    ...(extra.steps?.length ? { steps: extra.steps } : {}),
    ...(backups.length ? { backups } : {}),
    ...(extra.detail ? { detail: extra.detail } : {}),
  };
}

export function clearMatchesCanceled(): ClearMatchesResult {
  return { ok: false, cleared: 0, error: 'cancel' };
}

export function clearMatchesBackupFailed(): ClearMatchesResult {
  return { ok: false, cleared: 0, error: 'backup' };
}

export function clearMatchesWriteFailed(backupPath: string | undefined): ClearMatchesResult {
  return backupPath
    ? { ok: false, cleared: 0, error: 'write', backupPath }
    : { ok: false, cleared: 0, error: 'write' };
}

/** 清除前冲刷失败：尚未备份的内存队列不能丢弃。 */
function clearMatchesFlushFailed(detail?: string): ClearMatchesResult {
  return detail
    ? { ok: false, cleared: 0, error: 'flush', detail }
    : { ok: false, cleared: 0, error: 'flush' };
}

export interface PersistFlushView {
  ok: boolean;
  spillError?: string;
  qualityOk: boolean;
}

/**
 * 待备份战绩没能落盘（spill 失败）时阻断清除。
 * 纯 quality 失败不阻断：品质档案与战绩队列无关，且 backup-data 才需要两者都成功。
 */
function persistBlocksClear(persist: PersistFlushView): boolean {
  return !!persist.spillError;
}

/**
 * 确认后、备份前：检查冲刷。spill 失败或抛错立即返回，不调用 runClear。
 */
export function runClearMatchesAfterFlush(opts: {
  flush(): PersistFlushView;
  runClear(): ClearMatchesResult;
}): ClearMatchesResult {
  try {
    const persist = opts.flush();
    if (persistBlocksClear(persist)) return clearMatchesFlushFailed(persist.spillError);
  } catch (err) {
    console.warn('[matches] flush before clear', err instanceof Error ? err.message : err);
    return clearMatchesFlushFailed(err instanceof Error ? err.message : String(err));
  }
  return opts.runClear();
}

export function clearMatchesOk(
  cleared: number,
  backupPath: string | undefined,
): ClearMatchesResult {
  return backupPath ? { ok: true, cleared, backupPath } : { ok: true, cleared };
}

export interface AfterMatchesClearedDeps {
  /** Tracker 内存里的重试 / 永久失败队列（X-04：文件已被 clearAll 清空，内存不丢会写回） */
  discardPendingMatchWrites(): void;
  /** matchesRevision / arenaRevision（竞技场 W/L、对手重逢、卡组战绩都派生自 matches） */
  bumpRevisions(): void;
  clearRematchCache(): void;
  broadcast(): void;
}

/**
 * clearAll 成功后的收尾（只在 runClearMatches.onCleared 里调用，clearAll 抛错不会走到这里）：
 * 先丢弃 Tracker 内存挂起队列，再抬 revision、清派生缓存，最后广播——
 * 顺序保证渲染端收到的新快照里既没有旧战绩，状态页「挂起战绩」也已归零。
 */
export function afterMatchesCleared(deps: AfterMatchesClearedDeps): void {
  deps.discardPendingMatchWrites();
  deps.bumpRevisions();
  deps.clearRematchCache();
  deps.broadcast();
}

/**
 * 先备份、后清空的固定顺序（store 由调用方注入，便于单测）：
 * 备份抛错 → backup 失败且 store 未被调用；clearAll 抛错 → write 失败但备份已在。
 */
export function runClearMatches(opts: {
  matchesFile: string;
  nowMs: number;
  io: ClearMatchesIo;
  clearAll(): number;
  onCleared(): void;
}): ClearMatchesResult {
  let backupPath: string | undefined;
  let copied: string[];
  try {
    const backup = backupMatchesBeforeClear(opts.matchesFile, opts.nowMs, opts.io);
    backupPath = backup.backupPath;
    copied = backup.copied;
  } catch (err) {
    console.warn('[matches] pre-clear backup failed', err instanceof Error ? err.message : err);
    return clearMatchesBackupFailed();
  }
  let cleared: number;
  try {
    cleared = opts.clearAll();
  } catch (err) {
    console.warn('[matches] clearAll failed', err instanceof Error ? err.message : err);
    const failed = clearMatchesWriteFailed(backupPath);
    return copied.length ? { ...failed, backups: copied } : failed;
  }
  opts.onCleared();
  const ok = clearMatchesOk(cleared, backupPath);
  return copied.length ? { ...ok, backups: copied } : ok;
}
