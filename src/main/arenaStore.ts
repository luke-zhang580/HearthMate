import * as fs from 'node:fs';
import * as path from 'node:path';

export interface ArenaPick {
  cardId: string;
  name: string;
}

export interface ArenaRun {
  id: string;
  startTs: number;
  heroCardId?: string;
  picks: ArenaPick[];
  /** 权威牌集快照（来自最近一次 OnChoicesAndContents 完整重放；重抽后整体替换） */
  deck?: { cardId: string; count: number }[];
  done?: boolean;
}

function newId(): string {
  return Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
}

/** 竞技场轮抽记录（arena.json） */
export class ArenaStore {
  private runs: ArenaRun[] = [];
  /** OnChoicesAndContents 快照暂存；非空时在下一次访问/变更前整体替换 run.deck */
  private staging: string[] | null = null;

  constructor(private file: string) {
    try {
      if (fs.existsSync(file)) {
        const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
        this.runs = Array.isArray(raw?.runs) ? raw.runs : Array.isArray(raw) ? raw : [];
      }
    } catch {
      this.runs = [];
    }
  }

  list(): ArenaRun[] {
    this.flushContains();
    return this.runs;
  }

  /** 当前未完成的 run（最后一个 done 不为 true 的） */
  current(): ArenaRun | undefined {
    for (let i = this.runs.length - 1; i >= 0; i--) {
      if (!this.runs[i].done) return this.runs[i];
    }
    return undefined;
  }

  /** 开始新一轮；若有未完成 run 先标 done */
  beginRun(): ArenaRun {
    this.flushContains();
    const cur = this.current();
    if (cur) {
      cur.done = true;
    }
    const run: ArenaRun = {
      id: newId(),
      startTs: Date.now(),
      picks: [],
    };
    this.runs.push(run);
    this.persist();
    return run;
  }

  /** 当前 run 结束（IN_REWARDS / NO_ACTIVE_DRAFT） */
  markDone(): void {
    this.flushContains();
    const run = this.current();
    if (!run) return;
    run.done = true;
    this.persist();
  }

  setHero(heroCardId: string): void {
    this.flushContains();
    let run = this.current();
    if (!run) run = this.beginRun();
    if (run.heroCardId === heroCardId) return;
    run.heroCardId = heroCardId;
    this.persist();
  }

  addPick(cardId: string, name: string): void {
    this.flushContains();
    let run = this.current();
    if (!run) run = this.beginRun();
    run.picks.push({ cardId, name });
    this.persist();
  }

  /** 开始一批牌集快照（OnChoicesAndContents） */
  beginContains(): void {
    this.flushContains();
    this.staging = [];
  }

  /** 追加快照中的一张牌 */
  addContains(cardId: string): void {
    if (!this.staging) this.staging = [];
    if (cardId) this.staging.push(cardId);
  }

  /** 把暂存快照整体替换为当前 run 的权威牌集（重抽后自动覆盖旧牌集） */
  private flushContains(): void {
    if (!this.staging || this.staging.length === 0) {
      this.staging = null;
      return;
    }
    const ids = this.staging;
    this.staging = null;
    let run = this.current();
    if (!run) run = this.beginRun();
    const counts = new Map<string, number>();
    for (const id of ids) counts.set(id, (counts.get(id) ?? 0) + 1);
    run.deck = [...counts.entries()].map(([cardId, count]) => ({ cardId, count }));
    this.persist();
  }

  private persist(): void {
    fs.mkdirSync(path.dirname(this.file), { recursive: true });
    fs.writeFileSync(this.file, JSON.stringify({ runs: this.runs }, null, 1));
  }
}
