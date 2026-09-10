/**
 * 战绩落库失败的受控重试（T-02 / T-04）：
 * - 可重试（磁盘瞬时 / WAL 失败）与永久失败（记录本身非法）分开；
 * - 队列限长、重试限次（跨启动累计）；
 * - 进程退出前 spill 到 userData/pending-matches.json，启动时重投；
 * - 去重用 matchRecordKey（sourceKey 优先），不再全量 JSON.stringify。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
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
/**
 * 读盘未得到「磁盘内容已被安全保留」的结论后，write() 拒写的可判别错误串
 *（与 SettingsStore.SETTINGS_LOAD_FAILED / DeckLibrary.DECK_LIBRARY_LOAD_FAILED 同口径）。
 */
export const PENDING_SPILL_LOAD_FAILED =
  'pending-spill-load-failed; refusing to overwrite pending-matches.json';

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

/**
 * spill 文件读写；读失败 / 写失败都以 error 字符串返回而不抛。
 *
 * P1-1 不变量：read() 没能确认「磁盘内容已被安全保留」时置 loadFailed，此后 write()
 * 一律拒绝——既不覆盖也不删除。spill 里的记录是**已经落库失败**的战绩，磁盘上没有第二份
 * 副本；启动瞬间的一次 I/O 故障（杀软独占 / 网络盘抖动）会让两个内存队列都是空的，
 * 若照常回写就等于用空队列抹掉它们（与 SettingsStore.loadFailed / DeckLibrary.assertWritable 同口径）。
 * 「全空即删」也不再是 write() 的隐式副作用：空队列写成 {v:1,pending:[],failed:[]}。
 */
export class PendingMatchSpill {
  /** 读盘未确认磁盘内容安全（I/O 故障 / 损坏但未备份 / 内容不可识别）：本实例此后拒写。 */
  private loadFailed = false;

  constructor(readonly file: string) {}

  /** 本实例是否已进入拒写模式（状态页 / 测试用） */
  get writeBlocked(): boolean {
    return this.loadFailed;
  }

  read(): { pending: PendingMatchWrite[]; failed: FailedMatchWrite[]; error?: string } {
    let error: string | undefined;
    const existed = fs.existsSync(this.file);
    const raw = readJsonObjectSafe<Partial<PendingMatchFile>>(
      this.file,
      {},
      (err) => {
        // I/O 故障不等于内容损坏：fsSafe 刻意保留了原文件，这里必须一起把写盘闸门关上。
        this.loadFailed = true;
        error = errorMessage(err);
      },
      {
        onCorrupt: (info) => {
          // 备份成功（原文件已改名 .corrupt-*）才允许后续覆盖；备份失败则原坏档还在原地。
          if (!info.backup) this.loadFailed = true;
          error = info.backup
            ? `corrupt spill file (backed up as ${path.basename(info.backup)})`
            : 'corrupt spill file (backup failed; refusing to overwrite)';
        },
      },
    );
    // 根是合法对象但两个队列都不在：内容无法识别且没被备份过，同样不得覆盖。
    if (existed && !error && !Array.isArray(raw.pending) && !Array.isArray(raw.failed)) {
      this.loadFailed = true;
      error = 'unrecognized spill file (refusing to overwrite)';
    }
    const pending = Array.isArray(raw.pending)
      ? raw.pending.map(sanitizePending).filter((x): x is PendingMatchWrite => !!x)
      : [];
    const failed = Array.isArray(raw.failed)
      ? raw.failed.map(sanitizeFailed).filter((x): x is FailedMatchWrite => !!x)
      : [];
    return error ? { pending, failed, error } : { pending, failed };
  }

  /** 写入队列（空队列写成空的 v1 文件，不再隐式删档）；返回错误信息（成功 undefined）。 */
  write(
    pending: readonly PendingMatchWrite[],
    failed: readonly FailedMatchWrite[],
  ): string | undefined {
    if (this.loadFailed) return PENDING_SPILL_LOAD_FAILED;
    try {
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
