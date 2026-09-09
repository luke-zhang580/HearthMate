/**
 * 战绩落库失败的受控重试（T-02 / T-04）：
 * - 可重试（磁盘瞬时 / WAL 失败）与永久失败（记录本身非法）分开；
 * - 队列限长、重试限次（跨启动累计）；
 * - 进程退出前 spill 到 userData/pending-matches.json，启动时重投；
 * - 去重用 matchRecordKey（sourceKey 优先），不再全量 JSON.stringify。
 */
import * as fs from 'node:fs';
import { readJsonObjectSafe, writeJsonAtomic } from './fsSafe';
import { matchRecordKey } from './stats';
import type { MatchRecord } from './types';

export const PENDING_MATCHES_FILE = 'pending-matches.json';
/** 重试队列上限：超出时最旧的一条转入 failed（overflow），不再无限增长。 */
export const MAX_PENDING_MATCH_WRITES = 200;
/** 单条记录跨启动累计重试上限：超过即判永久失败。 */
export const MAX_MATCH_WRITE_ATTEMPTS = 40;
/** failed 列表只保留最近 N 条供状态页计数与人工排查。 */
export const MAX_FAILED_MATCH_WRITES = 50;

export interface PendingMatchWrite {
  record: MatchRecord;
  context: { catchup: boolean };
  /** 已尝试落库次数（含上次进程内的）；spill 时随记录一起持久化 */
  attempts: number;
}

export type FailedMatchReason = 'invalid' | 'exhausted' | 'overflow';

export interface FailedMatchWrite {
  record: MatchRecord;
  reason: FailedMatchReason;
  at: number;
}

export interface PendingMatchFile {
  v: 1;
  pending: PendingMatchWrite[];
  failed: FailedMatchWrite[];
}

export type MatchDeliverOutcome = 'ok' | 'retry' | 'permanent';

/**
 * MatchStore.appendUnique 对非法记录 throw Error('invalid match record')：重试无意义。
 * 其它异常（ENOSPC / EPERM / WAL 写失败）视为可重试。
 */
export function isPermanentMatchWriteError(err: unknown): boolean {
  if (!(err instanceof Error)) return false;
  if (err.name === 'InvalidMatchRecordError') return true;
  return /invalid match record/i.test(err.message);
}

export function pendingMatchKey(record: MatchRecord): string {
  return matchRecordKey(record);
}

export function classifyMatchWriteFailure(
  err: unknown,
  attemptsSoFar: number,
  maxAttempts = MAX_MATCH_WRITE_ATTEMPTS,
): { outcome: MatchDeliverOutcome; reason?: FailedMatchReason } {
  if (isPermanentMatchWriteError(err)) return { outcome: 'permanent', reason: 'invalid' };
  if (attemptsSoFar + 1 >= maxAttempts) return { outcome: 'permanent', reason: 'exhausted' };
  return { outcome: 'retry' };
}

function isRecordLike(v: unknown): v is MatchRecord {
  return !!v && typeof v === 'object' && typeof (v as { ts?: unknown }).ts === 'number';
}

function sanitizePending(raw: unknown): PendingMatchWrite | null {
  if (!raw || typeof raw !== 'object') return null;
  const item = raw as { record?: unknown; context?: unknown; attempts?: unknown };
  if (!isRecordLike(item.record)) return null;
  const catchup = !!(item.context as { catchup?: unknown } | undefined)?.catchup;
  const attempts =
    typeof item.attempts === 'number' && Number.isFinite(item.attempts)
      ? Math.max(0, Math.floor(item.attempts))
      : 0;
  return { record: item.record, context: { catchup }, attempts };
}

function sanitizeFailed(raw: unknown): FailedMatchWrite | null {
  if (!raw || typeof raw !== 'object') return null;
  const item = raw as { record?: unknown; reason?: unknown; at?: unknown };
  if (!isRecordLike(item.record)) return null;
  const reason: FailedMatchReason =
    item.reason === 'invalid' || item.reason === 'exhausted' || item.reason === 'overflow'
      ? item.reason
      : 'invalid';
  const at = typeof item.at === 'number' && Number.isFinite(item.at) ? item.at : 0;
  return { record: item.record, reason, at };
}

/** spill 文件读写；读失败 / 写失败都以 error 字符串返回而不抛。 */
export class PendingMatchSpill {
  constructor(readonly file: string) {}

  read(): { pending: PendingMatchWrite[]; failed: FailedMatchWrite[]; error?: string } {
    let error: string | undefined;
    const existed = fs.existsSync(this.file);
    const raw = readJsonObjectSafe<Partial<PendingMatchFile>>(this.file, {}, (err) => {
      error = errorMessage(err);
    });
    // 根形状损坏时 readJsonObjectSafe 已把原文件改名 .corrupt-*；这里透出而不静默。
    if (existed && !error && !Array.isArray(raw.pending) && !Array.isArray(raw.failed)) {
      error = 'corrupt spill file (backed up as .corrupt-*)';
    }
    const pending = Array.isArray(raw.pending)
      ? raw.pending.map(sanitizePending).filter((x): x is PendingMatchWrite => !!x)
      : [];
    const failed = Array.isArray(raw.failed)
      ? raw.failed.map(sanitizeFailed).filter((x): x is FailedMatchWrite => !!x)
      : [];
    return error ? { pending, failed, error } : { pending, failed };
  }

  /** 全空时删除文件；返回错误信息（成功 undefined）。 */
  write(
    pending: readonly PendingMatchWrite[],
    failed: readonly FailedMatchWrite[],
  ): string | undefined {
    try {
      if (pending.length === 0 && failed.length === 0) {
        if (fs.existsSync(this.file)) fs.unlinkSync(this.file);
        return undefined;
      }
      const body: PendingMatchFile = {
        v: 1,
        pending: [...pending],
        failed: failed.slice(-MAX_FAILED_MATCH_WRITES),
      };
      writeJsonAtomic(this.file, body);
      return undefined;
    } catch (err) {
      return errorMessage(err);
    }
  }
}

function errorMessage(err: unknown): string {
  if (err instanceof Error) return err.message.slice(0, 200);
  return String(err).slice(0, 200);
}
