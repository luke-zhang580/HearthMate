/**
 * 主进程日志落盘（M1）：滚动文件 appender + 诊断包素材。
 *
 * 此前生产环境零日志落盘——204 处 `console.*` 只进终端，打包版没有终端，
 * `uncaughtException` / `unhandledRejection` 的续命分支也只 console 一行。
 * 用户报「悬浮层突然不显示了」时没有任何可取证的东西。
 *
 * 不依赖 electron：只收一个目录路径，便于直接在临时目录上跑行为测试。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';

export type LogLevel = 'log' | 'info' | 'warn' | 'error' | 'debug';

/** userData 下的日志子目录 */
export const LOG_DIR_NAME = 'logs';
export const LOG_FILE_NAME = 'hearthmate.log';
/** 单文件上限：2 MB × 5 份 = 10 MB 封顶，够覆盖数天的正常运行 */
export const LOG_MAX_BYTES = 2 * 1024 * 1024;
export const LOG_KEEP_FILES = 5;
/** 批量落盘间隔：console 调用先进内存队列，到点一次 append（见 flush 的注释） */
export const LOG_FLUSH_MS = 300;
/** 队列超过这个体积立刻落盘，不等定时器（追赶期日志会很密） */
export const LOG_FLUSH_BYTES = 64 * 1024;
/** 单条日志上限：超长的直接截断，防止一次 JSON.stringify 把整个卡库写进日志 */
export const LOG_MAX_ENTRY = 8192;
/** 连续写失败达到此数即停写（磁盘满 / 无权限），不再每条日志都试一次 */
export const LOG_MAX_WRITE_ERRORS = 5;

/** 轮转后的文件名：hearthmate.log → hearthmate.1.log */
export function rotatedLogName(fileName: string, index: number): string {
  const ext = path.extname(fileName);
  const base = ext ? fileName.slice(0, -ext.length) : fileName;
  return `${base}.${index}${ext}`;
}

/**
 * 轮转的重命名序列（从旧到新），纯函数便于单测：
 * 先丢掉最老的一份，再把 n → n+1 逐个后移，最后当前文件变成 .1。
 */
export function rotationPlan(
  fileName: string,
  keep: number,
): { drop: string; renames: { from: string; to: string }[] } {
  const k = Math.max(1, Math.floor(keep));
  const renames: { from: string; to: string }[] = [];
  for (let i = k - 1; i >= 1; i--) {
    renames.push({ from: rotatedLogName(fileName, i), to: rotatedLogName(fileName, i + 1) });
  }
  renames.push({ from: fileName, to: rotatedLogName(fileName, 1) });
  return { drop: rotatedLogName(fileName, k), renames };
}

/**
 * 落盘前的脱敏：日志里出现过 http-overlay 地址（含 token）、safeStorage 密文、
 * Twitch OAuth 串。诊断包是要发给别人的，这几类必须在写盘那一刻就抹掉。
 */
