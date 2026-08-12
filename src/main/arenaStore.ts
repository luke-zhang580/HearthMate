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
  done?: boolean;
}

function newId(): string {
  return Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
}

/** 竞技场轮抽记录（arena.json） */
export class ArenaStore {
  private runs: ArenaRun[] = [];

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

  setHero(heroCardId: string): void {
    let run = this.current();
    if (!run) run = this.beginRun();
    run.heroCardId = heroCardId;
    this.persist();
  }

  addPick(cardId: string, name: string): void {
    let run = this.current();
    if (!run) run = this.beginRun();
    run.picks.push({ cardId, name });
    this.persist();
  }

  /**
   * 将日志重放的 contains 牌集与当前 run picks 合并去重（保留已有顺序，追加缺失项）
   */
  syncContains(cardIds: string[]): void {
    let run = this.current();
    if (!run) run = this.beginRun();
    const have = new Set(run.picks.map((p) => p.cardId));
    for (const id of cardIds) {
      if (!id || have.has(id)) continue;
      have.add(id);
      run.picks.push({ cardId: id, name: '' });
    }
    this.persist();
  }

  private persist(): void {
    fs.mkdirSync(path.dirname(this.file), { recursive: true });
    fs.writeFileSync(this.file, JSON.stringify({ runs: this.runs }, null, 1));
  }
}
