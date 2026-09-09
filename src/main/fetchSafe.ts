/**
 * 统一网络入口（P2-20a）：可选超时 / User-Agent / 指数退避重试 + 响应体积硬上限。
 * 此前各模块口径不一（relatedData 有 UA+重试、cards/cloudStats/officialCards 裸 fetch），
 * 本模块收敛为单一策略入口；原有 readResponseBytesLimited / readJsonResponseLimited
 * 导出保持不变。
 */

import * as zlib from 'node:zlib';
import { promisify } from 'node:util';

/** 出站请求统一 UA 标识（对齐 relatedData 先例；公开数据源使用礼仪：可被上游识别与联系） */
export const HEARTHMATE_USER_AGENT = 'Mozilla/5.0 HearthMate';

/** 非 2xx 响应的结构化错误：消息保持 `HTTP <status>` 口径，status 供调用方分类。 */
export class HttpStatusError extends Error {
  constructor(readonly status: number) {
    super(`HTTP ${status}`);
    this.name = 'HttpStatusError';
  }
}

export interface FetchPolicy {
  /** 单次尝试的超时（每次重试独立计时）；缺省不限时 */
  timeoutMs?: number;
  /** 外部取消信号（D-08 / D-13）：中止当前尝试与重试等待，且不再重试 */
  signal?: AbortSignal;
  /**
   * 允许跟随重定向到的额外主机名（小写）。缺省只跟随同主机 https 重定向（D-13：
   * 此前 redirect:'follow' 不校验目标）；最多 MAX_REDIRECTS 跳。
   */
  redirectHosts?: readonly string[];
  /** 设置 User-Agent 请求头 */
  userAgent?: string;
  /** 额外请求头；与 userAgent 合并（显式 headers 优先） */
  headers?: Record<string, string>;
  /** 总尝试次数（1 = 不重试）；上限 10 */
  maxAttempts?: number;
  /** 重试指数退避基数：500ms、1s、2s…封顶 30s */
  retryBaseDelayMs?: number;
  /** 可注入 fetch（测试用）；缺省调用时解析全局 fetch */
  fetchFn?: (url: string, init?: RequestInit) => Promise<Response>;
}

const DEFAULT_RETRY_BASE_DELAY_MS = 500;
const MAX_RETRY_DELAY_MS = 30_000;
const MAX_ATTEMPTS_CAP = 10;
const MAX_REDIRECTS = 5;
const REDIRECT_STATUSES = new Set([301, 302, 303, 307, 308]);
/** 4xx 里仍值得重试的状态：408 超时、429 限流 */
const RETRYABLE_CLIENT_STATUSES = new Set([408, 429]);

function sanitizeAttempts(requested: number | undefined): number {
  if (requested === undefined || !Number.isFinite(requested) || requested < 1) return 1;
  return Math.min(MAX_ATTEMPTS_CAP, Math.floor(requested));
}

function sanitizeRetryDelay(requested: number | undefined): number {
  if (requested === undefined || !Number.isFinite(requested) || requested < 0) {
    return DEFAULT_RETRY_BASE_DELAY_MS;
  }
  return Math.min(MAX_RETRY_DELAY_MS, requested);
}

function abortError(): DOMException {
  return new DOMException('This operation was aborted', 'AbortError');
}

function throwIfAborted(signal?: AbortSignal): void {
  if (signal?.aborted) throw abortError();
}

