import * as fs from 'node:fs';
import * as path from 'node:path';
import type { MatchRecord } from './types';

const MAX_RECORDS = 5000;

const CSV_HEADERS = [
  'time',
  'gameType',
  'formatType',
  'myClass',
  'oppClass',
  'oppName',
  'result',
  'turns',
  'durationSec',
  'deckName',
  'deckCode',
] as const;

/** CSV 字段转义：含逗号/引号/换行时用双引号包裹，引号翻倍 */
function csvEscape(v: string): string {
  if (/[",\r\n]/.test(v)) return `"${v.replace(/"/g, '""')}"`;
  return v;
}

/** 将战绩导出为 UTF-8 CSV（带 BOM），便于 Excel 打开 */
export function matchesToCsv(records: MatchRecord[]): string {
  const lines: string[] = [CSV_HEADERS.join(',')];
  for (const m of records) {
    const row = [
      new Date(m.ts).toISOString(),
      m.gameType ?? '',
      m.formatType ?? '',
      m.myClass ?? '',
      m.oppClass ?? '',
      m.oppName ?? '',
      m.result ?? '',
      String(m.turns ?? ''),
      String(m.durationSec ?? ''),
      m.deckName ?? '',
      m.deckCode ?? '',
    ].map((c) => csvEscape(String(c)));
    lines.push(row.join(','));
  }
  return `\ufeff${lines.join('\n')}\n`;
}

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
