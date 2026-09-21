import * as fs from 'node:fs';
import * as path from 'node:path';
import { createHash, randomBytes } from 'node:crypto';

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

/** 文件不存在（首次使用）；其它 I/O（EACCES / EIO / EISDIR）必须当读失败，不能当成空库。 */
export function isNotFoundError(error: unknown): boolean {
  return (error as NodeJS.ErrnoException)?.code === 'ENOENT';
}

/** 同一目标最多保留的 .corrupt-* 备份数；超出删最旧（L-27：每次启动多一份无上限） */
export const CORRUPT_BACKUP_KEEP = 5;
/** 启动期清理：不属于本进程、且超过此年龄的 .tmp 残留才删（避免误删并行进程正在写的文件） */
export const STALE_TEMP_MAX_AGE_MS = 60 * 60 * 1000;

/**
 * 同步路径不再 sleep（L-27：此前用 Atomics.wait 阻塞主线程 ≤35 ms）。
 * Windows 杀毒短暂占用通常在微秒级释放，连续重试已足够；需要真正退避的调用方走 async 版本。
 */
function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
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

/**
 * 原子写的耐久性档位（M6）。
 *
 * `fsync: false` 只省掉三次 fsync（tmp / 目标 / 目录），**rename 仍然是原子的**——
 * 崩溃时最坏是回到上一份完整内容，绝不会出现半截 JSON。设置这类「丢最后一次改动
 * 无所谓、但每次拖动面板都要写一遍」的存储用它；战绩 / 竞技场这类不可再生的记录
 * 保持默认 fsync。
 */
interface AtomicWriteOptions {
  fsync?: boolean;
}

