import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  CARD_ART_SCHEME,
  cardArtCacheKey,
  cardArtCss,
  cardArtFileName,
  cardArtUpstreamUrls,
  cardArtUrl,
  normalizeCardArt,
  parseCardArtKey,
} from '../../shared/cardArt.js';
import {
  CARD_ART_MAX_BYTES,
  CardArtCache,
  cardArtDir,
  cardArtEvictions,
  cardArtFilePath,
  cardArtResponseAcceptable,
  looksLikeImage,
} from '../cardArtCache';

const PNG = Buffer.concat([
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
  Buffer.alloc(64, 1),
]);

function tmp(prefix: string): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function imageFetch(
  log: string[],
  opts: { failFor?: (url: string) => boolean } = {},
): typeof fetch {
  return (async (url: string) => {
    log.push(url);
    if (opts.failFor?.(url)) return new Response('nope', { status: 404 });
    return new Response(new Uint8Array(PNG), {
      status: 200,
      headers: { 'Content-Type': 'image/png' },
    });
  }) as unknown as typeof fetch;
}

test('cardArtUrl：协议地址按 cardId+品质+语言+尺寸成键；小图不带语言与品质', () => {
  assert.equal(
    cardArtUrl({ cardId: 'EDR_100', kind: 'tile' }),
    `${CARD_ART_SCHEME}://tile/EDR_100.png`,
  );
  // tile 传了品质/语言也不进键——否则同一张小图会被缓存出 8 份
  assert.equal(
    cardArtUrl({ cardId: 'EDR_100', kind: 'tile', premium: 2, locale: 'enUS', size: 512 }),
    `${CARD_ART_SCHEME}://tile/EDR_100.png`,
  );
  assert.equal(
    cardArtUrl({ cardId: 'EDR_100', kind: 'render' }),
    `${CARD_ART_SCHEME}://render/zhCN/256/EDR_100.png`,
  );
  assert.equal(
    cardArtUrl({ cardId: 'EDR_100', kind: 'render', premium: 3, locale: 'enUS', size: 512 }),
    `${CARD_ART_SCHEME}://render/enUS/512/EDR_100_signature.png`,
  );
  // 脏参数归一，不产生等价但不同的键
  assert.equal(
    cardArtUrl({ cardId: 'EDR_100', kind: 'render', premium: 9, locale: 'deDE', size: 1024 }),
    `${CARD_ART_SCHEME}://render/zhCN/256/EDR_100.png`,
  );
  // 非法 cardId 给空串，调用方跳过渲染而不是拼出半截 URL
  assert.equal(cardArtUrl({ cardId: '../../etc/passwd', kind: 'tile' }), '');
  assert.equal(cardArtUrl({ cardId: '', kind: 'tile' }), '');
  assert.equal(
    cardArtCss({ cardId: 'EDR_100', kind: 'tile' }),
    `url("${CARD_ART_SCHEME}://tile/EDR_100.png")`,
  );
  assert.equal(cardArtCss({ cardId: 'bad id', kind: 'tile' }), '');
});

test('cardArtUrl direct：给上游 CDN 地址；品质卡回源链是 Firestone 512/256 → HSJSON 普图', () => {
  assert.equal(
    cardArtUrl({ cardId: 'EDR_100', kind: 'tile' }, { direct: true }),
    'https://art.hearthstonejson.com/v1/tiles/EDR_100.png',
  );
  const art = normalizeCardArt({ cardId: 'EDR_100', kind: 'render', premium: 1, locale: 'enUS' })!;
  assert.deepEqual(cardArtUpstreamUrls(art), [
    'https://static.firestoneapp.com/cards/enUS/512/EDR_100_golden.png',
    'https://static.firestoneapp.com/cards/enUS/256/EDR_100_golden.png',
    'https://art.hearthstonejson.com/v1/render/latest/enUS/256x/EDR_100.png',
  ]);
});

test('parseCardArtKey：协议路径可逆解析；越界/非法路径一律拒绝', () => {
  const round = (req: Parameters<typeof normalizeCardArt>[0]) => {
    const art = normalizeCardArt(req)!;
    return parseCardArtKey(`${cardArtCacheKey(art)}.png`);
  };
  assert.deepEqual(
    round({ cardId: 'EDR_100', kind: 'tile' }),
    normalizeCardArt({ cardId: 'EDR_100', kind: 'tile' }),
  );
  assert.deepEqual(
    round({ cardId: 'EDR_100', kind: 'render', premium: 2, locale: 'enUS', size: 512 }),
    normalizeCardArt({ cardId: 'EDR_100', kind: 'render', premium: 2, locale: 'enUS', size: 512 }),
  );
  assert.equal(parseCardArtKey('render/deDE/256/EDR_100.png'), undefined, '语言不在白名单');
  assert.equal(parseCardArtKey('render/zhCN/999/EDR_100.png'), undefined, '尺寸不在白名单');
  assert.equal(parseCardArtKey('tile/../../secret.png'), undefined);
  assert.equal(parseCardArtKey('nope/EDR_100.png'), undefined);
  assert.equal(parseCardArtKey(''), undefined);
});

