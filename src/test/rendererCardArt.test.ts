/**
 * 渲染层卡图改走磁盘缓存（`card-art://`）。
 *
 * 此前每次渲染都直指 CDN：同一张卡在牌库面板、对手面板、悬停浮窗里反复走网络，离线整屏空白。
 * 主进程的 CardArtCache 与 `card-art://` 协议早已就位（命中即本地读，未命中才回源并落盘），
 * 缺的只是渲染层这一侧。这里在真实 DOM 上锁住三件事：
 *   · 列表行的小图背景与英雄行背景写的是 card-art:// 地址，且 url() 仍被引号包裹（R-24）；
 *   · 整卡浮窗的 `<img>` 第一档是 card-art://，后面仍挂着原来的 CDN 直连作回退；
 *   · 品质卡的 Firestone 两档仍完整留在回退链里（浮窗里它们甚至仍是首选，见 cardPop 注释）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { importRenderer, withDom } from './fixtures/dom';
import { CONTRACT_VECTORS } from '../shared/contract/vectors.js';

interface DomModule {
  cardArtTileCss(cardId: string): string;
  cardArtTileUrls(cardId: string): string[];
  cardArtRenderUrls(locale: string, cardId: string, premium?: number, size?: 256 | 512): string[];
  makeTileLazyLoader(rootMargin?: string): {
    prepare(row: unknown, cardId: string): void;
    reset(): void;
  };
}

interface CardRowModule {
  buildCardRow(style: unknown, opts: Record<string, unknown>): HTMLElement;
}

const CDN_TILE = 'https://art.hearthstonejson.com/v1/tiles/';
const CDN_RENDER = 'https://art.hearthstonejson.com/v1/render/latest/';
const CDN_FIRESTONE = 'https://static.firestoneapp.com/cards/';

test('小图背景走 card-art://，url() 值仍被引号包裹', async () => {
  await withDom('<div></div>', async () => {
    const dom = await importRenderer<DomModule>('shared/dom.js');
    const css = dom.cardArtTileCss('CS2_029');
    assert.equal(css, 'url("card-art://localhost/tile/CS2_029.png")');
    // 非法 cardId 拿不到缓存键：退回 CDN 直连，且引号包裹一个都不能少（R-24）
    const evil = dom.cardArtTileCss('a)b;background:red;url(x');
    assert.ok(evil.startsWith('url("') && evil.endsWith('")'));
    assert.ok(evil.includes(CDN_TILE), '非法 id 应退回 CDN，而不是拼出半截协议地址');
  });
});

test('整卡渲染：第一档是 card-art://，CDN 直连留在后面当回退', async () => {
  await withDom('<div></div>', async () => {
    const dom = await importRenderer<DomModule>('shared/dom.js');
    const plain = dom.cardArtRenderUrls('zhCN', 'EX1_145');
    assert.equal(plain[0], 'card-art://localhost/render/zhCN/512/EX1_145.png');
    assert.ok(plain[1]!.startsWith(CDN_RENDER), '回退链丢了 HSJSON 普图');

    const premium = dom.cardArtRenderUrls('zhCN', 'EX1_145', 3);
    assert.equal(premium[0], 'card-art://localhost/render/zhCN/512/EX1_145_signature.png');
    assert.ok(
      premium.some((u) => u.startsWith(CDN_FIRESTONE)),
      '品质卡的 Firestone 直连仍要留在回退链里',
    );
  });
});

test('卡行背景（同步路径）写的是缓存协议地址，不再直连 CDN', async () => {
  await withDom('<div id="host"></div>', async ({ byId }) => {
    const rows = await importRenderer<CardRowModule>('shared/cardRow.js');
    const row = rows.buildCardRow(
      { rowClass: 'row', premiumNameTitle: (n: string) => n },
      { cardId: 'CS2_029', name: '火球术', cost: 4, count: 2 },
    );
    byId('host').append(row);
    const bg = row.style.backgroundImage;
    assert.ok(bg.includes('card-art://localhost/tile/CS2_029.png'), `卡行背景仍是 ${bg}`);
    assert.ok(!bg.includes('hearthstonejson.com'), '卡行背景还在直连 CDN');
  });
});

test('懒加载器进入视口后回填的同样是缓存协议地址', async () => {
  await withDom('<div id="row"></div>', async ({ byId }) => {
    const dom = await importRenderer<DomModule>('shared/dom.js');
    const row = byId('row');
    // happy-dom 无 IntersectionObserver 时 makeTileLazyLoader 退化为同步写背景，
    // 两条路径写的必须是同一个地址口径
    const loader = dom.makeTileLazyLoader();
    loader.prepare(row, 'CS2_029');
    const bg = row.style.backgroundImage;
    const pending = row.dataset.tileSrc;
    assert.ok(
      bg.includes('card-art://localhost/tile/CS2_029.png') || pending === 'CS2_029',
      `既没写缓存地址也没挂待回填标记：${bg}`,
    );
    loader.reset();
  });
});

/** Rust 算好的回源链（src/shared/contract/vectors.ts，C1-11 同一套生成物）：[cardId, kind, premium, locale, size, urls] */
type ArtVector = [string, 'tile' | 'render', number | null, string | null, number | null, string[]];
const ART_VECTORS = (CONTRACT_VECTORS as unknown as { cardArtUpstreamUrls: ArtVector[] })
  .cardArtUpstreamUrls;

test('IR-G3-10：渲染层 <img> 回退链在 card-art:// 之后的 CDN 段与宿主回源（Rust）逐条相同', async () => {
  await withDom('<div></div>', async () => {
    const dom = await importRenderer<DomModule>('shared/dom.js');
    let checked = 0;
    for (const [cardId, kind, premium, locale, size, urls] of ART_VECTORS) {
      if (kind === 'tile') {
        assert.deepEqual(dom.cardArtTileUrls(cardId).slice(1), urls, `tile ${cardId}`);
        checked++;
        continue;
      }
      // 渲染层只会传 artLocale() 给出的 zhCN / enUS 与 256 / 512，归一用例留给 contractVectors
      if ((locale !== 'zhCN' && locale !== 'enUS') || (size !== 256 && size !== 512)) continue;
      const chain = dom.cardArtRenderUrls(locale, cardId, premium ?? 0, size);
      assert.match(
        chain[0]!,
        /^card-art:\/\/localhost\/render\//,
        `第一档应是缓存协议：${chain[0]}`,
      );
      assert.deepEqual(chain.slice(1), urls, `render ${cardId} p${premium} ${locale} ${size}`);
      checked++;
    }
    assert.ok(checked >= 6, `只核对了 ${checked} 条向量`);
  });
});
