import * as fs from 'node:fs';
import * as path from 'node:path';
import { EventEmitter } from 'node:events';

/**
 * 监控炉石日志目录：
 * - 客户端每次启动会新建 Logs\Hearthstone_YYYY_MM_DD_HH_MM_SS\ 目录
 * - 我们跟踪最新目录下的 Power.log / Decks.log / LoadingScreen.log / Arena.log 增量内容
 * - 新会话开始时对已有内容做一次"追赶"解析（catchup=true）
 */

const POLL_MS = 400;
const CREATE_GAME_MARK = 'GameState.DebugPrintPower() - CREATE_GAME';

class Tail {
  private offset = 0;
  private remainder: Buffer = Buffer.alloc(0);

  constructor(public file: string) {}

  /** 返回新增的完整行 */
  readNew(): string[] {
    let size = 0;
    try {
      size = fs.statSync(this.file).size;
    } catch {
      return [];
    }
    if (size < this.offset) {
      // 文件被截断，从头开始
      this.offset = 0;
      this.remainder = Buffer.alloc(0);
    }
    if (size === this.offset) return [];

    const fd = fs.openSync(this.file, 'r');
    try {
      const len = size - this.offset;
      const buf = Buffer.alloc(len);
      fs.readSync(fd, buf, 0, len, this.offset);
      this.offset = size;
      let data = Buffer.concat([this.remainder, buf]);
      const lastNl = data.lastIndexOf(0x0a);
      if (lastNl < 0) {
        this.remainder = data;
        return [];
      }
      this.remainder = data.subarray(lastNl + 1);
      data = data.subarray(0, lastNl);
      return data
        .toString('utf8')
        .split('\n')
        .map((l) => (l.endsWith('\r') ? l.slice(0, -1) : l))
        .filter((l) => l.length > 0);
    } finally {
      fs.closeSync(fd);
    }
  }

  seekEnd(): void {
    try {
      this.offset = fs.statSync(this.file).size;
    } catch {
      this.offset = 0;
    }
    this.remainder = Buffer.alloc(0);
  }
}

export interface SessionFiles {
  power: string;
  decks: string;
  loading: string;
  arena: string;
}

export class LogWatcher extends EventEmitter {
  private timer: ReturnType<typeof setInterval> | null = null;
  private currentDir: string | null = null;
  private tails: Tail[] = [];
  logsDir?: string;

  constructor(private getHsDir: () => string) {
    super();
  }

  start(): void {
    if (this.timer) return;
    this.timer = setInterval(() => this.tick(), POLL_MS);
    this.tick();
  }

  stop(): void {
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
  }

  private latestSessionDir(logsRoot: string): string | null {
    let dirs: string[];
    try {
      dirs = fs
        .readdirSync(logsRoot)
        .filter((d) => d.startsWith('Hearthstone_'))
        .sort();
    } catch {
      return null;
    }
    if (dirs.length === 0) return null;
    return path.join(logsRoot, dirs[dirs.length - 1]);
  }

  private tick(): void {
    const hsDir = this.getHsDir();
    if (!hsDir) return;
    const logsRoot = path.join(hsDir, 'Logs');
    if (!fs.existsSync(logsRoot)) {
      if (this.logsDir !== undefined) {
        this.logsDir = undefined;
        this.emit('status');
      }
      return;
    }
    const latest = this.latestSessionDir(logsRoot);
    if (!latest) return;

    if (latest !== this.currentDir) {
      this.currentDir = latest;
      this.logsDir = latest;
      this.initSession(latest);
      return;
    }

    // 增量读取（顺序：decks -> loading -> arena -> power，保证卡组信息先于对局事件）
    const [powerTail, decksTail, loadingTail, arenaTail] = this.tails;
    const decksLines = decksTail.readNew();
    if (decksLines.length) this.emit('decks-lines', decksLines, false);
    const loadingLines = loadingTail.readNew();
    if (loadingLines.length) this.emit('loading-lines', loadingLines, false);
    const arenaLines = arenaTail.readNew();
    if (arenaLines.length) this.emit('arena-lines', arenaLines, false);
    const powerLines = powerTail.readNew();
    if (powerLines.length) this.emit('power-lines', powerLines, false);
  }

  /** 新会话：对已有内容做一次追赶解析，然后进入增量模式 */
  private initSession(dir: string): void {
    const powerFile = path.join(dir, 'Power.log');
    const decksFile = path.join(dir, 'Decks.log');
    const loadingFile = path.join(dir, 'LoadingScreen.log');
    const arenaFile = path.join(dir, 'Arena.log');
    this.tails = [new Tail(powerFile), new Tail(decksFile), new Tail(loadingFile), new Tail(arenaFile)];
    this.emit('session', dir);

    const readAll = (f: string): string => {
      try {
        return fs.readFileSync(f, 'utf8');
      } catch {
        return '';
      }
    };

    const decksAll = readAll(decksFile);
    if (decksAll) this.emit('decks-lines', decksAll.split(/\r?\n/).filter(Boolean), true);

    const loadingAll = readAll(loadingFile);
    if (loadingAll) this.emit('loading-lines', loadingAll.split(/\r?\n/).filter(Boolean), true);

    const arenaAll = readAll(arenaFile);
    if (arenaAll) this.emit('arena-lines', arenaAll.split(/\r?\n/).filter(Boolean), true);

    // Power.log 可能非常大：只从最后一局 CREATE_GAME 开始追赶
    const powerAll = readAll(powerFile);
    if (powerAll) {
      const idx = powerAll.lastIndexOf(CREATE_GAME_MARK);
      if (idx >= 0) {
        const lineStart = powerAll.lastIndexOf('\n', idx) + 1;
        const slice = powerAll.slice(lineStart);
        this.emit('power-lines', slice.split(/\r?\n/).filter(Boolean), true);
      }
    }

    for (const t of this.tails) t.seekEnd();
    this.emit('status');
  }
}