test('cardArtFilePath：文件名压平且必须落在缓存根下', () => {
  const root = path.resolve('/tmp/hm-art');
  const art = normalizeCardArt({
    cardId: 'EDR_100',
    kind: 'render',
    premium: 1,
    locale: 'enUS',
    size: 512,
  })!;
  assert.equal(cardArtFileName(cardArtCacheKey(art)), 'render_enUS_512_EDR_100_golden.png');
  assert.equal(cardArtFilePath(root, art), path.join(root, 'render_enUS_512_EDR_100_golden.png'));
  assert.equal(cardArtDir('/u'), path.join('/u', 'cards', 'art'));
});

test('cardArtResponseAcceptable / looksLikeImage：只收图片，挡住 HTML 错误页与超大响应', () => {
  assert.equal(cardArtResponseAcceptable('image/png', 100), true);
  assert.equal(cardArtResponseAcceptable('image/png; charset=binary', 100), true);
  assert.equal(cardArtResponseAcceptable('text/html', 100), false);
  assert.equal(cardArtResponseAcceptable('image/png', 0), false);
  assert.equal(cardArtResponseAcceptable('image/png', CARD_ART_MAX_BYTES + 1), false);
  assert.equal(looksLikeImage(PNG), true);
  assert.equal(looksLikeImage(Buffer.from('<!DOCTYPE html><html></html>')), false);
  assert.equal(looksLikeImage(Buffer.alloc(4)), false);
});

test('CardArtCache：未命中回源落盘，再取走磁盘不再联网', async () => {
  const dir = tmp('hm-art-cache-');
  const log: string[] = [];
  const cache = new CardArtCache(dir, { fetchFn: imageFetch(log) });
  const art = normalizeCardArt({ cardId: 'EDR_100', kind: 'tile' })!;

  const first = await cache.get(art);
  assert.ok(first);
  assert.equal(log.length, 1);
  assert.equal(fs.existsSync(path.join(cardArtDir(dir), 'tile_EDR_100.png')), true);

  const second = await cache.get(art);
  assert.deepEqual(second?.bytes, first.bytes);
  assert.equal(log.length, 1, '命中磁盘不得再联网');

  // 协议入口：路径 → 字节
  const viaPath = await cache.resolvePath('tile/EDR_100.png');
  assert.deepEqual(viaPath?.bytes, first.bytes);
  assert.equal(await cache.resolvePath('tile/../secret.png'), null);
});

test('CardArtCache：品质图缺失时回退普图；全部失败不写占位文件', async () => {
  const dir = tmp('hm-art-fallback-');
  const log: string[] = [];
  const cache = new CardArtCache(dir, {
    fetchFn: imageFetch(log, { failFor: (u) => u.includes('firestoneapp.com') }),
  });
  const art = normalizeCardArt({ cardId: 'EDR_100', kind: 'render', premium: 1, locale: 'enUS' })!;
  const hit = await cache.get(art);
  assert.ok(hit, '品质图 404 应回退 HSJSON 普图');
  assert.equal(log.length, 3);
  assert.match(log[2]!, /art\.hearthstonejson\.com/);

  const dead = tmp('hm-art-dead-');
  const deadLog: string[] = [];
  const offline = new CardArtCache(dead, {
    fetchFn: imageFetch(deadLog, { failFor: () => true }),
  });
  assert.equal(await offline.get(art), null);
  assert.equal(
    fs.existsSync(path.join(cardArtDir(dead), 'render_enUS_256_EDR_100_golden.png')),
    false,
    '一次断网不得写占位文件变成永久空图',
  );
});

test('CardArtCache：同图并发只回源一次；超出上限按 mtime 最旧淘汰', async () => {
  const dir = tmp('hm-art-inflight-');
  const log: string[] = [];
  const cache = new CardArtCache(dir, { fetchFn: imageFetch(log), maxFiles: 2 });
  const art = normalizeCardArt({ cardId: 'EDR_100', kind: 'tile' })!;
  const [a, b] = await Promise.all([cache.get(art), cache.get(art)]);
  assert.deepEqual(a?.bytes, b?.bytes);
  assert.equal(log.length, 1, '同图并发共用一次回源');

  assert.deepEqual(
    cardArtEvictions(
      [
        { name: 'a.png', mtimeMs: 3 },
        { name: 'b.png', mtimeMs: 1 },
        { name: 'c.png', mtimeMs: 2 },
      ],
      2,
    ),
    ['b.png'],
  );
  assert.deepEqual(cardArtEvictions([{ name: 'a.png', mtimeMs: 1 }], 2), []);

  for (const id of ['A_1', 'A_2', 'A_3']) {
    await cache.get(normalizeCardArt({ cardId: id, kind: 'tile' })!);
  }
  await cache.sweep();
  assert.ok(fs.readdirSync(cardArtDir(dir)).length <= 2, '淘汰后不得超过上限');
});

test('CSP 与协议登记：两个渲染页都放行 card-art:，主进程在 ready 前登记 scheme', () => {
  const root = path.join(__dirname, '..', '..', '..');
  for (const html of ['index.html', 'overlay.html']) {
    const text = fs.readFileSync(path.join(root, 'src', 'renderer', html), 'utf8');
    assert.match(text, /img-src [^;]*card-art:/, html);
  }
  const main = fs.readFileSync(path.join(root, 'src', 'main', 'main.ts'), 'utf8');
  assert.match(main, /registerSchemesAsPrivileged/);
  assert.match(main, /protocol\.handle\(CARD_ART_SCHEME/);
});
