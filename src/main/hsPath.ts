import * as fs from 'node:fs';
import path from 'node:path';

/** 本模块拼的全是 Windows 盘符/System32 路径；固定用 win32 语义，避免在
 * 非 Windows 机器上（离线回放、跑测试）产出混合分隔符。 */
const winPath = path.win32;

/** 默认安装目录候选：先是最常见的 5 个，再按盘符 C–Z 枚举常见布局（自定义路径与 product.db 探测结果都排在前面） */
export const HS_INSTALL_CANDIDATES: readonly string[] = (() => {
  const primary = [
    'C:\\Program Files (x86)\\Hearthstone',
    'C:\\Program Files\\Hearthstone',
    'D:\\Program Files (x86)\\Hearthstone',
    'D:\\Hearthstone',
    'E:\\Hearthstone',
  ];
  const out = new Set<string>(primary);
  for (let c = 'C'.charCodeAt(0); c <= 'Z'.charCodeAt(0); c++) {
    const drive = String.fromCharCode(c);
    for (const sub of [
      'Program Files (x86)\\Hearthstone',
      'Program Files\\Hearthstone',
      'Hearthstone',
      'Games\\Hearthstone',
      'Battle.net\\Hearthstone',
    ]) {
      out.add(`${drive}:\\${sub}`);
    }
  }
  return [...out];
})();

/**
 * 从 Battle.net Agent 的 product.db（%ProgramData%\Battle.net\Agent\product.db，protobuf 二进制）
 * 里扫出炉石安装路径：不解 protobuf，只匹配形如 `X:\...\Hearthstone` / `X:/.../Hearthstone` 的
 * 路径字符串（Agent 写入时用正斜杠）。返回去重后的 Windows 路径，找不到为空数组。
 */
