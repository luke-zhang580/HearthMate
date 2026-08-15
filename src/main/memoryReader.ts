/**
 * 实验性只读内存侧车管理器（unityspy 风格）。
 * 默认关闭；启用后 spawn sidecar/HmReader.exe，解析 stdout JSON 行。
 * 不注入、不修改游戏；编译失败静默降级。
 */
import { spawn, spawnSync, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { parseArenaDraftChoices } from './arenaPickScore';
import { powershellExePath, windowsSystem32Path } from './hsPath';

export interface MemReaderState {
  attached: boolean;
  scene?: number;
  rank?: string;
  bgRating?: number;
  /** 竞技场当前三选一（仅内存读到恰好 3 张时） */
  arenaChoices?: string[];
  /** 侧车不可用 / 编译失败 / 放弃重启时供状态页展示 */
  error?: string;
}

export function memoryReaderStateOrDetached(
  current: MemReaderState | null | undefined,
): MemReaderState {
  return current ?? { attached: false };
}

export interface SidecarLine {
  ok?: boolean;
  err?: string;
  attached?: boolean;
  pid?: number | null;
  module?: string | null;
  assemblies?: number;
  assemblyCSharp?: boolean;
  scene?: number;
  rank?: {
    standard?: { league?: number | null; stars?: number | null; legend?: number | null };
    wild?: { league?: number | null; stars?: number | null; legend?: number | null };
  };
  bgRating?: number;
  arenaChoices?: unknown;
  arenaDraft?: { choices?: unknown };
}

/** 解析侧车 stdout 的一行 JSON（纯函数，便于单测） */
export function parseSidecarLine(line: string): SidecarLine | null {
  const t = String(line ?? '').trim();
  if (!t || t[0] !== '{') return null;
  try {
    const j = JSON.parse(t) as SidecarLine;
    if (j && typeof j === 'object') return j;
  } catch {
    /* 非 JSON 行忽略 */
  }
  return null;
}

function formatRank(rank: SidecarLine['rank']): string | undefined {
  if (!rank) return undefined;
  const parts: string[] = [];
  const fmt = (label: string, m?: { league?: number | null; stars?: number | null; legend?: number | null }) => {
    if (!m) return;
    if (m.legend != null && m.legend > 0) {
      parts.push(`${label}传奇#${m.legend}`);
    } else if (m.league != null || m.stars != null) {
      parts.push(`${label}段${m.league ?? '?'}★${m.stars ?? '?'}`);
    }
  };
  fmt('标准', rank.standard);
  fmt('狂野', rank.wild);
  return parts.length ? parts.join(' / ') : undefined;
}

/** 将侧车行转为 AppState.hs.memReader */
export function lineToMemState(line: SidecarLine): MemReaderState {
  if (line.ok === false) {
    return { attached: false, error: line.err || 'sidecar error' };
  }
  const st: MemReaderState = { attached: !!line.attached };
  if (typeof line.scene === 'number') st.scene = line.scene;
  const rank = formatRank(line.rank);
  if (rank) st.rank = rank;
  if (typeof line.bgRating === 'number') st.bgRating = line.bgRating;
  const choices = parseArenaDraftChoices(line.arenaDraft?.choices ?? line.arenaChoices);
  if (choices) st.arenaChoices = choices;
  return st;
}

/**
 * 受信根目录，仅限应用自身安装位置：
 *  - process.resourcesPath（打包后 extraResources 的落点，真实磁盘路径可 spawn）；
 *  - 编译产物推导的包根 dist/main/../..（开发环境即项目根，等价 app.getAppPath()）。
 * 明确不含 process.cwd()：工作目录可被启动方式（快捷方式/命令行）任意指定，
 * 从那里解析可执行文件或脚本等于把执行权交给不受信目录。
 * 同时剔除 .asar 虚拟路径——其中的 exe/ps1 无法被 spawn/powershell 使用。
 */
function trustedRoots(): string[] {
  const roots: string[] = [];
  const res = (process as NodeJS.Process & { resourcesPath?: string }).resourcesPath;
  if (typeof res === 'string' && res) roots.push(res);
  roots.push(path.resolve(__dirname, '..', '..'));
  return [...new Set(roots)].filter((r) => !/\.asar([\\/]|$)/i.test(r));
}

function sidecarDirs(): string[] {
  return trustedRoots().flatMap((root) => [
    path.join(root, 'sidecar'),
    path.join(root, 'build', 'sidecar-dev'),
    path.join(root, 'build', 'sidecar-dist'),
  ]);
}

/** 读取不可变 sidecar 发布指针；仅接受当前目录内的安全文件名。 */
export function resolveSidecarManifest(dir: string): string | null {
  try {
    const manifest = path.join(dir, 'current.json');
    if (fs.statSync(manifest).size > 4096) return null;
    const raw = JSON.parse(fs.readFileSync(manifest, 'utf8')) as {
      file?: unknown;
      binaryHash?: unknown;
    };
    if (
      typeof raw.file !== 'string' ||
      typeof raw.binaryHash !== 'string' ||
      !/^[a-f0-9]{64}$/i.test(raw.binaryHash) ||
      path.basename(raw.file) !== raw.file ||
      !/^HmReader\.[a-f0-9]{16}\.exe$/i.test(raw.file) ||
      raw.file.slice('HmReader.'.length, 'HmReader.'.length + 16).toLowerCase() !==
        raw.binaryHash.slice(0, 16).toLowerCase()
    ) {
      return null;
    }
    const candidate = path.resolve(dir, raw.file);
    if (path.dirname(candidate) !== path.resolve(dir)) return null;
    const stat = fs.statSync(candidate);
    if (!stat.isFile() || stat.size <= 0 || stat.size > 64 * 1024 * 1024) return null;
    const actualHash = createHash('sha256').update(fs.readFileSync(candidate)).digest('hex');
    return actualHash.toLowerCase() === raw.binaryHash.toLowerCase() ? candidate : null;
  } catch {
    return null;
  }
}

function candidatesExe(): string[] {
  return sidecarDirs().flatMap((dir) => {
    const current = resolveSidecarManifest(dir);
    return current ? [current] : [];
  });
}

function findExe(): string | null {
  for (const p of candidatesExe()) {
    if (fs.existsSync(p)) return p;
  }
  return null;
}

/** 仅在受信根目录中查找随包构建脚本；找不到即放弃（绝不回落 cwd） */
function findBuildScript(): string | null {
  for (const r of trustedRoots()) {
    const p = path.join(r, 'scripts', 'build-sidecar.ps1');
    if (fs.existsSync(p)) return p;
  }
  return null;
}

/**
 * 尝试编译侧车；失败返回 false（静默降级）。测试可不依赖 csc。
 * 只执行受信目录里的随包脚本，杜绝「cwd 放同名脚本诱导 Bypass 执行」的劫持。
 */
export function tryBuildSidecar(): boolean {
  const script = findBuildScript();
  if (!script) return false;
  try {
    const r = spawnSync(
      powershellExePath(process.env.SystemRoot),
      ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'RemoteSigned', '-File', script],
      { windowsHide: true, timeout: 60_000, encoding: 'utf8' },
    );
    return r.status === 0 && !!findExe();
  } catch {
    return false;
  }
}