export function writeFileAtomic(
  file: string,
  data: string | Buffer,
  opts: AtomicWriteOptions = {},
): void {
  const durable = opts.fsync !== false;
  const dir = path.dirname(file);
  fs.mkdirSync(dir, { recursive: true });
  const tmp = path.join(
    dir,
    `.${path.basename(file)}.${process.pid}.${randomBytes(4).toString('hex')}.tmp`,
  );
  try {
    fs.writeFileSync(tmp, data);
    if (durable) {
      const tmpFd = fs.openSync(tmp, 'r+');
      try {
        fsyncBestEffort(tmpFd);
      } finally {
        fs.closeSync(tmpFd);
      }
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
      }
    }
    if (durable) {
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
export function writeJsonAtomic(
  file: string,
  value: unknown,
  indent?: number | string,
  opts?: AtomicWriteOptions,
): void {
  writeFileAtomic(file, JSON.stringify(value, null, indent), opts);
}

/** 异步原子写 JSON（M6 设置合并落盘、D6 卡库缓存都走这条；大文件不再在主线程同步序列化 + 写盘） */
export async function writeJsonAtomicAsync(
  file: string,
  value: unknown,
  indent?: number | string,
  opts?: AtomicWriteOptions,
): Promise<void> {
  await writeFileAtomicAsync(file, JSON.stringify(value, null, indent), opts);
}

/**
 * 异步原子写（D-16）：大文件（云缓存可达 16 MB）不再在主线程同步写；
 * rename 退避用真正的定时器而非阻塞等待。语义与 writeFileAtomic 相同：失败保留旧目标。
 */
export async function writeFileAtomicAsync(
  file: string,
  data: string | Buffer,
  opts: AtomicWriteOptions = {},
): Promise<void> {
  const durable = opts.fsync !== false;
  const fsp = fs.promises;
  const dir = path.dirname(file);
  await fsp.mkdir(dir, { recursive: true });
  const tmp = path.join(
    dir,
    `.${path.basename(file)}.${process.pid}.${randomBytes(4).toString('hex')}.tmp`,
  );
  try {
    const handle = await fsp.open(tmp, 'w');
    try {
      await handle.writeFile(data);
      if (durable) {
        try {
          await handle.sync();
        } catch (e) {
          const code = (e as NodeJS.ErrnoException).code;
          if (code !== 'EPERM' && code !== 'EACCES' && code !== 'EBADF') throw e;
        }
      }
    } finally {
      await handle.close();
    }
    for (let attempt = 1; ; attempt++) {
      try {
        await fsp.rename(tmp, file);
        break;
      } catch (e) {
        const code = (e as NodeJS.ErrnoException).code;
        if (!code || !RETRYABLE_RENAME_CODES.has(code) || attempt >= RENAME_MAX_ATTEMPTS) {
          throw e;
        }
        await sleep(RENAME_RETRY_BASE_DELAY_MS * 2 ** (attempt - 1));
      }
    }
  } catch (e) {
    try {
      await fsp.unlink(tmp);
    } catch {
      /* 清理临时文件失败可忽略 */
    }
    throw e;
  }
}

const TEMP_FILE_RE = /^\.(.+)\.(\d+)\.[0-9a-f]{8}\.tmp$/;

/**
 * 启动期清理原子写残留的 `.<name>.<pid>.<hex>.tmp`（L-27）。
 * 只删「不是本进程写的、且年龄超过 STALE_TEMP_MAX_AGE_MS」的文件；
 * 传 baseName 时只清同名目标的残留（各存储各扫自己的文件）。返回删除的文件名。
 */
export function cleanupStaleTempFiles(
  dir: string,
  opts: { baseName?: string; nowMs?: number; pid?: number } = {},
): string[] {
  const removed: string[] = [];
  let names: string[];
  try {
    names = fs.readdirSync(dir);
  } catch {
    return removed;
  }
  const now = opts.nowMs ?? Date.now();
  const selfPid = opts.pid ?? process.pid;
  for (const name of names) {
    const m = TEMP_FILE_RE.exec(name);
    if (!m) continue;
    if (opts.baseName !== undefined && m[1] !== opts.baseName) continue;
    if (Number(m[2]) === selfPid) continue;
    const full = path.join(dir, name);
    try {
      if (now - fs.statSync(full).mtimeMs < STALE_TEMP_MAX_AGE_MS) continue;
      fs.unlinkSync(full);
      removed.push(name);
    } catch {
      /* 已被别人清理或占用；下次启动再试 */
    }
  }
  return removed;
}

/** 用户目录里可进备份包的文件名；缺文件跳过，不造空档 */
export const BACKUP_USER_DATA_FILES = [
  'matches.json',
  'matches.json.wal',
  // 只追加的战绩归档与退出时 spill 的待重投队列：不备份等于备份包缺一段历史（D 跨模块 4 / T-02）
  'matches.archive.jsonl',
  'pending-matches.json',
  'decks.json',
  // 卡组库的增量 WAL（D-22）：不备份等于丢掉最近几次保存 / 删除
  'decks.json.wal',
  'settings.json',
  'arena.json',
  'quality.json',
  'meta-stats.json',
  'archetypes.json',
  'http-overlay.token',
  'cloud-endpoints.json',
] as const;
/** 需要整树复制的用户资源（皮肤底图等）；相对 userData 的单层目录名 */
export const BACKUP_USER_DATA_TREES = ['skins'] as const;
export const BACKUP_MANIFEST_FORMAT = 2;
/** 新版备份统一落在 userData/backups；旧版曾直接落在 userData 根目录。 */
export const BACKUPS_DIR_NAME = 'backups';
// 注：旧版备份包里可能还有 history-wiped-v1（已删除的首启清洗标记）；不在白名单内即被忽略，无需特判。

export function backupsDir(userData: string): string {
  return path.join(userData, BACKUPS_DIR_NAME);
}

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
    mkdir?: (p: string) => void;
  },
): string[] {
  const copied: string[] = [];
  for (const name of names) {
    const src = backupJoin(userData, name);
    if (!io.exists(src)) continue;
    const dest = backupJoin(destDir, name);
    io.mkdir?.(path.dirname(dest));
    io.copy(src, dest);
    copied.push(name);
  }
  return copied;
}

export const BACKUP_MANIFEST_NOTE =
  'Integration secrets use machine-bound safeStorage and may require re-entry.';

interface BackupManifestEntry {
  name: string;
  bytes: number;
  sha256: string;
}

export function backupDigestOf(name: string, data: Buffer): BackupManifestEntry {
  return { name, bytes: data.length, sha256: createHash('sha256').update(data).digest('hex') };
}

export function backupFileDigest(name: string, file: string): BackupManifestEntry {
  return backupDigestOf(name, fs.readFileSync(file));
}

