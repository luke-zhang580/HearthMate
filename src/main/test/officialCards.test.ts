import test from 'node:test';
import assert from 'node:assert/strict';
import {
  OFFICIAL_IMAGES_CACHE_MAX,
  OFFICIAL_IMAGES_MAX_RESPONSE_BYTES,
  OFFICIAL_IMAGES_NEGATIVE_TTL_MS,
  clearOfficialImagesCache,
  officialImages,
  officialImagesCacheSize,
  officialImagesInflightSize,
  officialPremiumImageEligible,
  officialPremiumImageShouldFetch,
  resolveOfficialPremiumImage,
  OFFICIAL_IMAGES_BREAKER_COOLDOWN_MS,
  OFFICIAL_IMAGES_BREAKER_THRESHOLD,
  OFFICIAL_IMAGES_MAX_ATTEMPTS,
  officialImagesBreakerStatus,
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
    await officialImages(
      OFFICIAL_IMAGES_CACHE_MAX + 1,
      `card-${OFFICIAL_IMAGES_CACHE_MAX + 1}`,
      'en-US',
    );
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
    // 5xx：单次调用内按 OFFICIAL_IMAGES_MAX_ATTEMPTS 退避重试（D7），返回 null 但不缓存
    assert.equal(await officialImages(7, 'card-x', 'en-US'), null);
    assert.equal(officialImagesCacheSize(), 0);
    assert.equal(calls, OFFICIAL_IMAGES_MAX_ATTEMPTS, '5xx 属可重试失败，单次调用内就该重试');
    // 下一次调用仍重新请求（传输失败不写负缓存）
    assert.equal(await officialImages(7, 'card-x', 'en-US'), null);
    assert.equal(calls, OFFICIAL_IMAGES_MAX_ATTEMPTS * 2, '传输失败后应重试');

    // 200 且检索不到该 dbfId：确定性"查无此卡"，写入负缓存，不再重复请求
    failing = false;
    assert.equal(await officialImages(7, 'card-x', 'en-US'), null);
    assert.equal(officialImagesCacheSize(), 1);
    assert.equal(await officialImages(7, 'card-x', 'en-US'), null);
    assert.equal(calls, OFFICIAL_IMAGES_MAX_ATTEMPTS * 2 + 1, '负缓存命中后不应再发请求');
  } finally {
    clearOfficialImagesCache();
    globalThis.fetch = orig;
  }
});

