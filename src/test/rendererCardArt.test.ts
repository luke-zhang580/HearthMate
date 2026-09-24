/**
 * 渲染层卡图改走磁盘缓存（`card-art://`）。
 *
 * 此前每次渲染都直指 CDN：同一张卡在牌库面板、对手面板、悬停浮窗里反复走网络，离线整屏空白。
 * 主进程的 CardArtCache 与 `card-art://` 协议早已就位（命中即本地读，未命中才回源并落盘），
 * 缺的只是渲染层这一侧。这里在真实 DOM 上锁住三件事：
 *   · 列表行的小图背景与英雄行背景写的是 card-art:// 地址，且 url() 仍被引号包裹（R-24）；
 *   · 整卡浮窗的 `<img>` 第一档是 card-art://，后面仍挂着原来的 CDN 直连作回退；
 *   · 品质卡的 Firestone 两档仍完整留在回退链里；品质卡浮窗的首档同样是 card-art://（IR2-A-15：
 *     此前品质卡首档直连 CDN，手动代理 / 国服镜像 / 磁盘缓存对它无效）。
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
  cardArtPopUrls(locale: string, cardId: string, premium?: number): string[];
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

/* ───────────────────────── IR2-A-15：品质卡浮窗也先走 card-art:// ───────────────────────── */

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface CardPopModule {
  createCardPop(cfg: Record<string, unknown>): { bindHoverContainer(el: HTMLElement): void };
}

test('IR2-A-15：浮窗回退链首档恒为 card-art://，品质卡先品质键、再普通键、最后才是 CDN', async () => {
  await withDom('<div></div>', async () => {
    const dom = await importRenderer<DomModule>('shared/dom.js');
    assert.deepEqual(
      dom.cardArtPopUrls('zhCN', 'EX1_145', 0),
      dom.cardArtRenderUrls('zhCN', 'EX1_145', 0),
      '普通卡与既有整卡链相同',
    );
    for (const premium of [1, 2, 3]) {
      const chain = dom.cardArtPopUrls('zhCN', 'EX1_145', premium);
      const premiumChain = dom.cardArtRenderUrls('zhCN', 'EX1_145', premium, 256);
      const plainChain = dom.cardArtRenderUrls('zhCN', 'EX1_145', 0);
      assert.deepEqual(
        chain,
        [premiumChain[0], plainChain[0], ...premiumChain.slice(1)],
        `premium ${premium}`,
      );
      assert.match(chain[0]!, /^card-art:\/\/localhost\/render\/zhCN\/256\/EX1_145_/);
      assert.equal(chain[1], 'card-art://localhost/render/zhCN/512/EX1_145.png');
      assert.ok(
        chain.slice(2).some((u) => u.startsWith(CDN_FIRESTONE)),
        'CDN 回退仍在',
      );
    }
    assert.deepEqual(dom.cardArtPopUrls('zhCN', 'a)b', 1), [], '非法 cardId 不拼地址');
  });
});

test('IR2-A-15：悬停品质卡时浮窗 <img> 第一档是品质键的 card-art://，失败先退普通键', async () => {
  await withDom(
    `<div id="host">
       <div class="row" data-card-id="EX1_145" data-premium="1"><div class="name"><span>伺机待发</span></div></div>
     </div>
     <div id="card-pop" class="hidden"></div>`,
    async ({ document, window }) => {
      const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
      initSharedState(() => ({ lang: 'zh-CN', i18n: {} }));
      const mod = await importRenderer<CardPopModule>('shared/cardPop.js');
      const pop = document.getElementById('card-pop') as unknown as HTMLElement;
      const ctl = mod.createCardPop({
        pop,
        popSelector: '#card-pop',
        position: () => {},
        findAnchor: () => null,
        // 详情一直挂着：只看卡图回退链，不触发官网品质图升级
        getCardDetails: () => new Promise(() => {}),
        hideWhenDetailAnchorLost: false,
        possiblePool: false,
        genPoolSearch: false,
        clickToPin: true,
        mouseCtrlPin: false,
      });
      const host = document.getElementById('host') as unknown as HTMLElement;
      ctl.bindHoverContainer(host);
      const row = host.querySelector('.row') as unknown as HTMLElement;
      row.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
      await Promise.resolve();
      await Promise.resolve();
      const img = pop.querySelector('.pop-art img') as unknown as HTMLElement | null;
      assert.ok(img, '浮窗没有卡图');
      assert.equal(
        img.getAttribute('src'),
        'card-art://localhost/render/zhCN/256/EX1_145_golden.png',
        '品质卡首档必须走缓存协议（宿主经代理 / 镜像 / 磁盘缓存回源）',
      );
      img.dispatchEvent(new window.Event('error'));
      assert.equal(
        img.getAttribute('src'),
        'card-art://localhost/render/zhCN/512/EX1_145.png',
        '品质图落空先退普通卡的缓存协议地址，而不是直连 CDN',
      );
    },
  );
});