export function hsInstallDirsFromProductDb(db: Buffer | string): string[] {
  const text = typeof db === 'string' ? db : db.toString('latin1');
  // 结尾不能再接字母/下划线/点：排除 Hearthstone.exe / Hearthstone_Data / HearthstoneXxx；
  // 其它字节（protobuf 字段 tag 可能是任意可打印字节）不做限制，误报候选只多一次 exists 探测
  const re = /[A-Za-z]:[\\/](?:[^\x00-\x1f"<>|*?\\/]+[\\/])*Hearthstone(?![A-Za-z_.])/g;
  const out = new Set<string>();
  for (const m of text.matchAll(re)) out.add(m[0].replace(/\//g, '\\'));
  return [...out];
}

/** product.db 的默认位置（ProgramData 缺省 C:\ProgramData） */
export function productDbPath(programData: string | undefined): string {
  return winPath.join(programData || 'C:\\ProgramData', 'Battle.net', 'Agent', 'product.db');
}

/**
 * 安装目录判定：Hearthstone.exe 或 Unity 数据目录 Hearthstone_Data 任一存在；
 * 只有 Logs 时还要伴随 Data 目录——孤立的 Logs 子目录不足以证明是炉石（L-15）。
 */
export function isHsInstallDir(dir: string, exists: (p: string) => boolean): boolean {
  if (exists(winPath.join(dir, 'Hearthstone.exe'))) return true;
  if (exists(winPath.join(dir, 'Hearthstone_Data'))) return true;
  return exists(winPath.join(dir, 'Logs')) && exists(winPath.join(dir, 'Data'));
}

/** 自定义路径优先，再跟默认盘符候选（product.db 探测是 pickHsInstallDir 的兜底，不进这份静态列表） */
export function hsInstallCandidates(customPath: string | undefined): string[] {
  const custom = customPath?.trim();
  const out: string[] = [];
  const seen = new Set<string>();
  for (const dir of [...(custom ? [custom] : []), ...HS_INSTALL_CANDIDATES]) {
    const key = dir.toLowerCase();
    if (!dir || seen.has(key)) continue;
    seen.add(key);
    out.push(dir);
  }
  return out;
}

/**
 * 读 product.db 兜底探测（L-15）。只在静态候选全落空时调用：Agent 数据库可达数 MB，
 * 不能每次解析安装目录都整读。任何 I/O / 解析失败都退化成"探测不到"，不得抛到调用方。
 */
export function detectHsInstallDirs(
  readDb: (p: string) => Buffer = (p) => fs.readFileSync(p),
  programData: string | undefined = process.env.PROGRAMDATA,
): string[] {
  try {
    return hsInstallDirsFromProductDb(readDb(productDbPath(programData)));
  } catch {
    return [];
  }
}

/**
 * product.db 的异步版（M5）：Agent 数据库可达数 MB，在主线程同步整读会卡住
 * 整个事件循环（IPC / 广播 / 悬浮层重绘），而这条路径每 5 s 就走一次。
 * 任何失败都退化成「探测不到」，不得抛到调用方。
 */
export async function detectHsInstallDirsAsync(
  readDb: (p: string) => Promise<Buffer> = (p) => fs.promises.readFile(p),
  programData: string | undefined = process.env.PROGRAMDATA,
): Promise<string[]> {
  try {
    return hsInstallDirsFromProductDb(await readDb(productDbPath(programData)));
  } catch {
    return [];
  }
}

/* ---- 安装目录解析的缓存节奏（M5） ---- */

/** 命中后的缓存时长：安装目录一旦找到就几乎不会变，没必要每 5 s 重扫 125 条候选 */
export const HS_DIR_HIT_TTL_MS = 10 * 60_000;
/** 未命中的首次重试间隔 */
export const HS_DIR_MISS_BASE_TTL_MS = 5_000;
/** 未命中的退避上限：没装炉石的机器不该被每 5 s 扫一次盘 */
export const HS_DIR_MISS_MAX_TTL_MS = 300_000;

/**
 * 下次允许重新解析安装目录的间隔：命中给长缓存，未命中按 2 的幂退避并封顶。
 * 设置里的 hsPath 改变时由调用方直接作废缓存，不受本 TTL 约束。
 */
export function hsDirCacheTtlMs(
  hit: boolean,
  missStreak: number,
  opts: { hitTtlMs?: number; baseTtlMs?: number; maxTtlMs?: number } = {},
): number {
  if (hit) return opts.hitTtlMs ?? HS_DIR_HIT_TTL_MS;
  const base = opts.baseTtlMs ?? HS_DIR_MISS_BASE_TTL_MS;
  const max = opts.maxTtlMs ?? HS_DIR_MISS_MAX_TTL_MS;
  const n = Math.max(0, Math.floor(missStreak) - 1);
  // 先夹幂次再乘，避免 2**大数 变成 Infinity
  return Math.min(max, base * 2 ** Math.min(n, 20));
}

export interface HsDirCacheEntry {
  settingsPath: string;
  dir: string;
  at: number;
  missStreak: number;
}

export function hsDirCacheFresh(
  cache: HsDirCacheEntry | null | undefined,
  settingsPath: string,
  now: number,
  opts?: { hitTtlMs?: number; baseTtlMs?: number; maxTtlMs?: number },
): boolean {
  if (!cache || cache.settingsPath !== settingsPath) return false;
  return now - cache.at < hsDirCacheTtlMs(!!cache.dir, cache.missStreak, opts);
}

/**
 * 自定义路径优先；命中即返回，都不中则读 Battle.net product.db 兜底（自定义盘符安装），
 * 仍不中返回空串。
 */
export function pickHsInstallDir(
  candidates: readonly string[],
  exists: (p: string) => boolean,
  detect: () => string[] = detectHsInstallDirs,
): string {
  const tryDir = (dir: string): string => {
    const trimmed = dir.trim();
    if (!trimmed) return '';
    try {
      if (isHsInstallDir(trimmed, exists)) return trimmed;
    } catch {
      /* 单条候选失败继续下一条 */
    }
    return '';
  };
  for (const dir of candidates) {
    const hit = tryDir(dir);
    if (hit) return hit;
  }
  for (const dir of detect()) {
    const hit = tryDir(dir);
    if (hit) return hit;
  }
  return '';
}

/** exec 回调的 stdout 可能为 null/undefined，统一成字符串 */
export function stdoutOrEmpty(stdout: string | null | undefined): string {
  return stdout || '';
}

/** tasklist /NH 输出是否含炉石进程（大小写不敏感） */
export function hsProcessListedInTasklist(stdout: string): boolean {
  return stdout.toLowerCase().includes('hearthstone.exe');
}

/** watcher 已定位优先；否则安装目录下必须存在的 Logs */
export function resolveHsLogsDir(
  watcherLogsDir: string | undefined,
  hsInstallDir: string,
  exists: (p: string) => boolean,
): string {
  const watched = watcherLogsDir?.trim();
  if (watched) return watched;
  const hs = hsInstallDir.trim();
  if (!hs) return '';
  const candidate = winPath.join(hs, 'Logs');
  return exists(candidate) ? candidate : '';
}

export function hsLogsDirKnown(dir: string | undefined | null): dir is string {
  return !!dir;
}

export function hsPathIfKnown(dir: string | undefined | null): string | undefined {
  return hsLogsDirKnown(dir) ? dir : undefined;
}

export const HS_PROCESS_CHECK_MS = 8000;
export const HS_TASKLIST_TIMEOUT_MS = 5000;

export function windowsSystem32Path(systemRoot: string | undefined, ...parts: string[]): string {
  return winPath.join(systemRoot || 'C:\\Windows', 'System32', ...parts);
}

export function tasklistExePath(systemRoot: string | undefined): string {
  return windowsSystem32Path(systemRoot, 'tasklist.exe');
}

export function powershellExePath(systemRoot: string | undefined): string {
  return windowsSystem32Path(systemRoot, 'WindowsPowerShell', 'v1.0', 'powershell.exe');
}

/** Windows 上炉石必须在跑才跟进程走；其它平台不拦（日志/OBS/overlay 共用） */
export function hsProcessAllowsAction(platform: string, hsProcessRunning: boolean): boolean {
  return platform !== 'win32' || hsProcessRunning;
}

export function hsProcessCheckAllowed(
  platform: string,
  isQuitting: boolean,
  inFlight: boolean,
): boolean {
  return platform === 'win32' && !isQuitting && !inFlight;
}

export function hsProcessErrorShouldAnnounce(alreadyErrored: boolean): boolean {
  return !alreadyErrored;
}

export function hsProcessExecFailed<T extends object>(error: T | null | undefined): error is T {
  return !!error;
}

export function hsProcessStateShouldBroadcast(
  running: boolean,
  lastRunning: boolean,
  hadDetectionError: boolean,
): boolean {
  return running !== lastRunning || hadDetectionError;
}

export function hsProcessJustExited(wasRunning: boolean, running: boolean): boolean {
  return wasRunning && !running;
}
