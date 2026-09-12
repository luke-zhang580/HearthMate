/**
 * 设置页写回事务：每键独立序号，失败只回退最新请求，乱序响应不得覆盖新值（N05）。
 */

type SettingWriteBook = {
  seq: Map<string, number>;
  pending: Map<string, unknown>;
  errors: Map<string, string>;
};

export function createSettingWriteBook(): SettingWriteBook {
  return { seq: new Map(), pending: new Map(), errors: new Map() };
}

export function beginSettingWrite(book: SettingWriteBook, key: string, value: unknown): number {
  const seq = (book.seq.get(key) ?? 0) + 1;
  book.seq.set(key, seq);
  book.pending.set(key, value);
  book.errors.delete(key);
  return seq;
}

type SettingWriteFinish = 'stale' | 'ok' | 'fail';

export function finishSettingWrite(
  book: SettingWriteBook,
  key: string,
  seq: number,
  ok: boolean,
  error?: string,
): SettingWriteFinish {
  if (book.seq.get(key) !== seq) return 'stale';
  book.pending.delete(key);
  if (!ok) {
    book.errors.set(key, error || 'write');
    return 'fail';
  }
  book.errors.delete(key);
  return 'ok';
}

export function settingWriteFingerprint(book: SettingWriteBook): string {
  return JSON.stringify({
    p: [...book.pending.entries()],
    e: [...book.errors.entries()],
  });
}