export type MemReaderListener = () => void;

/** 无换行 stdout 上限，防止异常输出撑爆内存 */
export const MAX_STDOUT_BUF = 256 * 1024;
const DEFAULT_STABLE_MS = 60_000;

/**
 * 管理侧车生命周期：启用 spawn、解析 JSON、崩溃重启（30s，最多 5 次）、停用 kill。
 * spawnCommand 可注入（测试用假脚本）。
 */
export class MemoryReaderService {
  private enabled = false;
  private child: ChildProcessWithoutNullStreams | null = null;
  private buf = '';
  private restartCount = 0;
  private restartTimer: ReturnType<typeof setTimeout> | null = null;
  private intentionalStop = false;
  private state: MemReaderState = { attached: false };
  private spawnCommand: string | null;
  private spawnArgs: string[];
  private restartDelayMs: number;
  private allowBuildSidecar: boolean;
  private findExecutable: () => string | null;
  private buildSidecar: () => boolean;
  /** 进程存活超过此时长后才把重启计数清零，避免「打一行就崩」绕过上限 */
  private stableMs: number;
  private childStartedAt = 0;
  onChange: MemReaderListener | null = null;

  constructor(opts?: {
    spawnCommand?: string;
    spawnArgs?: string[];
    restartDelayMs?: number;
    stableMs?: number;
    /** 仅开发环境允许现场编译；打包版缺失 exe 必须立即降级。 */
    allowBuildSidecar?: boolean;
    findExecutable?: () => string | null;
    buildSidecar?: () => boolean;
  }) {
    this.spawnCommand = opts?.spawnCommand ?? null;
    this.spawnArgs = opts?.spawnArgs ?? [];
    this.restartDelayMs = opts?.restartDelayMs ?? 30_000;
    this.stableMs = opts?.stableMs ?? DEFAULT_STABLE_MS;
    this.allowBuildSidecar = opts?.allowBuildSidecar ?? true;
    this.findExecutable = opts?.findExecutable ?? findExe;
    this.buildSidecar = opts?.buildSidecar ?? tryBuildSidecar;
  }

  get current(): MemReaderState {
    return this.state;
  }

  /** 按设置启用/禁用 */
  setEnabled(enabled: boolean): void {
    this.enabled = !!enabled;
    if (!this.enabled) {
      this.stop();
      this.state = { attached: false };
      this.restartCount = 0;
      this.emit();
      return;
    }
    this.restartCount = 0;
    this.start();
  }

  stop(): void {
    this.intentionalStop = true;
    if (this.restartTimer) {
      clearTimeout(this.restartTimer);
      this.restartTimer = null;
    }
    this.killChild();
    this.buf = '';
    // 不在此处清 intentionalStop：exit 是异步的，过早复位会在仍 enabled 时误重启
  }