export function redactLogText(text: string): string {
  return text
    .replace(/safeStorage:v1:[A-Za-z0-9+/=]+/g, 'safeStorage:v1:***')
    .replace(/oauth:[A-Za-z0-9]+/gi, 'oauth:***')
    .replace(/([?&]token=)[^&\s"']+/gi, '$1***');
}

function stringifyArg(arg: unknown): string {
  if (typeof arg === 'string') return arg;
  if (arg instanceof Error) return arg.stack ? `${arg.message}\n${arg.stack}` : arg.message;
  if (arg === null) return 'null';
  if (arg === undefined) return 'undefined';
  if (typeof arg === 'object') {
    try {
      return JSON.stringify(arg);
    } catch {
      return '[unserializable]';
    }
  }
  return String(arg);
}

/** console.* 的可变参数 → 单条日志正文（截断 + 脱敏） */
export function formatLogArgs(args: readonly unknown[], maxEntry = LOG_MAX_ENTRY): string {
  const raw = args.map(stringifyArg).join(' ');
  const redacted = redactLogText(raw);
  return redacted.length > maxEntry ? `${redacted.slice(0, maxEntry)}…[truncated]` : redacted;
}

export function formatLogLine(level: LogLevel, tsIso: string, body: string): string {
  return `${tsIso} [${level.toUpperCase()}] ${body}\n`;
}

export interface RollingFileLoggerOptions {
  fileName?: string;
  maxBytes?: number;
  keep?: number;
  flushMs?: number;
  flushBytes?: number;
  maxEntry?: number;
  now?: () => number;
}

/**
 * 按大小轮转的文件 appender。
 *
 * 为什么批量 + `appendFileSync` 而不是每条 `appendFile`（异步）：
 * 异步 append 的回调顺序不保证，崩溃时在途缓冲全丢；而**批量**之后一次同步 append
 * 只在 300 ms 节拍上发生一次、写几 KB（实测 <0.1 ms），比「每条 console 都同步写盘」
 * 便宜两个数量级，也不会像异步那样在 uncaughtException 之后丢掉最后几行——
 * 而最后几行恰恰是取证时最要紧的那几行。
 */
export class RollingFileLogger {
  private readonly fileName: string;
  private readonly maxBytes: number;
  private readonly keep: number;
  private readonly flushMs: number;
  private readonly flushBytes: number;
  private readonly maxEntry: number;
  private readonly now: () => number;
  private pending: string[] = [];
  private pendingBytes = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private size = 0;
  private writeErrors = 0;
  private closed = false;
  private lastErrorText: string | undefined;

  constructor(
    readonly dir: string,
    opts: RollingFileLoggerOptions = {},
  ) {
    this.fileName = opts.fileName ?? LOG_FILE_NAME;
    this.maxBytes = Math.max(1024, opts.maxBytes ?? LOG_MAX_BYTES);
    this.keep = Math.max(1, opts.keep ?? LOG_KEEP_FILES);
    this.flushMs = Math.max(0, opts.flushMs ?? LOG_FLUSH_MS);
    this.flushBytes = Math.max(0, opts.flushBytes ?? LOG_FLUSH_BYTES);
    this.maxEntry = opts.maxEntry ?? LOG_MAX_ENTRY;
    this.now = opts.now ?? Date.now;
    try {
      fs.mkdirSync(dir, { recursive: true });
      this.size = fs.statSync(this.file).size;
    } catch {
      // 目录建不出来 / 文件还不存在：size 保持 0，首次 flush 再试
      this.size = 0;
    }
  }

  get file(): string {
    return path.join(this.dir, this.fileName);
  }

  /** 最近一次写盘失败原因；正常时 undefined（状态页可据此提示日志不可用） */
  get lastError(): string | undefined {
    return this.lastErrorText;
  }

  get stopped(): boolean {
    return this.writeErrors >= LOG_MAX_WRITE_ERRORS;
  }

  write(level: LogLevel, args: readonly unknown[]): void {
    if (this.closed || this.stopped) return;
    const line = formatLogLine(level, new Date(this.now()).toISOString(), this.formatArgs(args));
    this.pending.push(line);
    this.pendingBytes += Buffer.byteLength(line, 'utf8');
    if (this.pendingBytes >= this.flushBytes) {
      this.flushSync();
      return;
    }
    if (this.timer || this.flushMs === 0) {
      if (this.flushMs === 0) this.flushSync();
      return;
    }
    this.timer = setTimeout(() => {
      this.timer = null;
      this.flushSync();
    }, this.flushMs);
    this.timer.unref?.();
  }

  private formatArgs(args: readonly unknown[]): string {
    return formatLogArgs(args, this.maxEntry);
  }

  /** 把队列写进当前文件，必要时先轮转。任何 I/O 失败只计数，绝不抛回调用方。 */
  flushSync(): void {
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    if (!this.pending.length || this.stopped) return;
    const chunk = this.pending.join('');
    this.pending = [];
    this.pendingBytes = 0;
    const bytes = Buffer.byteLength(chunk, 'utf8');
    try {
      if (this.size > 0 && this.size + bytes > this.maxBytes) this.rotate();
      fs.mkdirSync(this.dir, { recursive: true });
      fs.appendFileSync(this.file, chunk, 'utf8');
      this.size += bytes;
      this.writeErrors = 0;
      this.lastErrorText = undefined;
    } catch (err) {
      this.writeErrors += 1;
      this.lastErrorText = err instanceof Error ? err.message : String(err);
    }
  }

  private rotate(): void {
    const plan = rotationPlan(this.fileName, this.keep);
    try {
      fs.rmSync(path.join(this.dir, plan.drop), { force: true });
    } catch {
      /* 删不掉就让它被后续 rename 覆盖 */
    }
    for (const { from, to } of plan.renames) {
      try {
        fs.renameSync(path.join(this.dir, from), path.join(this.dir, to));
      } catch {
        /* 缺文件是正常的（还没轮转够份数） */
      }
    }
    this.size = 0;
  }

  close(): void {
    this.flushSync();
    this.closed = true;
  }

  /** 当前目录里属于本 appender 的文件（新→旧），诊断包据此收集 */
  files(): string[] {
    const names = [this.fileName];
    for (let i = 1; i <= this.keep; i++) names.push(rotatedLogName(this.fileName, i));
    return names.filter((n) => {
      try {
        return fs.statSync(path.join(this.dir, n)).isFile();
      } catch {
        return false;
      }
    });
  }
}

/** 被接管的 console 方法；返回恢复函数 */
export type ConsoleLike = Pick<Console, 'log' | 'info' | 'warn' | 'error' | 'debug'>;

/**
 * 把 console.* 接到文件 appender 上：**先写盘再转发原实现**，
 * 这样即使原实现（打包版的 stdout 可能已关闭）抛错，日志也已经进队列。
 */
export function installConsoleFileLogger(
  logger: Pick<RollingFileLogger, 'write'>,
  target: ConsoleLike = console,
): () => void {
  const levels: LogLevel[] = ['log', 'info', 'warn', 'error', 'debug'];
  const original = new Map<LogLevel, (...args: unknown[]) => void>();
  for (const level of levels) {
    const prev = target[level].bind(target) as (...args: unknown[]) => void;
    original.set(level, prev);
    target[level] = ((...args: unknown[]) => {
      try {
        logger.write(level, args);
      } catch {
        /* 日志落盘绝不能反过来打断业务调用 */
      }
      prev(...args);
    }) as Console[LogLevel];
  }
  return () => {
    for (const [level, prev] of original) target[level] = prev as Console[LogLevel];
  };
}

/* ─────────────────────────── 诊断包（M1 第二半） ─────────────────────────── */

export const DIAG_DIR_PREFIX = 'hearthmate-diagnostics-';

export function diagnosticsDirName(iso: string): string {
  return `${DIAG_DIR_PREFIX}${iso.replace(/[:.]/g, '-')}`;
}

export interface DiagnosticsEnvironment {
  appVersion: string;
  platform: string;
  arch: string;
  locale: string;
  versions: Record<string, string>;
  userData: string;
  hsPath?: string;
  logsDir?: string;
  sidecar?: {
    version?: string;
    offsetsSchema?: string;
    capabilities?: string[];
    impl?: string;
    offsetsSource?: string;
  };
  hsWindowMode?: string;
  createdAt: string;
}

/** 诊断包里的环境说明；纯文本，用户能自己先看一眼再决定发不发 */
export function diagnosticsEnvironmentText(env: DiagnosticsEnvironment): string {
  const lines = [
    `createdAt      ${env.createdAt}`,
    `appVersion     ${env.appVersion}`,
    `platform       ${env.platform} ${env.arch}`,
    `locale         ${env.locale}`,
    `userData       ${env.userData}`,
    `hsPath         ${env.hsPath ?? '(not found)'}`,
    `logsDir        ${env.logsDir ?? '(not found)'}`,
    `hsWindowMode   ${env.hsWindowMode ?? '(untracked)'}`,
    `sidecar        ${env.sidecar?.version ?? '(none)'} / ${env.sidecar?.offsetsSchema ?? '-'}`,
    `sidecarImpl    ${env.sidecar?.impl ?? '-'} / ${env.sidecar?.offsetsSource ?? '-'}`,
    `capabilities   ${env.sidecar?.capabilities?.join(',') ?? '-'}`,
  ];
  for (const [k, v] of Object.entries(env.versions)) lines.push(`${k.padEnd(14)} ${v}`);
  return `${lines.join('\n')}\n`;
}

/** 诊断包结果：调用方据此给状态页回执 */
export interface DiagnosticsResult {
  ok: boolean;
  path?: string;
  files?: string[];
  error?: string;
}

export function diagnosticsOk(dest: string, files: string[]): DiagnosticsResult {
  return { ok: true, path: dest, files };
}

export function diagnosticsCanceled(): DiagnosticsResult {
  return { ok: false, error: 'cancel' };
}

export function diagnosticsFailed(): DiagnosticsResult {
  return { ok: false, error: 'write' };
}
