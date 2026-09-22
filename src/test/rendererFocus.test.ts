/**
 * 整块重建时的键盘焦点（改进计划 UI-10）。
 *
 * 旧行为：卡组库任一操作后整表 `innerHTML = ''` 重建、删除后 modal 把焦点还给一个已脱离文档
 * 的按钮、悬浮层折叠标题回车后整面板重建——焦点全部掉回 `<body>`，键盘用户要从页首重新 Tab。
 * 这里在 happy-dom 里跑真 shared/dom.preserveFocus、真 ui/modal、真 appDeckLib，断言
 * document.activeElement 落在「同一个东西」的新节点上。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';

interface DomModule {
  preserveFocus(c: HTMLElement, rebuild: () => void, fallback?: () => HTMLElement | null): void;
  focusHeading(scope: unknown): boolean;
}
interface ModalModule {
  confirmModal(opts: {
    title: string;
    body: string;
    danger?: boolean;
    fallbackFocus?: () => HTMLElement | null;
  }): Promise<boolean>;
}

/** 按 id 列表重建一组按钮：每次都是新节点，身份只靠 data-focus-key */
function rebuildButtons(host: HTMLElement, ids: readonly string[]): void {
  host.innerHTML = '';
  for (const id of ids) {
    const b = host.ownerDocument.createElement('button');
    b.dataset.focusKey = `k:${id}`;
    b.textContent = id;
    host.append(b);
  }
}

test('preserveFocus：重建后按 data-focus-key 找回；被删则走 fallback；焦点在外面不抢', async () => {
  await withDom('<input id="outside"><div id="list"></div>', async ({ document: doc, byId }) => {
    const { preserveFocus } = await importRenderer<DomModule>('shared/dom.js');
    const list = byId('list');
    rebuildButtons(list, ['a', 'b', 'c']);

    (list.children[1] as HTMLElement).focus();
    const before = doc.activeElement;
    preserveFocus(list, () => rebuildButtons(list, ['a', 'b', 'c']));
    assert.notEqual(doc.activeElement, before, '用例前提：节点确实被换掉了');
    assert.equal((doc.activeElement as HTMLElement | null)?.dataset.focusKey, 'k:b');

    // b 被删：落到 fallback 给的节点
    preserveFocus(
      list,
      () => rebuildButtons(list, ['a', 'c']),
      () => list.querySelector<HTMLElement>('[data-focus-key="k:c"]'),
    );
    assert.equal((doc.activeElement as HTMLElement | null)?.dataset.focusKey, 'k:c');

    // 没有 fallback、目标也没了：聚焦容器本身，不掉回 body
    preserveFocus(list, () => rebuildButtons(list, ['a']));
    assert.equal(doc.activeElement, list);
    assert.equal(list.getAttribute('tabindex'), '-1');

    // 焦点在容器外：重建不抢焦点
    byId('outside').focus();
    preserveFocus(list, () => rebuildButtons(list, ['a', 'b']));
    assert.equal(doc.activeElement?.id, 'outside');
  });
});

test('preserveFocus：菜单项带 data-focus-return，重建后焦点回到打开菜单的按钮', async () => {
  await withDom('<div id="list"></div>', async ({ document: doc, byId }) => {
    const { preserveFocus } = await importRenderer<DomModule>('shared/dom.js');
    const list = byId('list');
    const build = (): void => {
      list.innerHTML =
        '<button data-focus-key="more:1">…</button>' +
        '<div role="menu"><button role="menuitem" data-focus-return="more:1">分析</button></div>';
    };
    build();
    list.querySelector<HTMLElement>('[role="menuitem"]')!.focus();
    preserveFocus(list, build);
    assert.equal((doc.activeElement as HTMLElement | null)?.dataset.focusKey, 'more:1');
  });
});