export function backupManifestJson(opts: {
  version: string;
  createdAt: string;
  files: readonly string[];
  entries?: readonly BackupManifestEntry[];
}): string {
  return `${JSON.stringify(
    {
      format: BACKUP_MANIFEST_FORMAT,
      version: opts.version,
      createdAt: opts.createdAt,
      files: opts.files,
      ...(opts.entries ? { entries: opts.entries } : {}),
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

/** 备份目录名前缀（backupDestDir 的产物） */
const BACKUP_DIR_PREFIX = 'hearthmate-backup-';

/** 目录名是否是本应用产出的备份包 */
export function isBackupDirName(name: string): boolean {
  return name.startsWith(BACKUP_DIR_PREFIX);
}

/**
 * 同时发现新版 `userData/backups/*` 与旧版 `userData/hearthmate-backup-*`。
 * 新目录优先、各目录内按名字倒序（时间戳名即新→旧）。
 */
export function discoverBackupDirs(
  userData: string,
  readdir: (p: string) => string[] = (p) => fs.readdirSync(p),
  isDirectory: (p: string) => boolean = (p) => fs.statSync(p).isDirectory(),
): string[] {
  const roots = [backupsDir(userData), userData];
  const found: string[] = [];
  for (const root of roots) {
    let names: string[];
    try {
      names = readdir(root);
    } catch {
      continue;
    }
    for (const name of names.filter(isBackupDirName).sort().reverse()) {
      const full = path.join(root, name);
      try {
        if (isDirectory(full)) found.push(full);
      } catch {
        /* 已被删除或无权读取：忽略该候选 */
      }
    }
  }
  return found;
}

/** 恢复目录选择器起点：发现旧根目录备份时展示 userData（也能看到 backups 子目录）。 */
export function backupRestoreStartDir(userData: string): string {
  const currentRoot = backupsDir(userData);
  const found = discoverBackupDirs(userData);
  if (!found.length) return userData;
  return found.some((p) => path.dirname(p) === userData) ? userData : currentRoot;
}

/**
 * 恢复入口的候选（M8）：userData 里的 `.corrupt-<ts>` 残留（设置/战绩损坏时自动留下的
 * 原件）按「目标文件 → 备份文件名（新→旧）」归类。此前这些文件只在磁盘上躺着，
 * 界面上没有任何入口，用户无从知道「我的战绩其实还在」。
 */
export function listCorruptBackups(
  userData: string,
  readdir: (p: string) => string[] = (p) => fs.readdirSync(p),
): { target: string; backups: string[] }[] {
  let names: string[];
  try {
    names = readdir(userData);
  } catch {
    return [];
  }
  const byTarget = new Map<string, { name: string; ts: number }[]>();
  for (const name of names) {
    const m = /^(.+)\.corrupt-(\d+)$/.exec(name);
    if (!m) continue;
    const list = byTarget.get(m[1]) ?? [];
    list.push({ name, ts: Number(m[2]) });
    byTarget.set(m[1], list);
  }
  return [...byTarget.entries()]
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([target, list]) => ({
      target,
      backups: list.sort((a, b) => b.ts - a.ts).map((e) => e.name),
    }));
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

/** 用户目录下的相对路径（备份皮肤树用）；拒绝 `.` / `..` 与绝对路径。 */
function userDataRel(userData: string, rel: string): string {
  const parts = rel.replace(/\\/g, '/').split('/').filter(Boolean);
  if (!parts.length || parts.some((p) => p === '.' || p === '..')) {
    throw new Error('userData rel must be a safe relative path');
  }
  const dest = path.resolve(userData, ...parts);
  const root = path.resolve(userData);
  if (dest !== root && !dest.startsWith(root + path.sep)) {
    throw new Error('userData rel escapes userData');
  }
  return dest;
}

export function backupJoin(root: string, name: string): string {
  return name.includes('/') || name.includes('\\')
    ? userDataRel(root, name)
    : userDataFile(root, name);
}

/** 复制 userData 下的一棵目录树；返回 POSIX 相对路径。缺目录跳过。 */
export function backupCopyUserDataTree(
  relDir: string,
  userData: string,
  destDir: string,
  io: {
    exists: (p: string) => boolean;
    stat: (p: string) => { isDirectory(): boolean; isFile(): boolean };
    readdir: (p: string) => string[];
    mkdir: (p: string) => void;
    copy: (src: string, dest: string) => void;
  },
): string[] {
  const copied: string[] = [];
  const walk = (rel: string): void => {
    const src = userDataRel(userData, rel);
    if (!io.exists(src)) return;
    const st = io.stat(src);
    if (st.isDirectory()) {
      io.mkdir(userDataRel(destDir, rel));
      for (const name of io.readdir(src)) {
        if (name === '.' || name === '..') continue;
        walk(`${rel}/${name}`);
      }
      return;
    }
    if (!st.isFile()) return;
    const dest = userDataRel(destDir, rel);
    io.mkdir(path.dirname(dest));
    io.copy(src, dest);
    copied.push(rel.replace(/\\/g, '/'));
  };
  walk(relDir.replace(/\\/g, '/'));
  return copied;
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
    }
  }
}

