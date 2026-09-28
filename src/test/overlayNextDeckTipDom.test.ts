/**
 * NEW-ui-css-05（r8）：工具条「下一套」收到宿主 `deck-lib-next` 的失败回包（noOther / empty）时给出一次性提示，
 * 不再静默丢弃。拆成单独文件：悬浮层入口是页级单例，一个文件只能起一次入口（与 overlayNextDeckDom 同入口的
 * 第二、三次 bootOverlay 不会重新初始化，曾因此找不到弹层行）。两种回包在同一次启动里顺序验证。
 *
 * 以下为原 IR2-C-06 文件头，接线说明同样适用：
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

test('NEW-ui-css-05：「下一套」收到宿主 noOther / empty 回包时给出提示，不再静默丢弃', async () => {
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
      const openPop = async (): Promise<void> => {
        if (!pop().classList.contains('hidden'))
          (document.getElementById('deck-tool-deck') as HTMLElement).click();
        (document.getElementById('deck-tool-deck') as HTMLElement).click();
        await host.settle();
      };
      assert.equal(tip.classList.contains('hidden'), true, '前提：提示还没出现');

      await openPop();
      let next = rows()[0];
      assert.ok(next, '弹层里没有「下一套」行');
      assert.equal((next.textContent ?? '').trim(), ZH['tools.deckNext']);
      next.click();
      await host.settle();
      assert.equal(host.count('deck_lib_next'), 1, '「下一套」没有交给宿主');
      assert.equal(tip.classList.contains('hidden'), false, 'noOther 回包应给出提示，不能静默丢弃');
      assert.equal(tip.textContent, ZH['tools.deckNextNoOther']);

      // 渲染弹层时库还非空（「下一套」行才会画出来），点击那一刻库被清空——宿主回 empty，
      // 与 noOther 共用同一段兜底代码，只是取的文案键不同（复用弹层已有的那句）
      host.reply('deck_lib_next', { ok: false, error: 'empty' });
      await openPop();
      next = rows()[0];
      assert.ok(next, '第二次打开弹层里没有「下一套」行');
      next.click();
      await host.settle();
      assert.equal(host.count('deck_lib_next'), 2);
      assert.equal(tip.classList.contains('hidden'), false, 'empty 回包也不该静默丢弃');
      assert.equal(tip.textContent, ZH['tools.deckLibEmpty']);

      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
