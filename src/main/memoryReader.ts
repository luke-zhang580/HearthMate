/**
 * 实验性只读内存侧车管理器（unityspy 风格）。
 * 默认关闭；启用后 spawn sidecar/HmReader.exe，解析 stdout JSON 行。
 * 不注入、不修改游戏；编译失败静默降级。
 */
import { spawn, spawnSync, type ChildProcessWithoutNullStreams } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';

export interface MemReaderState {
  attached: boolean;
  scene?: number;
  rank?: string;
  bgRating?: number;
  /** 侧车不可用 / 编译失败 / 放弃重启时供状态页展示 */
  error?: string;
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
  return st;
}

function candidatesExe(): string[] {
  const roots = [path.resolve(__dirname, '..', '..'), process.cwd()];
  return [...new Set(roots.map((r) => path.join(r, 'sidecar', 'HmReader.exe')))];
}

function findExe(): string | null {
  for (const p of candidatesExe()) {
    if (fs.existsSync(p)) return p;
  }
  return null;
}

function findBuildScript(): string | null {
  const roots = [path.resolve(__dirname, '..', '..'), process.cwd()];
  for (const r of roots) {
    const p = path.join(r, 'scripts', 'build-sidecar.ps1');
    if (fs.existsSync(p)) return p;
  }
  return null;
}

/** 尝试编译侧车；失败返回 false（静默降级）。测试可不依赖 csc。 */
export function tryBuildSidecar(): boolean {
  const script = findBuildScript();
  if (!script) return false;
  try {
    const r = spawnSync(
      'powershell.exe',
      ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script],
      { windowsHide: true, timeout: 60_000, encoding: 'utf8' },
    );
    return r.status === 0 && !!findExe();
  } catch {
    return false;
  }
}

export type MemReaderListener = () => void;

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
  onChange: MemReaderListener | null = null;

  constructor(opts?: { spawnCommand?: string; spawnArgs?: string[]; restartDelayMs?: number }) {
    this.spawnCommand = opts?.spawnCommand ?? null;
    this.spawnArgs = opts?.spawnArgs ?? [];
    this.restartDelayMs = opts?.restartDelayMs ?? 30_000;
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
    this.intentionalStop = false;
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
        spawnSync('taskkill', ['/pid', String(c.pid), '/f', '/t'], { windowsHide: true, timeout: 3000 });
      } catch {
        /* ignore */
      }
    }
  }

  private resolveSpawn(): { cmd: string; args: string[] } | null {
    if (this.spawnCommand) return { cmd: this.spawnCommand, args: this.spawnArgs };
    let exe = findExe();
    if (!exe) {
      if (!tryBuildSidecar()) {
        this.state = { attached: false, error: 'sidecar build failed' };
        this.emit();
        return null;
      }
      exe = findExe();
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

      child.stdout.setEncoding('utf8');
      child.stdout.on('data', (chunk: string) => this.onStdout(chunk));
      child.stderr.on('data', () => undefined);
      child.on('error', (err) => {
        this.state = { attached: false, error: String(err?.message || err) };
        this.emit();
        this.scheduleRestart();
      });
      child.on('exit', () => {
        this.child = null;
        if (!this.intentionalStop && this.enabled) this.scheduleRestart();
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
      const parsed = parseSidecarLine(line);
      if (!parsed) continue;
      this.state = lineToMemState(parsed);
      if (parsed.ok !== false) this.restartCount = 0;
      this.emit();
    }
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
      if (this.enabled) this.start();
    }, this.restartDelayMs);
  }
}
