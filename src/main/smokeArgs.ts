import path from 'node:path';

const PREFIX = '--smoke-result=';
const MAX_ARG = 2048;

/** 仅 --smoke 且绝对路径才接受结果文件；相对路径一律拒绝 */
export function parseSmokeResultFile(argv: readonly string[]): string {
  if (!argv.includes('--smoke')) return '';
  const arg = argv.find((item) => item.startsWith(PREFIX));
  if (!arg || arg.length > MAX_ARG) return '';
  const raw = arg.slice(PREFIX.length);
  if (!raw || !path.isAbsolute(raw)) return '';
  return path.resolve(raw);
}

export function smokeResultFilePresent(file: string | undefined | null): file is string {
  return !!file;
}

export function smokeConsoleMessagePayload(
  d: unknown,
): d is { level?: unknown; message?: unknown } {
  return !!d && typeof d === 'object' && 'message' in d;
}

/** HEARTHMATE_SMOKE_USER_DATA 只允许作为父目录；空则用系统临时目录 */
export function smokeUserDataParent(envDir: string | undefined, tmpdir: string): string {
  const raw = envDir?.trim();
  return path.resolve(raw || tmpdir);
}

export const SMOKE_RENDERER_TIMEOUT_MS = 15_000;
/** 父进程仍在时先等一等再删临时目录 */
export const SMOKE_CLEANUP_PARENT_POLL_MS = 200;
/** 持锁重试间隔；1200 次 × 250ms ≈ 5 分钟 */
export const SMOKE_CLEANUP_RETRY_MS = 250;
export const SMOKE_CLEANUP_MAX_ATTEMPTS = 1200;

/** did-fail-load：主框或未标明主框都算失败（子框失败不打断 smoke） */
export function smokeFailLoadIsMainFrame(isMainFrame: boolean | undefined): boolean {
  return isMainFrame !== false;
}

export function smokeSingleInstanceExitCode(smoke: boolean): number {
  return smoke ? 1 : 0;
}

export function smokeFinishShouldSkip(smoke: boolean, finished: boolean): boolean {
  return !smoke || finished;
}

export function smokeProcessExitCode(ok: boolean): number {
  return ok ? 0 : 1;
}

export function smokePendingCleared(pending: { size: number } | null | undefined): boolean {
  return pending?.size === 0;
}

export function appRuntimeShouldStart(smoke: boolean): boolean {
  return !smoke;
}

export function smokeShouldNoteRenderer(smoke: boolean): boolean {
  return smoke;
}

export function smokeCleanupHasTarget(target: string): boolean {
  return !!target;
}

export function singleInstanceLockAcquired(gotLock: boolean): boolean {
  return gotLock;
}

/**
 * 第二实例（开发态 `npm start`、再次点快捷方式）拿不到锁，只会唤醒已有窗口。
 * 此时必须让主实例按 current.json 重拉侧车——否则会继续跑发布目录里被占用、删不掉的旧 HmReader。
 */
export function secondInstanceShouldRefreshSidecar(memoryReaderEnabled: boolean): boolean {
  return memoryReaderEnabled;
}

export function smokeTimeoutPendingCount(pending: { size: number } | null | undefined): number {
  return pending?.size ?? 0;
}

export function smokeRendererNeedsPending<T>(ready: { has(value: T): boolean }, wc: T): boolean {
  return !ready.has(wc);
}

/** 独立 Node 子进程：等主进程退出后再删 smoke userData */
export function smokeCleanupScript(): string {
  return `const fs = require('node:fs');
const parentPid = Number(process.argv[1]);
const target = process.argv[2];
let attempts = 0;
function parentAlive() {
  try { process.kill(parentPid, 0); return true; } catch { return false; }
}
function cleanup() {
  if (parentAlive()) { setTimeout(cleanup, ${SMOKE_CLEANUP_PARENT_POLL_MS}); return; }
  try {
    fs.rmSync(target, { recursive: true, force: true });
    if (!fs.existsSync(target)) process.exit(0);
  } catch {}
  attempts++;
  if (attempts >= ${SMOKE_CLEANUP_MAX_ATTEMPTS}) process.exit(1);
  setTimeout(cleanup, ${SMOKE_CLEANUP_RETRY_MS});
}
cleanup();
`;
}

/** smoke 覆盖面一行（M-13）：`SMOKE_COVERAGE watcher=ok tray=ok hotkey=ok skipped=cloud,...`，键按插入序 */
export function smokeCoverageLine(coverage: Readonly<Record<string, string>>): string {
  const parts = Object.entries(coverage).map(([k, v]) => `${k}=${v}`);
  return `SMOKE_COVERAGE ${parts.join(' ')}`;
}

export function smokeResultFileBody(ok: boolean, detail?: string): string {
  return ok ? 'SMOKE_OK' : `SMOKE_FAIL ${detail ?? 'unknown'}`;
}

export function smokeExitLogLine(finalOk: boolean, ok: boolean, detail?: string): string {
  if (finalOk) return smokeResultFileBody(ok, detail);
  return `SMOKE_FAIL ${detail ?? 'result-file'}`;
}

/** 打包版必须带 sidecar manifest，否则 smoke 失败 */
export function smokePackagedSidecarMissing(isPackaged: boolean, sidecar: unknown): boolean {
  return isPackaged && !sidecar;
}
