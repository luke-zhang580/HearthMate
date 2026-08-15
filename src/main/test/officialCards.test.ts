import test from 'node:test';
import assert from 'node:assert/strict';
import {
  OFFICIAL_IMAGES_CACHE_MAX,
  OFFICIAL_IMAGES_MAX_RESPONSE_BYTES,
  clearOfficialImagesCache,
  officialImages,
  officialImagesCacheSize,
  officialGoldImageEligible,
  officialGoldImageShouldFetch,
} from '../officialCards';

test('officialImages: LRU 超出上限淘汰最旧；命中刷新', async () => {
  const orig = globalThis.fetch;
  let hits = 0;
  globalThis.fetch = async (input: string | URL | Request) => {
    hits++;
    const url = String(input);
    const m = url.match(/textFilter=card-(\d+)/);
    const id = m ? Number(m[1]) : 0;
    return new Response(JSON.stringify({ cards: [{ id, image: `http://img/${id}` }] }), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    });
  };
  clearOfficialImagesCache();
  try {
    for (let i = 1; i <= OFFICIAL_IMAGES_CACHE_MAX; i++) {
      await officialImages(i, `card-${i}`, 'en-US');
    }
    assert.equal(officialImagesCacheSize(), OFFICIAL_IMAGES_CACHE_MAX);
    const afterFill = hits;

    // 命中 id=1，刷新 LRU
    await officialImages(1, 'card-1', 'en-US');
    assert.equal(hits, afterFill);

    // 再写入一条，应淘汰最旧的 id=2（id=1 刚被访问）
    await officialImages(OFFICIAL_IMAGES_CACHE_MAX + 1, `card-${OFFICIAL_IMAGES_CACHE_MAX + 1}`, 'en-US');
    assert.equal(officialImagesCacheSize(), OFFICIAL_IMAGES_CACHE_MAX);

    await officialImages(2, 'card-2', 'en-US');
    assert.equal(hits, afterFill + 2);
  } finally {
    clearOfficialImagesCache();
    globalThis.fetch = orig;
  }
});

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

test('officialImages: 超时返回 null 且不挂起，且不写负缓存', async () => {
  const orig = globalThis.fetch;
  globalThis.fetch = hangingFetch();
  clearOfficialImagesCache();
  try {
    const out = await officialImages(99, 'hang', 'en-US', { timeoutMs: 40 });
    assert.equal(out, null);
    assert.equal(officialImagesCacheSize(), 0, '超时不应缓存 null');
  } finally {
    clearOfficialImagesCache();
    globalThis.fetch = orig;
  }
});

test('officialImages: 响应体超过硬上限时中止且不写负缓存', async () => {
  const orig = globalThis.fetch;
  globalThis.fetch = (async () =>
    new Response('{}', {
      status: 200,
      headers: { 'content-length': String(OFFICIAL_IMAGES_MAX_RESPONSE_BYTES + 1) },
    })) as typeof fetch;
  clearOfficialImagesCache();
  try {
    assert.equal(await officialImages(1, 'oversized', 'en-US'), null);
    assert.equal(officialImagesCacheSize(), 0);
  } finally {
    globalThis.fetch = orig;
  }
});

test('officialImages: 传输错误不写负缓存会重试；仅"查无此卡"才负缓存', async () => {
  const orig = globalThis.fetch;
  let calls = 0;
  let failing = true;
  globalThis.fetch = (async () => {
    calls++;
    if (failing) return new Response('boom', { status: 503 });
    return new Response(JSON.stringify({ cards: [] }), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    });
  }) as typeof fetch;
  clearOfficialImagesCache();
  try {
    // 5xx：返回 null 但不缓存，下一次调用重新请求
    assert.equal(await officialImages(7, 'card-x', 'en-US'), null);
    assert.equal(officialImagesCacheSize(), 0);
    assert.equal(await officialImages(7, 'card-x', 'en-US'), null);
    assert.equal(calls, 2, '传输失败后应重试');

    // 200 且检索不到该 dbfId：确定性"查无此卡"，写入负缓存，不再重复请求
    failing = false;
    assert.equal(await officialImages(7, 'card-x', 'en-US'), null);
    assert.equal(officialImagesCacheSize(), 1);
    assert.equal(await officialImages(7, 'card-x', 'en-US'), null);
    assert.equal(calls, 3, '负缓存命中后不应再发请求');
  } finally {
    clearOfficialImagesCache();
    globalThis.fetch = orig;
  }
});

test('officialImages: 畸形 cards schema 不写负缓存', async () => {
  const orig = globalThis.fetch;
  let calls = 0;
  globalThis.fetch = (async () => {
    calls++;
    return new Response(JSON.stringify({ cards: 'bad' }), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    });
  }) as typeof fetch;
  clearOfficialImagesCache();
  try {
    assert.equal(await officialImages(8, 'bad-schema', 'en-US'), null);
    assert.equal(await officialImages(8, 'bad-schema', 'en-US'), null);
    assert.equal(calls, 2);
    assert.equal(officialImagesCacheSize(), 0);
  } finally {
    clearOfficialImagesCache();
    globalThis.fetch = orig;
  }
});

test('officialImages: 只返回 CSP 白名单内的 HTTPS 卡图', async () => {
  const orig = globalThis.fetch;
  globalThis.fetch = (async () =>
    new Response(
      JSON.stringify({
        cards: [
          {
            id: 9,
            image: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/card.png',
            imageGold: 'https://evil.example/card.png',
          },
        ],
      }),
      { status: 200, headers: { 'Content-Type': 'application/json' } },
    )) as typeof fetch;
  clearOfficialImagesCache();
  try {
    assert.deepEqual(await officialImages(9, 'host-check', 'en-US'), {
      image: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/card.png',
      imageGold: undefined,
    });
  } finally {
    clearOfficialImagesCache();
    globalThis.fetch = orig;
  }
});

test('officialGoldImageEligible：仅 premium=1 且有正 dbfId', () => {
  assert.equal(officialGoldImageEligible(1, 123), true);
  assert.equal(officialGoldImageEligible(0, 123), false);
  assert.equal(officialGoldImageEligible(1, 0), false);
  assert.equal(officialGoldImageEligible(1, undefined), false);
  assert.equal(officialGoldImageEligible(2, 123), false);
  assert.equal(officialGoldImageShouldFetch({ dbfId: 123 }, 1), true);
  assert.equal(officialGoldImageShouldFetch(undefined, 1), false);
  assert.equal(officialGoldImageShouldFetch({ dbfId: 123 }, 0), false);
});
