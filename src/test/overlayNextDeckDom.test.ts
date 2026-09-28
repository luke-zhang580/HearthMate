/**
 * IR2-C-06（用户裁决：「下一套卡组」统一成一份实现，宿主 Rust）：悬浮层工具条的「下一套」改调宿主
 * `deck-lib-next`，与全局热键同走 hm-app `ipc::deck::switch_to_next_deck` → `policy::next_deck_code`。
 *
 * 旧行为：工具条在渲染层自己定位（`nextDeckIndex`：先全表找文本相同、再找指纹相同）再 `import-deck`，
 * 热键在宿主单遍取「文本或指纹相同」的首个——两份规则不同，卡组库里同一牌表存了多份时两边都原地打转。
 * 定位规则的用例在 Rust（`policy::tests::next_deck_code_skips_copies_of_the_current_deck_list`）；这里
 * 锁接线：点「下一套」只发 `deck_lib_next`，渲染层不再 `import_deck`；点库里某一套照旧 `import_deck`。
 *
 * 悬浮层入口是页级单例：一个文件只起一次入口。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type { AppState, GameVM } from '../shared/contract/index.js';

const ZH = zhDict();

const inGame = (turn: number): GameVM =>
  ({ inGame: true, turn, myTurn: false, myThinkSec: 0, oppThinkSec: 0 }) as GameVM;

const saved = (id: string, name: string, code: string) => ({
  id,
  name,
  code,
  klass: 'MAGE',
  tags: [],
  notes: '',
  createdAt: 1,
  updatedAt: 1,
});

test('IR2-C-06：工具条「下一套」走宿主 deck-lib-next（与热键同一份实现），渲染层不再自己定位后 import-deck', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const initial: AppState = baseOverlayState({ overlayPreview: true, overlayHintsSeen: 9 });
    const host = await bootOverlay(window, initial);
    try {
      // 库里同一张牌表存了两份（同码）+ 另一套：旧的 TS 定位在这里会原地打转
      host.reply('deck_lib_list', [
        saved('d1', '冰法', 'AAECAR8AAAA='),
        saved('d2', '冰法（副本）', 'AAECAR8AAAA='),
        saved('d3', '奥法', 'AAECAR8BAAA='),
      ]);
      host.reply('deck_lib_next', { ok: true, error: null });
      host.reply('import_deck', { ok: true, error: null });
      await host.push((s) => ({ ...s, deck: null, game: inGame(2) }));
      await host.settle();

      const pop = (): HTMLElement => document.getElementById('deck-tools-pop') as HTMLElement;
      const rows = (): HTMLElement[] =>
        [...pop().querySelectorAll('.trow.clickable')] as unknown as HTMLElement[];
      const openPop = async (): Promise<void> => {
        if (!pop().classList.contains('hidden'))
          (document.getElementById('deck-tool-deck') as HTMLElement).click();
        (document.getElementById('deck-tool-deck') as HTMLElement).click();
        await host.settle();
      };

      await openPop();
      assert.equal(pop().classList.contains('hidden'), false, '前提：切换卡组弹层已打开');
      const next = rows()[0];
      assert.ok(next, '弹层里没有「下一套」行');
      assert.equal((next.textContent ?? '').trim(), ZH['tools.deckNext']);

      const imports = host.count('import_deck');
      next.click();
      await host.settle();
      assert.equal(host.count('deck_lib_next'), 1, '「下一套」没有交给宿主');
      assert.equal(
        host.count('import_deck'),
        imports,
        '「下一套」仍在渲染层自己挑下一套再 import-deck（两份实现）',
      );
      const call = host.calls.find((c) => c.cmd === 'deck_lib_next');
      assert.deepEqual(call?.args ?? {}, {}, 'deck-lib-next 无入参');

      // 点库里某一套：照旧由渲染层点名导入那一套（不是「下一套」语义）
      await openPop();
      const third = rows()[3];
      assert.ok(third, '弹层里应有三套卡组行');
      third.click();
      await host.settle();
      assert.equal(host.count('import_deck'), imports + 1);
      assert.deepEqual(host.calls.filter((c) => c.cmd === 'import_deck').at(-1)?.args, {
        text: 'AAECAR8BAAA=',
      });
      assert.equal(host.count('deck_lib_next'), 1);

      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});

test('NEW-ui-css-05：「下一套」收到宿主 noOther 回包时给出提示，不再静默丢弃', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const initial: AppState = baseOverlayState({ overlayPreview: true, overlayHintsSeen: 9 });
    const host = await bootOverlay(window, initial);
    try {
      // 库里只有这一套（与当前同牌表）：宿主判定没有别的可换，回 noOther——按钮仍会渲染
      // （弹层只在库**为空**时才不出「下一套」行），点击后不该像通道异常一样悄悄什么都不做
      host.reply('deck_lib_list', [saved('d1', '冰法', 'AAECAR8AAAA=')]);
      host.reply('deck_lib_next', { ok: false, error: 'noOther' });
      await host.push((s) => ({ ...s, deck: null, game: inGame(2) }));
      await host.settle();

      const pop = (): HTMLElement => document.getElementById('deck-tools-pop') as HTMLElement;
      const rows = (): HTMLElement[] =>
        [...pop().querySelectorAll('.trow.clickable')] as unknown as HTMLElement[];
      const tip = document.getElementById('deck-tool-tip') as HTMLElement;
      assert.equal(tip.classList.contains('hidden'), true, '前提：提示还没出现');

      // 页级单例：上一条用例可能把弹层留开着——先收起再打开，与首条用例的 openPop 同口径
      if (!pop().classList.contains('hidden'))
        (document.getElementById('deck-tool-deck') as HTMLElement).click();
      (document.getElementById('deck-tool-deck') as HTMLElement).click();
      await host.settle();
      const next = rows()[0];
      assert.ok(next, '弹层里没有「下一套」行');
      assert.equal((next.textContent ?? '').trim(), ZH['tools.deckNext']);

      next.click();
      await host.settle();
      assert.equal(host.count('deck_lib_next'), 1, '「下一套」没有交给宿主');
      assert.equal(tip.classList.contains('hidden'), false, 'noOther 回包应给出提示，不能静默丢弃');
      assert.equal(tip.textContent, ZH['tools.deckNextNoOther']);

      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});

test('NEW-ui-css-05：「下一套」收到宿主 empty 回包时同样给出提示（复用弹层已有的那句文案）', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const initial: AppState = baseOverlayState({ overlayPreview: true, overlayHintsSeen: 9 });
    const host = await bootOverlay(window, initial);
    try {
      // 渲染弹层时库还非空（「下一套」行才会画出来），点击那一刻库被清空——宿主回 empty，
      // 这条路径与 noOther 共用同一段兜底代码，只是取的文案键不同
      host.reply('deck_lib_list', [saved('d1', '冰法', 'AAECAR8AAAA=')]);
      host.reply('deck_lib_next', { ok: false, error: 'empty' });
      await host.push((s) => ({ ...s, deck: null, game: inGame(2) }));
      await host.settle();

      const pop = (): HTMLElement => document.getElementById('deck-tools-pop') as HTMLElement;
      const rows = (): HTMLElement[] =>
        [...pop().querySelectorAll('.trow.clickable')] as unknown as HTMLElement[];
      // 页级单例：上一条用例可能把弹层留开着——先收起再打开，与首条用例的 openPop 同口径
      if (!pop().classList.contains('hidden'))
        (document.getElementById('deck-tool-deck') as HTMLElement).click();
      (document.getElementById('deck-tool-deck') as HTMLElement).click();
      await host.settle();
      const next = rows()[0];
      assert.ok(next, '弹层里没有「下一套」行');

      next.click();
      await host.settle();
      const tip = document.getElementById('deck-tool-tip') as HTMLElement;
      assert.equal(tip.classList.contains('hidden'), false, 'empty 回包也不该静默丢弃');
      assert.equal(tip.textContent, ZH['tools.deckLibEmpty']);

      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
