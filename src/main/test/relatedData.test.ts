import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fetchRelatedFromBlizzard, isValidRelatedData, RelatedFetchError } from '../relatedData';

/** 永不返回数据、但会响应 AbortSignal 的假 fetch（真实 fetch 被 abort 时以 AbortError 拒绝） */
function hangingFetch(): typeof fetch {
  return ((_input: unknown, init?: RequestInit) =>
    new Promise<Response>((_resolve, reject) => {
      const signal = init?.signal;
      if (!signal) return;
      const abort = () => reject(new DOMException('This operation was aborted', 'AbortError'));
      if (signal.aborted) abort();
      else signal.addEventListener('abort', abort, { once: true });
    })) as typeof fetch;
}

test('fetchRelatedFromBlizzard: 单页超时抛错且不挂起', async () => {
  const orig = globalThis.fetch;
  globalThis.fetch = hangingFetch();
  try {
    await assert.rejects(() =>
      fetchRelatedFromBlizzard(undefined, 40, { maxAttempts: 2, retryBaseDelayMs: 5 }),
    );
  } finally {
    globalThis.fetch = orig;
  }
});

test('fetchRelatedFromBlizzard: 解析 childIds / parentId', async () => {
  const orig = globalThis.fetch;
  globalThis.fetch = async () =>
    new Response(
      JSON.stringify({
        pageCount: 1,
        cards: [
          { id: 1, childIds: [2, 3] },
          { id: 2, parentId: 1 },
        ],
      }),
      { status: 200, headers: { 'Content-Type': 'application/json' } },
    );
  try {
    const data = await fetchRelatedFromBlizzard(undefined, 1000);
    assert.deepEqual(data.children['1'], [2, 3]);
    assert.equal(data.parents['2'], 1);
  } finally {
    globalThis.fetch = orig;
  }
});

test('fetchRelatedFromBlizzard: 页级指数退避重试，瞬时故障后成功', async () => {
  const orig = globalThis.fetch;
  let calls = 0;
  globalThis.fetch = (async () => {
    calls++;
    if (calls < 3) throw new Error('ECONNRESET');
    return new Response(JSON.stringify({ pageCount: 1, cards: [{ id: 1, childIds: [2] }] }), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    });
  }) as typeof fetch;
  try {
    const data = await fetchRelatedFromBlizzard(undefined, 1000, { retryBaseDelayMs: 1 });
    assert.equal(calls, 3, '前两次失败应自动重试');
    assert.deepEqual(data.children['1'], [2]);
  } finally {
    globalThis.fetch = orig;
  }
});

test('fetchRelatedFromBlizzard: 重试耗尽抛结构化 RelatedFetchError（页码/次数）', async () => {
  const orig = globalThis.fetch;
  let calls = 0;
  globalThis.fetch = (async () => {
    calls++;
    return new Response('server error', { status: 503 });
  }) as typeof fetch;
  try {
    await assert.rejects(
      () => fetchRelatedFromBlizzard(undefined, 1000, { maxAttempts: 3, retryBaseDelayMs: 1 }),
      (e: unknown) => {
        assert.ok(e instanceof RelatedFetchError);
        assert.equal(e.page, 1);
        assert.equal(e.attempts, 3);
        assert.match(e.message, /HTTP 503/);
        return true;
      },
    );
    assert.equal(calls, 3);
  } finally {
    globalThis.fetch = orig;
  }
});

test('isValidRelatedData: 接受合法结构，拒绝损坏/异型数据', () => {
  assert.ok(isValidRelatedData({ children: {}, parents: {} }));
  assert.ok(isValidRelatedData({ children: { '1': [2, 3] }, parents: { '2': 1 } }));
  assert.ok(!isValidRelatedData(null));
  assert.ok(!isValidRelatedData([]));
  assert.ok(!isValidRelatedData({ children: 'nope', parents: {} }));
  assert.ok(!isValidRelatedData({ children: { '1': ['x'] }, parents: {} }));
  assert.ok(!isValidRelatedData({ children: {}, parents: { '1': 'x' } }));
  assert.ok(!isValidRelatedData({ children: {} })); // 缺 parents
  assert.ok(!isValidRelatedData({ children: { nope: [2] }, parents: {} }));
  assert.ok(!isValidRelatedData({ children: { '1': [Number.NaN] }, parents: {} }));
  assert.ok(!isValidRelatedData({ children: {}, parents: { '1': -2 } }));
});

