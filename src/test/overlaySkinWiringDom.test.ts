/**
 * UI-05 的悬浮层**接线**（A3-04）：起真入口 overlay.ts，连推皮肤不变的帧，数真实写入。
 *
 * skinInjectDom.test.ts 只测 skin.applySkinIfChanged 本身；把 overlay.ts 里那行 import 改回
 * `applySkinFromSettings as applySkinIfChanged`（每帧整套重算皮肤 + 同步写 localStorage），
 * 那条用例照样绿、全套 402/402 通过——守的是零件，不是装配。这里在装配层守：
 * 皮肤设置没变的帧，一个 `--hm-*` token 都不许写、localStorage 一次都不许写。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay } from './fixtures/overlayHost';
import type { AppState, CardVM, DeckVM, GameVM } from '../shared/contract/index.js';

const game = (p: Partial<GameVM>): GameVM =>
  ({ inGame: true, turn: 1, myTurn: true, myThinkSec: 0, oppThinkSec: 0, ...p }) as GameVM;

test('悬浮层每帧编排：皮肤设置不变的帧不写 token、不写 localStorage；改了才注入', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const cards = [{ cardId: 'CS2_029', cost: 4, name: '火球术', remaining: 2, initial: 2 }];
    const initial: AppState = {
      ...baseOverlayState(),
      game: game({}),
      deck: {
        name: '冰法',
        source: 'manual',
        unknownCount: 0,
        sideboards: [],
        createdCards: [],
        cards: cards as CardVM[],
        totalRemaining: 2,
        handSize: 3,
        topKnown: [],
        bottomKnown: [],
      } as unknown as DeckVM,
    };

    const tokenWrites: string[] = [];
    const storageWrites: string[] = [];
    // Storage 的计数器必须在入口**第一次**访问 setItem 之前装：happy-dom 的 Storage 代理
    // 把方法取出来之后就不再回原型上找，事后改原型拦不住。原型各窗口共用，用完还原。
    const proto = Object.getPrototypeOf(globalThis.localStorage) as {
      setItem(this: Storage, k: string, v: string): void;
    };
    const origSet = proto.setItem;
    proto.setItem = function (this: Storage, k: string, v: string): void {
      storageWrites.push(k);
      origSet.call(this, k, v);
    };
    const style = document.documentElement.style as unknown as {
      setProperty(k: string, v: string): void;
    };
    const origProp = style.setProperty.bind(style);
    style.setProperty = (k: string, v: string): void => {
      if (k.startsWith('--hm-') || k === '--panel-alpha') tokenWrites.push(k);
      origProp(k, v);
    };

    const host = await bootOverlay(window, initial);
    try {
      // 首帧必须注入并落缓存（否则后面的 0 只说明入口根本没跑到皮肤）
      assert.ok(tokenWrites.includes('--hm-accent'), '首帧没注入皮肤，扫描不作数');
      assert.ok(storageWrites.includes('hm.skin.vars'), '首帧没写皮肤缓存，扫描不作数');
      tokenWrites.length = 0;
      storageWrites.length = 0;

      // 20 帧：回合、先后手、穿透锁定都在变，皮肤键一个没动
      for (let i = 0; i < 20; i += 1) {
        await host.push((s) => ({
          ...s,
          game: game({ turn: 2 + i, myTurn: i % 2 === 0 }),
          settings: { ...s.settings, clickThroughLocked: i % 3 === 0 },
        }));
      }
      assert.deepEqual(
        [...tokenWrites],
        [],
        '皮肤没变却重写了 token（悬浮层接线退回了每帧全量注入）',
      );
      assert.deepEqual([...storageWrites], [], '皮肤没变却写了 localStorage');

      // 反证：改强调色（一个不会被 hue 守卫吸附回原值的色点）必须注入并更新缓存
      await host.push((s) => ({ ...s, settings: { ...s.settings, skinAccent: '#6a7fe0' } }));
      assert.ok(tokenWrites.includes('--hm-accent'), '改了强调色却没注入');
      assert.deepEqual([...storageWrites], ['hm.skin.vars'], 'meta 没变也写了，或缓存没更新');
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      proto.setItem = origSet;
      style.setProperty = origProp;
      host.dispose();
    }
  });
});