test('officialImages: 负缓存带 TTL——到期允许重查，改名/索引滞后可自愈（P2-23b）', async () => {
  const orig = globalThis.fetch;
  let now = 1_700_000_000_000;
  let calls = 0;
  let indexed = false; // 模拟"官网索引滞后"：先查无此卡，之后才可检索到
  globalThis.fetch = (async () => {
    calls++;
    return new Response(
      JSON.stringify({
        cards: indexed
          ? [{ id: 42, image: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/late.png' }]
          : [],
      }),
      { status: 200, headers: { 'Content-Type': 'application/json' } },
    );
  }) as typeof fetch;
  clearOfficialImagesCache();
  const opts = { now: () => now };
  try {
    // 检索成功但查无此卡 → 负缓存；TTL 内不再发请求
    assert.equal(await officialImages(42, 'late-card', 'en-US', opts), null);
    assert.equal(officialImagesCacheSize(), 1);
    now += OFFICIAL_IMAGES_NEGATIVE_TTL_MS - 1;
    assert.equal(await officialImages(42, 'late-card', 'en-US', opts), null);
    assert.equal(calls, 1, 'TTL 内负缓存命中不应重查');

    // TTL 到期 → 重新检索；此时官网已收录 → 正结果并长期缓存
    now += 2;
    indexed = true;
    assert.deepEqual(await officialImages(42, 'late-card', 'en-US', opts), {
      image: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/late.png',
    });
    assert.equal(calls, 2, '负缓存到期后应重查');

    // 正缓存不设 TTL：再过一个 TTL 仍命中缓存
    now += OFFICIAL_IMAGES_NEGATIVE_TTL_MS + 1;
    assert.ok(await officialImages(42, 'late-card', 'en-US', opts));
    assert.equal(calls, 2, '正缓存进程内长期有效');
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

test('officialImages: 解析钻石/异画字段与别名键', async () => {
  const orig = globalThis.fetch;
  globalThis.fetch = async () =>
    new Response(
      JSON.stringify({
        cards: [
          {
            id: 42,
            image: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/n.png',
            imageGold: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/g.png',
            diamondImage: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/d.png',
            signatureImage: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/s.png',
          },
        ],
      }),
      { status: 200, headers: { 'Content-Type': 'application/json' } },
    );
  try {
    clearOfficialImagesCache();
    const out = await officialImages(42, 'sig-card', 'en-US');
    assert.deepEqual(out, {
      image: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/n.png',
      imageGold: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/g.png',
      imageDiamond: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/d.png',
      imageSignature: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/s.png',
    });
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
    });
  } finally {
    clearOfficialImagesCache();
    globalThis.fetch = orig;
  }
});

test('officialPremiumImageEligible：金色/钻石/异画（premium 1/2/3）且有正 dbfId', () => {
  assert.equal(officialPremiumImageEligible(1, 123), true);
  assert.equal(officialPremiumImageEligible(2, 123), true);
  assert.equal(officialPremiumImageEligible(3, 123), true);
  assert.equal(officialPremiumImageEligible(0, 123), false);
  assert.equal(officialPremiumImageEligible(1, 0), false);
  assert.equal(officialPremiumImageEligible(3, 0), false);
  assert.equal(officialPremiumImageEligible(1, undefined), false);
  assert.equal(officialPremiumImageShouldFetch({ dbfId: 123 }, 1), true);
  assert.equal(officialPremiumImageShouldFetch({ dbfId: 9 }, 3), true);
  assert.equal(officialPremiumImageShouldFetch(undefined, 1), false);
  assert.equal(officialPremiumImageShouldFetch(undefined, 3), false);
  assert.equal(officialPremiumImageShouldFetch({ dbfId: 123 }, 0), false);
});

test('resolveOfficialPremiumImage：按品质取对应字段', () => {
  const imgs = {
    image: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/n.png',
    imageGold: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/g.png',
    imageDiamond: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/d.png',
    imageSignature: 'https://d15f34w2p8l1cc.cloudfront.net/hearthstone/s.png',
  };
  assert.equal(resolveOfficialPremiumImage(imgs, 1), imgs.imageGold);
  assert.equal(resolveOfficialPremiumImage(imgs, 2), imgs.imageDiamond);
  assert.equal(resolveOfficialPremiumImage(imgs, 3), imgs.imageSignature);
  assert.equal(resolveOfficialPremiumImage(imgs, 0), undefined);
  assert.equal(resolveOfficialPremiumImage({ imageGold: imgs.imageGold }, 3), undefined);
  assert.equal(resolveOfficialPremiumImage(null, 1), undefined);
});

test('officialImages: 同卡并发悬停共用一次请求（D-21）', async () => {
  const orig = globalThis.fetch;
  let hits = 0;
  let release: (() => void) | null = null;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  globalThis.fetch = (async () => {
    hits++;
    await gate;
    return new Response(JSON.stringify({ cards: [{ id: 77, image: 'http://img/77' }] }), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    });
  }) as typeof fetch;
  clearOfficialImagesCache();
  try {
    const a = officialImages(77, 'card-77', 'en-US');
    const b = officialImages(77, 'card-77', 'en-US');
    const c = officialImages(77, 'card-77', 'zh-CN');
    assert.equal(officialImagesInflightSize(), 2, '同卡同语言只一次；不同语言各自一次');
    release!();
    const [ra, rb] = await Promise.all([a, b, c]);
    assert.equal(hits, 2, 'maxAttempts:1 下重复请求会直接打到暴雪 API');
    assert.deepEqual(ra, rb);
    assert.equal(officialImagesInflightSize(), 0, '完成后清空在途表');
  } finally {
    globalThis.fetch = orig;
    clearOfficialImagesCache();
  }
});

/* ---------- D7：熔断与降级 ---------- */

test('D7 熔断：连续失败到阈值后冷却期内直接降级，不再打已知挂掉的端点', async () => {
  const orig = globalThis.fetch;
  let now = 1_700_000_000_000;
  let calls = 0;
  globalThis.fetch = (async () => {
    calls++;
    return new Response('down', { status: 503 });
  }) as typeof fetch;
  clearOfficialImagesCache();
  try {
    const clock = () => now;
    for (let i = 0; i < OFFICIAL_IMAGES_BREAKER_THRESHOLD; i++) {
      assert.equal(
        await officialImages(100 + i, `card-${i}`, 'en-US', { timeoutMs: 50, now: clock }),
        null,
      );
    }
    const afterThreshold = calls;
    assert.equal(
      afterThreshold,
      OFFICIAL_IMAGES_BREAKER_THRESHOLD * OFFICIAL_IMAGES_MAX_ATTEMPTS,
      '阈值之前每次调用都真发请求（含重试）',
    );
    assert.equal(officialImagesBreakerStatus(now).open, true);

    // 冷却期内：直接降级，一个请求都不发
    assert.equal(await officialImages(999, 'card-z', 'en-US', { timeoutMs: 50, now: clock }), null);
    assert.equal(calls, afterThreshold, '熔断打开时不得再发请求');

    // 冷却到期：放行试探，成功即复位
    now += OFFICIAL_IMAGES_BREAKER_COOLDOWN_MS + 1;
    assert.equal(officialImagesBreakerStatus(now).open, false);
    globalThis.fetch = (async () => {
      calls++;
      return new Response(
        JSON.stringify({
          cards: [{ id: 999, imageGold: 'https://art.hearthstonejson.com/x_gold.png' }],
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      );
    }) as typeof fetch;
    const images = await officialImages(999, 'card-z', 'en-US', { timeoutMs: 50, now: clock });
    assert.equal(images?.imageGold, 'https://art.hearthstonejson.com/x_gold.png');
    assert.equal(calls, afterThreshold + 1);
    assert.deepEqual(officialImagesBreakerStatus(now), { open: false, failures: 0, openUntil: 0 });
  } finally {
    clearOfficialImagesCache();
    globalThis.fetch = orig;
  }
});

test('D7：4xx 属确定性失败，不做退避重试（沿用 fetchSafe 口径）', async () => {
  const orig = globalThis.fetch;
  let calls = 0;
  globalThis.fetch = (async () => {
    calls++;
    return new Response('nope', { status: 404 });
  }) as typeof fetch;
  clearOfficialImagesCache();
  try {
    assert.equal(await officialImages(7, 'card-x', 'en-US', { timeoutMs: 50 }), null);
    assert.equal(calls, 1, '404 不该重试');
  } finally {
    clearOfficialImagesCache();
    globalThis.fetch = orig;
  }
});