test('confirmModal：触发元素在确认期间被重建掉，关闭后按 data-focus-key 找回新节点', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc, byId }) => {
    const { confirmModal } = await importRenderer<ModalModule>('ui/modal.js');
    const host = doc.createElement('div');
    doc.body.append(host);
    rebuildButtons(host, ['del']);
    (host.firstElementChild as HTMLElement).focus();

    const pending = confirmModal({ title: 't', body: 'b', danger: true });
    rebuildButtons(host, ['del']); // 确认期间 state 推送把整块重建了
    byId('hm-modal-cancel').click();
    assert.equal(await pending, false);
    assert.equal((doc.activeElement as HTMLElement | null)?.dataset.focusKey, 'k:del');
  });
});

test('confirmModal：触发元素连同身份一起消失（删掉了），落到 fallbackFocus / 当前页标题', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc, byId }) => {
    const { confirmModal } = await importRenderer<ModalModule>('ui/modal.js');
    const host = doc.createElement('div');
    doc.body.append(host);
    rebuildButtons(host, ['gone']);
    (host.firstElementChild as HTMLElement).focus();

    let pending = confirmModal({ title: 't', body: 'b', fallbackFocus: () => byId('btn-import') });
    host.innerHTML = '';
    byId('hm-modal-confirm').click();
    assert.equal(await pending, true);
    assert.equal(doc.activeElement?.id, 'btn-import');

    // 没给 fallback：当前激活页的 h1
    rebuildButtons(host, ['gone']);
    (host.firstElementChild as HTMLElement).focus();
    pending = confirmModal({ title: 't', body: 'b' });
    host.innerHTML = '';
    byId('hm-modal-cancel').click();
    await pending;
    const h1 = doc.querySelector('.tab.active h1');
    assert.ok(h1, '用例前提：index.html 首屏有激活页标题');
    assert.equal(doc.activeElement, h1);
  });
});

test('focusHeading：切页聚焦新页 h1，补 tabindex=-1 不进 Tab 序', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc, byId }) => {
    const { focusHeading } = await importRenderer<DomModule>('shared/dom.js');
    const tab = byId('tab-matches');
    assert.equal(focusHeading(tab), true);
    const h1 = tab.querySelector('h1')!;
    assert.equal(doc.activeElement, h1);
    assert.equal(h1.getAttribute('tabindex'), '-1');
  });
});

interface DeckLibModule {
  initAppDeckLib(host: Record<string, unknown>): void;
  renderDeckLib(): void;
  reloadDeckLib(opts?: { force?: boolean }): Promise<void>;
}

test('卡组库：整表重建后焦点留在同一套卡组的同一枚按钮上；那套被删则落到下一套的「使用」', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<{ initSharedState(g: () => unknown): void }>(
      'shared/context.js',
    );
    ctx.initSharedState(() => ({ i18n: {}, lang: 'zh-CN', settings: {}, hs: {}, game: {} }));
    const mod = await importRenderer<DeckLibModule>('appDeckLib.js', { fresh: true });
    const deck = (id: string): Record<string, unknown> => ({
      id,
      name: id,
      code: `code-${id}`,
      klass: 'MAGE',
      tags: [],
      notes: '',
      createdAt: 1,
      updatedAt: 1,
    });
    let decks = [deck('d1'), deck('d2')];
    mod.initAppDeckLib({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        deckLibList: () => Promise.resolve(decks),
        getDeckStats: () => new Promise(() => {}),
        analyzeDeck: () => Promise.resolve(null),
      },
      scheduleRender: () => {},
      syncActionButtons: () => {},
    });
    await mod.reloadDeckLib({ force: true });
    const use = (id: string): HTMLElement =>
      doc.querySelector(`[data-focus-key="decklib:use:${id}"]`) as unknown as HTMLElement;
    const old = use('d1');
    old.focus();

    await mod.reloadDeckLib({ force: true });
    assert.notEqual(use('d1'), old, '用例前提：整表确实重建了');
    assert.equal(doc.activeElement, use('d1'));

    decks = [deck('d2')];
    await mod.reloadDeckLib({ force: true });
    assert.equal(doc.activeElement, use('d2'), '被删卡组的焦点没有落到剩下的那套上');
  });
});
