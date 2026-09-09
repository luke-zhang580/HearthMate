import * as fs from 'node:fs';
import * as path from 'node:path';
import { randomBytes } from 'node:crypto';

/**
 * 原子写文件：先写入同目录临时文件，再 rename 覆盖目标。
 * rename 在同一文件系统上是原子操作，可避免进程在写入中途崩溃/断电导致
 * 目标文件被截断成半截 JSON（历史战绩、卡组库、设置等丢失）。
 *
 * Windows 边缘：目标被杀毒/句柄短暂占用时 rename 可能抛 EPERM/EACCES/EEXIST/EBUSY，
 * 此时只做有限退避重试；最终失败则抛错并保留旧目标，绝不 copy 覆盖出半文件。
 * tmp 名含随机后缀，同进程同毫秒并发写同一文件不会互相覆盖。
 */
const RENAME_MAX_ATTEMPTS = 4;
const RENAME_RETRY_BASE_DELAY_MS = 5;
const RETRYABLE_RENAME_CODES = new Set(['EPERM', 'EACCES', 'EEXIST', 'EBUSY']);
const READ_MAX_ATTEMPTS = 3;
const RETRYABLE_READ_CODES = new Set(['EIO', 'EPERM', 'EACCES', 'EBUSY']);

function sleepSync(ms: number): void {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

function fsyncBestEffort(fd: number): void {
  try {
    fs.fsyncSync(fd);
  } catch (e) {
    const code = (e as NodeJS.ErrnoException).code;
    // Windows 对只读句柄/临时目录 fsync 可能 EPERM；内容已落盘，不把整次原子写打成失败
    if (code !== 'EPERM' && code !== 'EACCES' && code !== 'EBADF') throw e;
  }
}

export function writeFileAtomic(file: string, data: string | Buffer): void {
  const dir = path.dirname(file);
  fs.mkdirSync(dir, { recursive: true });
  const tmp = path.join(
    dir,
    `.${path.basename(file)}.${process.pid}.${randomBytes(4).toString('hex')}.tmp`,
  );
  try {
    fs.writeFileSync(tmp, data);
    const tmpFd = fs.openSync(tmp, 'r+');
    try {
      fsyncBestEffort(tmpFd);
    } finally {
      fs.closeSync(tmpFd);
    }
    for (let attempt = 1; ; attempt++) {
      try {
        fs.renameSync(tmp, file);
        break;
      } catch (e) {
        const code = (e as NodeJS.ErrnoException).code;
        if (!code || !RETRYABLE_RENAME_CODES.has(code) || attempt >= RENAME_MAX_ATTEMPTS) {
          throw e;
        }
        sleepSync(RENAME_RETRY_BASE_DELAY_MS * 2 ** (attempt - 1));
      }
    }
    try {
      // rename 已是提交点；之后的耐久性增强一律 best-effort，不能把已成功提交误报失败。
      const finalFd = fs.openSync(file, 'r+');
      try {
        fsyncBestEffort(finalFd);
      } finally {
        fs.closeSync(finalFd);
      }
    } catch {
      /* 新目标已原子提交；调用方不得据此回滚内存到旧值 */
    }
    try {
      const dirFd = fs.openSync(dir, 'r');
      try {
        fsyncBestEffort(dirFd);
      } finally {
        fs.closeSync(dirFd);
      }
    } catch {
      /* Windows 可能不允许打开目录句柄；文件本身已 fsync */
    }
  } catch (e) {
    try {
      if (fs.existsSync(tmp)) fs.unlinkSync(tmp);
    } catch {
      /* 清理临时文件失败可忽略 */
    }
    throw e;
  }
}

/** 原子写 JSON。indent 传入 JSON.stringify 的第三参（默认紧凑）。 */
export function writeJsonAtomic(file: string, value: unknown, indent?: number | string): void {
  writeFileAtomic(file, JSON.stringify(value, null, indent));
}

/** 用户目录里可进备份包的文件名；缺文件跳过，不造空档 */
export const BACKUP_USER_DATA_FILES = [
  'matches.json',
  'matches.json.wal',
  'decks.json',
  'settings.json',
  'arena.json',
  'quality.json',
  'meta-stats.json',
  'archetypes.json',
  'http-overlay.token',
] as const;
// 注：旧版备份包里可能还有 history-wiped-v1（已删除的首启清洗标记）；不在白名单内即被忽略，无需特判。

/** ISO 时间戳改成目录名安全片段 */
export function backupDirStamp(iso: string): string {
  return iso.replace(/[:.]/g, '-');
}

export function backupDestDir(parent: string, stamp: string): string {
  return path.join(parent, `hearthmate-backup-${stamp}`);
}

export function backupStagingDir(parent: string, pid: number, nowMs: number): string {
  return path.join(parent, `.hearthmate-backup-${pid}-${nowMs}.tmp`);
}

export function backupOpenDialogOpts(): {
  properties: Array<'openDirectory' | 'createDirectory'>;
} {
  return { properties: ['openDirectory', 'createDirectory'] };
}

export function backupCopyUserDataFiles(
  names: readonly string[],
  userData: string,
  destDir: string,
  io: {
    exists: (p: string) => boolean;
    copy: (src: string, dest: string) => void;
  },
): string[] {
  const copied: string[] = [];
  for (const name of names) {
    const src = userDataFile(userData, name);
    if (!io.exists(src)) continue;
    io.copy(src, userDataFile(destDir, name));
    copied.push(name);
  }
  return copied;
}

export const BACKUP_MANIFEST_NOTE =
  'Integration secrets use machine-bound safeStorage and may require re-entry.';

export function backupManifestJson(opts: {
  version: string;
  createdAt: string;
  files: readonly string[];
}): string {
  return `${JSON.stringify(
    {
      version: opts.version,
      createdAt: opts.createdAt,
      files: opts.files,
      note: BACKUP_MANIFEST_NOTE,
    },
    null,
    2,
  )}\n`;
}

export function backupIpcCanceled(copied: string[]): {
  ok: false;
  copied: string[];
  error: 'cancel';
} {
  return { ok: false, copied, error: 'cancel' };
}

export function backupIpcOk(
  copied: string[],
  dest: string,
): { ok: true; copied: string[]; path: string } {
  return { ok: true, copied, path: dest };
}

export function backupIpcFailed(): { ok: false; copied: string[]; error: 'write' } {
  return { ok: false, copied: [], error: 'write' };
}

/**
 * 从备份目录恢复到空/目标 userData：只拷白名单文件（旧版备份包里多出的文件，如已废弃的
 * history-wiped-v1 标记，一律不搬）。IO 可注入，测试不启 Electron。
 */
export function restoreUserDataFiles(
  names: readonly string[],
  backupDir: string,
  userData: string,
  io: {
    exists: (p: string) => boolean;
    copy: (src: string, dest: string) => void;
  },
): string[] {
  return backupCopyUserDataFiles(names, backupDir, userData, io);
}

/** 用户目录下的单层文件/目录名；拒绝 ../ 与子路径 */
export function userDataFile(userData: string, fileName: string): string {
  if (!fileName || path.basename(fileName) !== fileName) {
    throw new Error('userData fileName must be a single path segment');
  }
  return path.join(userData, fileName);
}

/** 用户目录优先、安装包 data/ 兜底；fileName 必须是单层文件名 */
export function userThenBundledJson(userData: string, appPath: string, fileName: string): string[] {
  if (!fileName || path.basename(fileName) !== fileName) return [];
  return [path.join(userData, fileName), path.join(appPath, 'data', fileName)];
}

export function relatedCardsJsonPaths(userData: string, appPath: string): string[] {
  return [
    path.join(userData, 'cards', 'related-cards.json'),
    path.join(appPath, 'data', 'related-cards.json'),
  ];
}

export function firestonePackJsonPaths(userData: string, appPath: string): string[] {
  return [
    path.join(userData, 'cards', 'firestone-pack.json'),
    path.join(appPath, 'data', 'firestone-pack.json'),
  ];
}

/** 对杀毒扫描/网络盘瞬时占用做有限同步重试；持续失败由调用方决定降级，绝不判成 JSON 损坏。 */
export function readTextFileWithRetry(file: string): string {
  for (let attempt = 1; ; attempt++) {
    try {
      return fs.readFileSync(file, 'utf8');
    } catch (e) {
      const code = (e as NodeJS.ErrnoException).code;
      if (!code || !RETRYABLE_READ_CODES.has(code) || attempt >= READ_MAX_ATTEMPTS) throw e;
      sleepSync(RENAME_RETRY_BASE_DELAY_MS * 2 ** (attempt - 1));
    }
  }
}

/**
 * 安全读取 JSON：文件不存在 / I/O 读失败 / 解析失败 / 形状不符时返回 fallback。
 * onReadError 只在 I/O 读失败时回调（保留原文件，后续启动仍可恢复）；
 * JSON 损坏或形状不符且文件存在时，把坏文件备份为 <file>.corrupt-<ts> 以便排查。
 */
function readJsonSafe<T>(
  file: string,
  fallback: T,
  isValid: (parsed: unknown) => boolean,
  onReadError?: (error: unknown) => void,
): T {
  if (!fs.existsSync(file)) return fallback;
  let text: string;
  try {
    text = readTextFileWithRetry(file);
  } catch (error) {
    // I/O 故障不等于内容损坏；保留原文件，后续启动仍可恢复。
    onReadError?.(error);
    return fallback;
  }
  try {
    const parsed: unknown = JSON.parse(text);
    if (isValid(parsed)) return parsed as T;
    backupCorrupt(file);
    return fallback;
  } catch {
    backupCorrupt(file);
    return fallback;
  }
}

const isPlainObject = (v: unknown): boolean => !!v && typeof v === 'object' && !Array.isArray(v);

/** 安全读取 JSON 数组：根不是数组视为损坏（备份 + fallback）。 */
export function readJsonArraySafe<T>(
  file: string,
  fallback: T[] = [],
  onReadError?: (error: unknown) => void,
): T[] {
  return readJsonSafe(file, fallback, Array.isArray, onReadError);
}

/** 安全读取 JSON 对象：根为 null / 数组 / 非对象视为损坏（备份 + fallback）。 */
export function readJsonObjectSafe<T extends object>(
  file: string,
  fallback: T,
  onReadError?: (error: unknown) => void,
): T {
  return readJsonSafe(file, fallback, isPlainObject, onReadError);
}

function backupCorrupt(file: string): void {
  try {
    if (fs.existsSync(file)) fs.renameSync(file, `${file}.corrupt-${Date.now()}`);
  } catch {
    /* 备份失败不应阻断主流程 */
  }
}