/** 可被外部 signal 打断的等待（D-13：此前重试 sleep 不可中断） */
function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(abortError());
      return;
    }
    const onAbort = (): void => {
      clearTimeout(timer);
      reject(abortError());
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

function isAbortError(err: unknown): boolean {
  return err instanceof Error && err.name === 'AbortError';
}

/** 确定性失败不重试：4xx（除 408/429）、外部取消 */
function retryable(err: unknown, policy: FetchPolicy): boolean {
  if (policy.signal?.aborted) return false;
  if (err instanceof HttpStatusError) {
    return err.status < 400 || err.status >= 500 || RETRYABLE_CLIENT_STATUSES.has(err.status);
  }
  return true;
}

/** 重定向目标校验：https、同主机或白名单主机 */
function redirectTarget(from: string, location: string, policy: FetchPolicy): string {
  let target: URL;
  try {
    target = new URL(location, from);
  } catch {
    throw new Error(`invalid redirect target: ${location}`);
  }
  const origin = new URL(from);
  const allowed = new Set([origin.hostname.toLowerCase(), ...(policy.redirectHosts ?? [])]);
  if (target.protocol !== 'https:' || !allowed.has(target.hostname.toLowerCase())) {
    throw new Error(`redirect target rejected: ${target.hostname}`);
  }
  return target.toString();
}

/**
 * 单次尝试：超时定时器在返回后仍由调用方负责。
 * fetchWithPolicy 拿到头即 dispose（保持「体由外部消费」语义）；
 * fetchJsonLimited / fetchBytesLimited 必须读完体再 dispose，否则挂起的 body 不受超时约束。
 */
interface FetchAttempt {
  response: Response;
  signal: AbortSignal;
  dispose: () => void;
}

async function fetchAttempt(url: string, policy: FetchPolicy): Promise<FetchAttempt> {
  throwIfAborted(policy.signal);
  const headers: Record<string, string> = {
    ...(policy.userAgent ? { 'User-Agent': policy.userAgent } : {}),
    ...(policy.headers ?? {}),
  };
  const ac = new AbortController();
  const timer =
    policy.timeoutMs !== undefined && Number.isFinite(policy.timeoutMs)
      ? setTimeout(() => ac.abort(), policy.timeoutMs)
      : undefined;
  const onOuterAbort = (): void => ac.abort();
  policy.signal?.addEventListener('abort', onOuterAbort, { once: true });
  const dispose = (): void => {
    if (timer !== undefined) clearTimeout(timer);
    policy.signal?.removeEventListener('abort', onOuterAbort);
  };
  try {
    const doFetch = policy.fetchFn ?? fetch;
    let current = url;
    for (let hop = 0; ; hop++) {
      const res = await doFetch(current, {
        signal: ac.signal,
        redirect: 'manual',
        ...(Object.keys(headers).length > 0 ? { headers } : {}),
      });
      if (REDIRECT_STATUSES.has(res.status)) {
        void res.body?.cancel().catch(() => {});
        const location = res.headers?.get?.('location');
        if (!location || hop >= MAX_REDIRECTS) throw new HttpStatusError(res.status);
        current = redirectTarget(current, location, policy);
        continue;
      }
      if (!res.ok) {
        void res.body?.cancel().catch(() => {});
        throw new HttpStatusError(res.status);
      }
      return { response: res, signal: ac.signal, dispose };
    }
  } catch (err) {
    dispose();
    throw err;
  }
}

/** 把头已返回、体却永不推送的流从 await reader.read() 里拉出来 */
async function readStreamChunk(
  reader: ReadableStreamDefaultReader<Uint8Array>,
  signal?: AbortSignal,
): Promise<{ done: boolean; value?: Uint8Array }> {
  throwIfAborted(signal);
  if (!signal) return reader.read();
  return new Promise((resolve, reject) => {
    const onAbort = (): void => {
      void reader.cancel('aborted');
      reject(abortError());
    };
    signal.addEventListener('abort', onAbort, { once: true });
    reader.read().then(
      (result) => {
        signal.removeEventListener('abort', onAbort);
        resolve(result);
      },
      (err: unknown) => {
        signal.removeEventListener('abort', onAbort);
        reject(err);
      },
    );
  });
}

async function withRetry<T>(policy: FetchPolicy, run: () => Promise<T>): Promise<T> {
  const maxAttempts = sanitizeAttempts(policy.maxAttempts);
  const baseDelay = sanitizeRetryDelay(policy.retryBaseDelayMs);
  let lastErr: unknown;
  for (let attempt = 1; attempt <= maxAttempts; attempt++) {
    try {
      return await run();
    } catch (e) {
      lastErr = e;
      if (attempt >= maxAttempts || !retryable(e, policy)) break;
      if (isAbortError(e) && policy.signal?.aborted) break;
      await sleep(Math.min(MAX_RETRY_DELAY_MS, baseDelay * 2 ** (attempt - 1)), policy.signal);
    }
  }
  throw lastErr;
}

/**
 * 按策略 fetch：网络错误 / 超时 / 非 2xx 均计一次失败并按策略重试；
 * 耗尽后抛最后一次错误。成功返回 ok 的 Response（响应体由调用方消费）。
 */
export async function fetchWithPolicy(url: string, policy: FetchPolicy = {}): Promise<Response> {
  return withRetry(policy, async () => {
    const attempt = await fetchAttempt(url, policy);
    // 体由调用方消费：清掉定时器，避免头返回后误杀外部慢读。读体请换 fetchJsonLimited / fetchBytesLimited。
    attempt.dispose();
    return attempt.response;
  });
}

/**
 * 按策略拉取 JSON（含体积硬上限）：单次尝试覆盖 fetch + 限量读取 + JSON.parse 全链路，
 * 中途断流 / 截断解析失败也会触发重试（解析后的 schema 校验属确定性失败，由调用方自理，不在重试范围）。
 */
export async function fetchJsonLimited(
  url: string,
  opts: FetchPolicy & { maxBytes: number },
): Promise<unknown> {
  return withRetry(opts, async () => {
    const attempt = await fetchAttempt(url, opts);
    try {
      return await readJsonResponseLimited(attempt.response, opts.maxBytes, attempt.signal);
    } finally {
      attempt.dispose();
    }
  });
}

/**
 * 按策略拉取原始字节（含体积硬上限）：超时罩住 fetch + 读体。
 * 给需要 gunzip 等二次解码的调用方（cloudStats），避免走「头返回即清超时」的 fetchWithPolicy。
 */
export async function fetchBytesLimited(
  url: string,
  opts: FetchPolicy & { maxBytes: number },
): Promise<Buffer> {
  return withRetry(opts, async () => {
    const attempt = await fetchAttempt(url, opts);
    try {
      return await readResponseBytesLimited(attempt.response, opts.maxBytes, attempt.signal);
    } finally {
      attempt.dispose();
    }
  });
}

/** 读取 fetch 响应并在流式阶段执行硬上限；避免无 Content-Length 响应耗尽内存。 */
export async function readResponseBytesLimited(
  response: Response,
  maxBytes: number,
  signal?: AbortSignal,
): Promise<Buffer> {
  throwIfAborted(signal);
  const declared = Number(response.headers?.get?.('content-length'));
  if (Number.isFinite(declared) && declared > maxBytes) {
    throw new Error(`response too large (${declared} > ${maxBytes})`);
  }
  const body = response.body;
  if (!body) {
    throwIfAborted(signal);
    const bytes = Buffer.from(await response.arrayBuffer());
    throwIfAborted(signal);
    if (bytes.length > maxBytes)
      throw new Error(`response too large (${bytes.length} > ${maxBytes})`);
    return bytes;
  }
  const reader = body.getReader();
  const chunks: Buffer[] = [];
  let total = 0;
  try {
    for (;;) {
      const { done, value } = await readStreamChunk(reader, signal);
      if (done) break;
      if (!value?.byteLength) continue;
      total += value.byteLength;
      if (total > maxBytes) {
        await reader.cancel('response too large');
        throw new Error(`response too large (${total} > ${maxBytes})`);
      }
      chunks.push(Buffer.from(value));
    }
  } finally {
    reader.releaseLock();
  }
  return Buffer.concat(chunks, total);
}

export async function readJsonResponseLimited(
  response: Response,
  maxBytes: number,
  signal?: AbortSignal,
): Promise<unknown> {
  return JSON.parse(
    (await readResponseBytesLimited(response, maxBytes, signal)).toString('utf8'),
  ) as unknown;
}

const gunzipAsync = promisify(zlib.gunzip);

/**
 * `.gz.json` 端点正文解码（cloudStats 与 tools/refreshArchetypes 共用，D-35）：
 * 先按明文解析（部分 CDN 已在传输层解压），失败再异步 gunzip（D-16：不在主线程同步解压）。
 */
export async function parseMaybeGzJson(buf: Buffer, maxOutputLength: number): Promise<unknown> {
  try {
    return JSON.parse(buf.toString('utf8')) as unknown;
  } catch {
    const plain = await gunzipAsync(buf, { maxOutputLength });
    return JSON.parse(plain.toString('utf8')) as unknown;
  }
}