test('fetchRelatedFromBlizzard: pageCount 仅由首屏确定且后续必须一致', async () => {
  const orig = globalThis.fetch;
  const progress: [number, number][] = [];
  globalThis.fetch = (async (input: string | URL | Request) => {
    const page = new URL(String(input)).searchParams.get('page');
    const body =
      page === '1'
        ? { pageCount: 2, cards: [{ id: 1, childIds: [2] }] }
        : { pageCount: 3, cards: [{ id: 2, parentId: 1 }] };
    return new Response(JSON.stringify(body), { status: 200 });
  }) as typeof fetch;
  try {
    await assert.rejects(
      () =>
        fetchRelatedFromBlizzard((page, count) => progress.push([page, count]), 1000, {
          maxAttempts: 1,
          retryBaseDelayMs: 0,
        }),
      (e: unknown) => {
        assert.ok(e instanceof RelatedFetchError);
        assert.equal(e.page, 2);
        assert.match(e.message, /inconsistent pageCount/);
        return true;
      },
    );
    assert.deepEqual(progress, [[1, 2]], '失败页不得报告进度，首屏总页数保持固定');
  } finally {
    globalThis.fetch = orig;
  }
});

test('fetchRelatedFromBlizzard: 总页数与单页卡量均有硬上限', async () => {
  const orig = globalThis.fetch;
  try {
    globalThis.fetch = (async () =>
      new Response(JSON.stringify({ pageCount: 101, cards: [] }), {
        status: 200,
      })) as typeof fetch;
    await assert.rejects(
      () => fetchRelatedFromBlizzard(undefined, 1000, { maxAttempts: 1 }),
      /pageCount/,
    );

    const cards = Array.from({ length: 501 }, (_, i) => ({ id: i + 1 }));
    globalThis.fetch = (async () =>
      new Response(JSON.stringify({ pageCount: 1, cards }), {
        status: 200,
      })) as typeof fetch;
    await assert.rejects(
      () => fetchRelatedFromBlizzard(undefined, 1000, { maxAttempts: 1 }),
      /cards/,
    );

    let pages = 0;
    globalThis.fetch = (async () => {
      pages++;
      return new Response(
        JSON.stringify({
          pageCount: 81,
          cards: Array.from({ length: 500 }, (_, i) => ({ id: i + 1 })),
        }),
        { status: 200 },
      );
    }) as typeof fetch;
    await assert.rejects(
      () => fetchRelatedFromBlizzard(undefined, 1000, { maxAttempts: 1 }),
      /exceeds 40000 cards/,
    );
    assert.equal(pages, 81, '总卡量应在越界页立即停止');
  } finally {
    globalThis.fetch = orig;
  }
});

test('fetchRelatedFromBlizzard: 缺字段或非法卡牌结构整体失败', async () => {
  const orig = globalThis.fetch;
  const payloads: unknown[] = [
    { pageCount: 1 },
    { pageCount: 1, cards: [{ id: '1' }] },
    { pageCount: 1, cards: [{ id: 1, childIds: [0] }] },
  ];
  try {
    for (const payload of payloads) {
      globalThis.fetch = (async () =>
        new Response(JSON.stringify(payload), { status: 200 })) as typeof fetch;
      await assert.rejects(() =>
        fetchRelatedFromBlizzard(undefined, 1000, { maxAttempts: 1, retryBaseDelayMs: 0 }),
      );
    }
  } finally {
    globalThis.fetch = orig;
  }
});

test('fetchRelatedFromBlizzard: 走 fetchSafe 统一重试，4xx 不再白重试（D-24）', async () => {
  const orig = globalThis.fetch;
  let calls = 0;
  globalThis.fetch = (async () => {
    calls++;
    return new Response('nope', { status: 404 });
  }) as typeof fetch;
  try {
    await assert.rejects(
      () => fetchRelatedFromBlizzard(undefined, 40, { maxAttempts: 3, retryBaseDelayMs: 1 }),
      (err: unknown) => err instanceof RelatedFetchError && err.page === 1,
    );
  } finally {
    globalThis.fetch = orig;
  }
  assert.equal(calls, 1, '确定性 4xx 只发一次；此前自造退避会重试满 3 次');
});

test('fetchRelatedFromBlizzard: 结构非法是确定性失败，不进入重试（D-24）', async () => {
  const orig = globalThis.fetch;
  let calls = 0;
  globalThis.fetch = (async () => {
    calls++;
    return new Response(JSON.stringify({ pageCount: 1, cards: 'nope' }), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    });
  }) as typeof fetch;
  try {
    await assert.rejects(
      () => fetchRelatedFromBlizzard(undefined, 40, { maxAttempts: 3, retryBaseDelayMs: 1 }),
      (err: unknown) =>
        err instanceof RelatedFetchError && /invalid cards payload/.test(err.message),
    );
  } finally {
    globalThis.fetch = orig;
  }
  assert.equal(calls, 1);
});

test('relatedData 源码锁：不再自造 AbortController + 裸 fetch + 自实现退避（D-24）', () => {
  const src = fs.readFileSync(path.resolve(__dirname, '../../../src/main/relatedData.ts'), 'utf8');
  assert.doesNotMatch(src, /new AbortController\(\)/);
  assert.doesNotMatch(src, /await fetch\(/);
  assert.doesNotMatch(src, /function sleep\(/);
  assert.match(src, /fetchJsonLimited/);
});