/**
 * 内容损坏的结构化信息（D-02 / D-09）：
 * - parse：JSON 解析失败；shape：根形状不符 —— 原文件改名为 backup（改名失败 backup 缺省）；
 * - elements：根合法但部分元素通不过清洗 —— 原文件**复制**为 backup 后原位保留，
 *   dropped/total 为丢弃/总条数；rewritten 表示已用清洗后的元素原子重写原文件（调用方要求时）。
 * 调用方据此决定：backup 缺省（或要求重写却未重写）→ 本次启动禁止任何覆盖写；否则可正常运行并向 UI 透出。
 */
export interface JsonCorruptInfo {
  kind: 'parse' | 'shape' | 'elements';
  backup?: string;
  dropped?: number;
  total?: number;
  rewritten?: boolean;
}

interface ReadJsonOptions {
  /** 内容损坏（解析失败 / 根形状 / 元素级）回调；I/O 失败仍走 onReadError */
  onCorrupt?: (info: JsonCorruptInfo) => void;
}

/**
 * 安全读取 JSON：文件不存在 / I/O 读失败 / 解析失败 / 形状不符时返回 fallback。
 * onReadError 只在 I/O 读失败时回调（保留原文件，后续启动仍可恢复）；
 * JSON 损坏或形状不符且文件存在时，把坏文件备份为 <file>.corrupt-<ts> 以便排查，并回调 onCorrupt。
 */
function readJsonSafe<T>(
  file: string,
  fallback: T,
  isValid: (parsed: unknown) => boolean,
  onReadError?: (error: unknown) => void,
  opts?: ReadJsonOptions,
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
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    const backup = backupCorrupt(file);
    opts?.onCorrupt?.({ kind: 'parse', ...(backup ? { backup } : {}) });
    return fallback;
  }
  if (isValid(parsed)) return parsed as T;
  const backup = backupCorrupt(file);
  opts?.onCorrupt?.({ kind: 'shape', ...(backup ? { backup } : {}) });
  return fallback;
}

const isPlainObject = (v: unknown): boolean => !!v && typeof v === 'object' && !Array.isArray(v);

interface ReadJsonArrayOptions<T> extends ReadJsonOptions {
  /**
   * 元素级清洗：返回 null 的元素视为损坏元素（D-02）。有任何元素被丢弃时：
   * 先把原文件复制为 .corrupt-<ts>，再按 rewrite 决定是否用清洗后的数组原子重写原文件，
   * 然后回调 onCorrupt({ kind: 'elements', dropped, total, backup, rewritten })。
   * 复制失败时不重写（原文件原样保留），backup 缺省，由调用方进入拒写模式。
   */
  element?: (item: unknown, index: number) => T | null;
  /** 备份成功后是否用清洗结果重写原文件（缺省 false）；indent 同 writeJsonAtomic */
  rewrite?: boolean;
  indent?: number | string;
}

/**
 * 安全读取 JSON 数组：根不是数组视为损坏（备份 + fallback）。
 * 传 element 清洗器时同时做元素级损坏处理（见 ReadJsonArrayOptions）。
 */
export function readJsonArraySafe<T>(
  file: string,
  fallback: T[] = [],
  onReadError?: (error: unknown) => void,
  opts?: ReadJsonArrayOptions<T>,
): T[] {
  const raw = readJsonSafe<unknown[]>(file, fallback, Array.isArray, onReadError, opts);
  if (!opts?.element || raw === fallback) return raw as T[];
  const kept: T[] = [];
  let dropped = 0;
  for (let i = 0; i < raw.length; i++) {
    const clean = opts.element(raw[i], i);
    if (clean === null) dropped++;
    else kept.push(clean);
  }
  if (dropped === 0) return kept;
  const backup = copyCorrupt(file);
  let rewritten = false;
  if (backup && opts.rewrite) {
    try {
      writeJsonAtomic(file, kept, opts.indent);
      rewritten = true;
    } catch {
      /* 重写失败：原文件仍在（原子写失败不破坏目标），调用方按未重写处理 */
    }
  }
  opts.onCorrupt?.({
    kind: 'elements',
    dropped,
    total: raw.length,
    ...(backup ? { backup } : {}),
    rewritten,
  });
  return kept;
}

