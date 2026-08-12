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
    fs.mkdirSync(path.dirname(this.file), { recursive: true });
    fs.writeFileSync(this.file, JSON.stringify(this.records, null, 1));
  }
}