  private emit(): void {
    try {
      this.onChange?.();
    } catch {
      /* ignore */
    }
  }

  private killChild(): void {
    if (!this.child) return;
    const c = this.child;
    this.child = null;
    try {
      c.stdout.removeAllListeners();
      c.stdout.on('error', () => undefined);
    } catch {
      /* ignore */
    }
    try {
      c.stderr.removeAllListeners();
      c.stderr.on('error', () => undefined);
    } catch {
      /* ignore */
    }
    try {
      // 摘除业务监听后必须保留 error 兜底：spawn 的 ENOENT 等错误是异步到达的，
      // 无监听会升级为 uncaughtException 崩掉主进程
      c.removeAllListeners();
      c.on('error', () => undefined);
    } catch {
      /* ignore */
    }
    try {
      c.stdin.on('error', () => undefined);
      c.stdin.write('exit\n');
    } catch {
      /* ignore */
    }
    try {
      c.kill('SIGTERM');
    } catch {
      /* ignore */
    }
    // Windows 上再兜底杀进程树，避免测试/主进程被孤儿侧车拖住
    if (process.platform === 'win32' && c.pid) {
      try {
        spawnSync(windowsSystem32Path(process.env.SystemRoot, 'taskkill.exe'), ['/pid', String(c.pid), '/f', '/t'], {
          windowsHide: true,
          timeout: 3000,
        });
      } catch {
        /* ignore */
      }
    }
  }

  private resolveSpawn(): { cmd: string; args: string[] } | null {
    if (this.spawnCommand) return { cmd: this.spawnCommand, args: this.spawnArgs };
    let exe = this.findExecutable();
    if (!exe) {
      if (!this.allowBuildSidecar) {
        this.state = { attached: false, error: 'sidecar missing' };
        this.emit();
        return null;
      }
      if (!this.buildSidecar()) {
        this.state = { attached: false, error: 'sidecar build failed' };
        this.emit();
        return null;
      }
      exe = this.findExecutable();
    }
    if (!exe) {
      this.state = { attached: false, error: 'sidecar missing' };
      this.emit();
      return null;
    }
    return { cmd: exe, args: [] };
  }

  private start(): void {
    if (!this.enabled) return;
    this.intentionalStop = false;
    this.killChild();
    const spec = this.resolveSpawn();
    if (!spec) return;

    try {
      const child = spawn(spec.cmd, spec.args, {
        stdio: ['pipe', 'pipe', 'pipe'],
        windowsHide: true,
      });
      this.child = child;
      this.buf = '';
      this.childStartedAt = Date.now();

      child.stdout.setEncoding('utf8');
      child.stdout.on('data', (chunk: string) => {
        if (this.child !== child) return;
        this.onStdout(chunk);
      });
      child.stderr.on('data', () => undefined);
      // 向已死进程写 stdin（如 killChild 的 exit 指令）会异步触发 EPIPE，必须有监听
      child.stdin.on('error', () => undefined);
      child.on('error', (err) => {
        if (this.child !== child) return;
        this.state = { attached: false, error: String(err?.message || err) };
        this.emit();
        this.scheduleRestart();
      });
      child.on('exit', () => {
        if (this.child !== child) return;
        this.child = null;
        if (!this.intentionalStop && this.enabled) {
          this.state = { attached: false };
          this.emit();
          this.scheduleRestart();
        }
      });
    } catch (err) {
      this.state = { attached: false, error: String((err as Error)?.message || err) };
      this.emit();
      this.scheduleRestart();
    }
  }

  private onStdout(chunk: string): void {
    this.buf += chunk;
    let idx: number;
    while ((idx = this.buf.indexOf('\n')) >= 0) {
      const line = this.buf.slice(0, idx);
      this.buf = this.buf.slice(idx + 1);
      if (line.length > MAX_STDOUT_BUF) continue;
      const parsed = parseSidecarLine(line);
      if (!parsed) continue;
      this.state = lineToMemState(parsed);
      // 仅在进程已稳定运行后清零，防止「输出一行立刻退出」无限重启
      if (parsed.ok !== false && Date.now() - this.childStartedAt >= this.stableMs) {
        this.restartCount = 0;
      }
      this.emit();
    }
    if (this.buf.length > MAX_STDOUT_BUF) this.buf = '';
  }

  private scheduleRestart(): void {
    if (!this.enabled || this.intentionalStop) return;
    if (this.restartCount >= 5) {
      this.state = {
        ...this.state,
        attached: false,
        error: this.state.error || 'sidecar abandoned after 5 restarts',
      };
      this.emit();
      return;
    }
    if (this.restartTimer) return;
    this.restartCount += 1;
    this.restartTimer = setTimeout(() => {
      this.restartTimer = null;
      if (this.enabled && !this.intentionalStop) this.start();
    }, this.restartDelayMs);
    this.restartTimer.unref?.();
  }
}
