import * as fs from 'node:fs';
import * as path from 'node:path';
import type { MatchRecord } from './types';

const MAX_RECORDS = 5000;

export class MatchStore {
  private records: MatchRecord[] = [];

  constructor(private file: string) {
    try {
      if (fs.existsSync(file)) {
        this.records = JSON.parse(fs.readFileSync(file, 'utf8'));
      }
    } catch {
      this.records = [];
    }
  }

  list(): MatchRecord[] {
    return this.records;
  }

  append(rec: MatchRecord): void {
    this.records.push(rec);
    if (this.records.length > MAX_RECORDS) {
      this.records = this.records.slice(-MAX_RECORDS);
    }
    this.persist();
  }

  /** 按 ts 精确定位并更新笔记；成功返回 true */
  setNote(ts: number, note: string): boolean {
    const rec = this.records.find((r) => r.ts === ts);
    if (!rec) return false;
    rec.note = note;
    this.persist();
    return true;
  }

  private persist(): void {
    fs.mkdirSync(path.dirname(this.file), { recursive: true });
    fs.writeFileSync(this.file, JSON.stringify(this.records, null, 1));
  }
}
