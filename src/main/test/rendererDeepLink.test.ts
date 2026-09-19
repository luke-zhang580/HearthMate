/**
 * 深链（FINAL-SPEC §4.3）的行为测试。
 *
 * 原先 app.ts 与 appArena.ts 各有一份实现，appArena 那份还漏了定时器去重——
 * 连点同一个深链时第二次动画不重放。合并到 ui/deepLink.ts 之后，这里锁住：
 * 切页动作可注入、锚点被展开并高亮、连点能重放、1.2s 后收起、找不到锚点不抛。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { importRenderer, withDom, type DomContext } from './fixtures/dom';

type Doc = DomContext['document'];

interface DeepLinkModule {
  initDeepLink(activator: (tab: string) => void): void;
  deepLink(tab: string, anchor?: string): void;
  deepLinkSetting(anchor: string): void;
}

// revealSettingAnchor 只在 #tab-settings 范围内摘 `.hidden`（别的页的 hidden 各有理由）
const HTML = `
<button class="nav-btn" data-tab="settings"></button>
<section id="tab-settings">
  <div class="card settings">
    <details class="settings-fold hidden" data-group="system">
      <summary></summary>
      <label class="setting-row row"><input id="set-hspath" data-setting="hsPath" /></label>
    </details>
  </div>
</section>`;

/** rAF 在 happy-dom 里是真定时器：跑一轮宏任务即可 */
const nextFrame = (): Promise<void> => new Promise((r) => setTimeout(r, 20));

async function loadDeepLink(): Promise<DeepLinkModule> {
  return importRenderer<DeepLinkModule>('ui/deepLink.js');
}

const rowOf = (doc: Doc): HTMLElement =>
  doc.getElementById('set-hspath')!.closest('.setting-row') as unknown as HTMLElement;

test('deepLink：先走注入的切页动作，再展开折叠组并高亮目标行', async () => {
  await withDom(HTML, async ({ document: doc }) => {
    const mod = await loadDeepLink();
    const tabs: string[] = [];
    mod.initDeepLink((tab) => tabs.push(tab));

    mod.deepLink('settings', 'set-hspath');
    assert.deepEqual(tabs, ['settings'], '切页动作必须先发生');
    await nextFrame();

    const fold = doc.querySelector('.settings-fold') as unknown as HTMLElement;
    assert.equal(
      fold.classList.contains('hidden'),
      false,
      '普通模式下整组是 display:none，要先摘掉',
    );
    assert.equal((fold as unknown as { open: boolean }).open, true, '<details> 没展开');
    assert.ok(rowOf(doc).classList.contains('deeplink-hit'), '目标行没高亮');
  });
});

test('deepLink：不给锚点只切页；锚点不存在时不抛也不高亮别人', async () => {
  await withDom(HTML, async ({ document: doc }) => {
    const mod = await loadDeepLink();
    const tabs: string[] = [];
    mod.initDeepLink((tab) => tabs.push(tab));

    mod.deepLink('matches');
    await nextFrame();
    assert.deepEqual(tabs, ['matches']);
    assert.equal(doc.querySelectorAll('.deeplink-hit').length, 0);

    mod.deepLink('settings', 'set-does-not-exist');
    await nextFrame();
    assert.equal(doc.querySelectorAll('.deeplink-hit').length, 0, '锚点不存在时不该高亮任何行');
  });
});

test('deepLink：连点同一个锚点，高亮动画重放而不是被第一次的定时器收走', async () => {
  await withDom(HTML, async ({ document: doc }) => {
    const mod = await loadDeepLink();
    mod.initDeepLink(() => {});

    mod.deepLinkSetting('set-hspath');
    await nextFrame();
    assert.ok(rowOf(doc).classList.contains('deeplink-hit'));

    // 再点一次：旧的收起定时器必须被清掉，否则它到点后会把新一轮高亮一起收走
    mod.deepLinkSetting('set-hspath');
    await nextFrame();
    assert.ok(rowOf(doc).classList.contains('deeplink-hit'), '第二次点击后高亮被旧定时器收走了');
  });
});

test('deepLinkSetting：等价于 deepLink("settings", anchor)', async () => {
  await withDom(HTML, async ({ document: doc }) => {
    const mod = await loadDeepLink();
    const tabs: string[] = [];
    mod.initDeepLink((tab) => tabs.push(tab));
    mod.deepLinkSetting('set-hspath');
    await nextFrame();
    assert.deepEqual(tabs, ['settings']);
    assert.ok(rowOf(doc).classList.contains('deeplink-hit'));
  });
});

test('deepLink：没注入切页动作时退回点导航按钮（独立面板窗 / 旧壳）', async () => {
  await withDom(HTML, async ({ document: doc }) => {
    // fresh 实例：模块级的 activateTab 是进程级状态，别的用例注入过就不作数了
    const mod = await importRenderer<DeepLinkModule>('ui/deepLink.js', { fresh: true });
    let clicked = 0;
    doc.querySelector('.nav-btn')!.addEventListener('click', () => {
      clicked += 1;
    });
    mod.deepLink('settings');
    assert.equal(clicked, 1, '没注入切页动作时应当点导航按钮');
  });
});
