import test from 'node:test';
import assert from 'node:assert/strict';
import { fetchJsonLimited, fetchWithPolicy, HttpStatusError } from '../fetchSafe';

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