/** 安全读取 JSON 对象：根为 null / 数组 / 非对象视为损坏（备份 + fallback）。 */
export function readJsonObjectSafe<T extends object>(
  file: string,
  fallback: T,
  onReadError?: (error: unknown) => void,
  opts?: ReadJsonOptions,
): T {
  return readJsonSafe(file, fallback, isPlainObject, onReadError, opts);
}

function corruptBackupName(file: string): string {
  return `${file}.corrupt-${Date.now()}`;
}

/** 改名备份（根级损坏：原文件不可用，让位给后续原子写）；成功返回备份路径。 */
function backupCorrupt(file: string): string | undefined {
  try {
    if (!fs.existsSync(file)) return undefined;
    const dest = corruptBackupName(file);
    fs.renameSync(file, dest);
    pruneCorruptBackups(file);
    return dest;
  } catch {
    /* 备份失败不应阻断主流程；调用方据 backup 缺省进入拒写模式 */
    return undefined;
  }
}

/** 复制备份（元素级损坏：原文件仍含合法元素，原位保留）；成功返回备份路径。 */
function copyCorrupt(file: string): string | undefined {
  try {
    const dest = corruptBackupName(file);
    fs.copyFileSync(file, dest, fs.constants.COPYFILE_EXCL);
    pruneCorruptBackups(file);
    return dest;
  } catch {
    return undefined;
  }
}

/** 同一目标的 .corrupt-<ts> 只保留最新 CORRUPT_BACKUP_KEEP 份（L-27）。返回删除的文件名。 */
export function pruneCorruptBackups(file: string, keep = CORRUPT_BACKUP_KEEP): string[] {
  const removed: string[] = [];
  const dir = path.dirname(file);
  const prefix = `${path.basename(file)}.corrupt-`;
  let names: string[];
  try {
    names = fs.readdirSync(dir);
  } catch {
    return removed;
  }
  const backups = names
    .filter((n) => n.startsWith(prefix) && /^\d+$/.test(n.slice(prefix.length)))
    .sort((a, b) => Number(a.slice(prefix.length)) - Number(b.slice(prefix.length)));
  while (backups.length > Math.max(0, keep)) {
    const oldest = backups.shift()!;
    try {
      fs.unlinkSync(path.join(dir, oldest));
      removed.push(oldest);
    } catch {
      /* 删不掉就留着，下次再试 */
    }
  }
  return removed;
}

/* ───────────────────── 数据恢复入口（M8） ───────────────────── */

interface RestoreConfirmDialogOpts {
  type: 'warning';
  buttons: string[];
  defaultId: number;
  cancelId: number;
  title: string;
  message: string;
  detail: string;
  noLink: true;
}

/** 恢复是整份覆盖，默认落在「取消」上 */
export function restoreConfirmDialogOpts(
  t: (key: string, fallback: string) => string,
): RestoreConfirmDialogOpts {
  return {
    type: 'warning',
    buttons: [t('dialog.restore.confirm', '覆盖并恢复'), t('dialog.restore.cancel', '取消')],
    defaultId: 1,
    cancelId: 1,
    title: t('dialog.restore.title', '从备份恢复'),
    message: t('dialog.restore.message', '确定要用该备份覆盖当前数据吗？'),
    detail: t(
      'dialog.restore.detail',
      '战绩、卡组库、设置等将被备份里的版本整份替换，当前数据不再保留。恢复后需要重启 HearthMate 才会生效。',
    ),
    noLink: true,
  };
}

export function restoreConfirmed(response: number): boolean {
  return response === 0;
}

export function restoreOk(restored: string[]): { ok: true; restored: string[] } {
  return { ok: true, restored };
}

export function restoreCanceled(): { ok: false; error: 'cancel' } {
  return { ok: false, error: 'cancel' };
}

export function restoreNotFound(): { ok: false; error: 'empty' } {
  return { ok: false, error: 'empty' };
}

export function restoreFailed(): { ok: false; error: 'write' } {
  return { ok: false, error: 'write' };
}
