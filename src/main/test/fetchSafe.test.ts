import test from 'node:test';
import assert from 'node:assert/strict';
import * as zlib from 'node:zlib';
import { fetchJsonLimited, fetchWithPolicy, HttpStatusError, parseMaybeGzJson } from '../fetchSafe';

/** 头已 200、body 永不推送：复现「超时只罩响应头」时会永久 pending 的路径 */
function hangingBodyResponse(): Response {
  const stream = new ReadableStream<Uint8Array>({
    start() {
      /* 不 enqueue、不 close */
    },
  });
  return new Response(stream, { status: 200, headers: { 'Content-Type': 'application/json' } });
}

test('fetchJsonLimited: 头返回后 body 挂起须在 timeoutMs 内拒绝', async () => {
  const timeoutMs = 80;
  const started = Date.now();
  await assert.rejects(
    () =>
      fetchJsonLimited('https://example.invalid/hang-body', {
        fetchFn: async () => hangingBodyResponse(),
        maxBytes: 1024,
        timeoutMs,
        maxAttempts: 1,
      }),
    (err: unknown) => {
      assert.ok(err instanceof Error);
      assert.match(err.name, /AbortError|Error/);
      return true;
    },
  );
  const elapsed = Date.now() - started;
  assert.ok(elapsed < 2000, `应在超时内拒绝而非永久 pending，实际 ${elapsed}ms`);
  assert.ok(elapsed >= timeoutMs - 20, `拒绝过早（${elapsed}ms），定时器可能没罩住读体`);
});

test('fetchJsonLimited: 流式上报真实已接收字节与 Content-Length', async () => {
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      controller.enqueue(Buffer.from('{"'));
      controller.enqueue(Buffer.from('a":1}'));
      controller.close();
    },
  });
  const progress: { received: number; total?: number }[] = [];
  const parsed = await fetchJsonLimited('https://example.invalid/progress', {
    fetchFn: async () => new Response(body, { status: 200, headers: { 'content-length': '7' } }),
    maxBytes: 1024,
    maxAttempts: 1,
    onProgress: (received, total) => progress.push({ received, total }),
  });
  assert.deepEqual(parsed, { a: 1 });
  assert.deepEqual(progress, [
    { received: 0, total: 7 },
    { received: 2, total: 7 },
    { received: 7, total: 7 },
  ]);
});

test('fetchWithPolicy: 非 2xx 仍抛 HttpStatusError（头阶段语义不变）', async () => {
  await assert.rejects(
    () =>
      fetchWithPolicy('https://example.invalid/x', {
        fetchFn: async () => new Response('nope', { status: 404 }),
        maxAttempts: 1,
      }),
    (err: unknown) => err instanceof HttpStatusError && err.status === 404,
  );
});

test('fetchWithPolicy: 非 2xx 抛错前取消响应体', async () => {
  let cancelled = false;
  const stream = new ReadableStream<Uint8Array>({
    start() {
      /* 不推送，确认 cancel 被调用而不是靠读完 */
    },
    cancel() {
      cancelled = true;
    },
  });
  await assert.rejects(
    () =>
      fetchWithPolicy('https://example.invalid/cancel-body', {
        fetchFn: async () => new Response(stream, { status: 503 }),
        maxAttempts: 1,
      }),
    (err: unknown) => err instanceof HttpStatusError && err.status === 503,
  );
  assert.equal(cancelled, true);
});

/* ---------- D-13：确定性失败不重试 / 重定向校验 / 可中断退避 ---------- */

test('withRetry: 4xx（除 408/429）不重试，5xx 与 429 才重试（D-13）', async () => {
  const attemptsFor = async (status: number): Promise<number> => {
    let calls = 0;
    await assert.rejects(() =>
      fetchWithPolicy('https://example.invalid/x', {
        fetchFn: async () => {
          calls++;
          return new Response('nope', { status });
        },
        maxAttempts: 3,
        retryBaseDelayMs: 1,
      }),
    );
    return calls;
  };
  assert.equal(await attemptsFor(404), 1, '404 是确定性失败，重试只是白等');
  assert.equal(await attemptsFor(403), 1);
  assert.equal(await attemptsFor(429), 3, '限流值得退避重试');
  assert.equal(await attemptsFor(408), 3);
  assert.equal(await attemptsFor(503), 3);
});

test('fetchWithPolicy: 重定向只跟随 https 同主机或白名单主机（D-13）', async () => {
  const redirectTo = (location: string) =>
    new Response(null, { status: 302, headers: { location } });
  const seen: string[] = [];
  const fetchFn = async (url: string): Promise<Response> => {
    seen.push(String(url));
    if (String(url).endsWith('/from')) return redirectTo('https://cdn.example.com/to');
    return new Response('{"ok":1}', { status: 200 });
  };
  await assert.rejects(
    () =>
      fetchJsonLimited('https://api.example.com/from', {
        fetchFn,
        maxAttempts: 1,
        maxBytes: 1024,
      }),
    /redirect target rejected: cdn\.example\.com/,
  );
  seen.length = 0;
  assert.deepEqual(
    await fetchJsonLimited('https://api.example.com/from', {
      fetchFn,
      maxAttempts: 1,
      maxBytes: 1024,
      redirectHosts: ['cdn.example.com'],
    }),
    { ok: 1 },
  );
  assert.deepEqual(seen, ['https://api.example.com/from', 'https://cdn.example.com/to']);

  // 降级到 http 一律拒绝
  await assert.rejects(
    () =>
      fetchJsonLimited('https://api.example.com/from', {
        fetchFn: async () => redirectTo('http://api.example.com/to'),
        maxAttempts: 1,
        maxBytes: 1024,
      }),
    /redirect target rejected/,
  );
});

test('FetchPolicy.signal: 外部取消中止在途尝试且不再重试（D-08 / D-13）', async () => {
  const ac = new AbortController();
  let calls = 0;
  const promise = fetchJsonLimited('https://example.invalid/slow', {
    signal: ac.signal,
    fetchFn: async (_url, init) => {
      calls++;
      return new Promise<Response>((_resolve, reject) => {
        (init?.signal as AbortSignal | undefined)?.addEventListener('abort', () =>
          reject(new DOMException('aborted', 'AbortError')),
        );
      });
    },
    maxAttempts: 3,
    retryBaseDelayMs: 5,
    maxBytes: 1024,
  });
  ac.abort();
  await assert.rejects(promise, (err: unknown) => err instanceof Error);
  assert.ok(calls >= 1);

  // 已取消的 signal：一次网络请求都不发
  let calls2 = 0;
  await assert.rejects(
    () =>
      fetchJsonLimited('https://example.invalid/x', {
        signal: AbortSignal.abort(),
        fetchFn: async () => {
          calls2++;
          return new Response('{}', { status: 200 });
        },
        maxAttempts: 3,
        maxBytes: 1024,
      }),
    (err: unknown) => err instanceof Error && err.name === 'AbortError',
  );
  assert.equal(calls2, 0);
});

test('parseMaybeGzJson: 明文优先、gzip 兜底、超上限抛错（D-16 / D-35）', async () => {
  const plain = Buffer.from('{"a":1}', 'utf8');
  assert.deepEqual(await parseMaybeGzJson(plain, 1024), { a: 1 });
  const gz = zlib.gzipSync(Buffer.from('{"b":2}', 'utf8'));
  assert.deepEqual(await parseMaybeGzJson(gz, 1024), { b: 2 });
  await assert.rejects(() => parseMaybeGzJson(gz, 2));
  await assert.rejects(() => parseMaybeGzJson(Buffer.from('not json', 'utf8'), 1024));
});
