/**
 * 贴屏奥秘浮窗的行为测试（happy-dom）。
 *
 * docs/12 §4.2：README 承诺「奥秘助手左键排除 / 恢复」，但默认的普通模式下浮窗
 * `pointer-events: none` 且不挂任何监听，交互版只在专家模式的对手面板分节里——
 * 也就是绝大多数用户根本点不到。这里锁的是修好之后的三件事：
 *   ① 候选行进得了穿透白名单（进不去就根本收不到事件，CSS 写了 auto 也没用）；
 *   ② 左键乐观切换 + 调 toggleSecret，IPC 失败要回滚；
 *   ③ 右键出大图且吃掉系统右键菜单；身份已确认的行只有右键、不能被点掉。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { OVERLAY_IGNORE_CLOSEST_SEL } from '../shared/overlay';
import type { AppState, SecretVM } from '../shared/contract/index.js';

interface ContextModule {
  initSharedState(getter: () => AppState | null): void;
}
interface BoardModule {
  initOverlayBoard(host: {
    toggleSecret(cardId: string): Promise<void>;
    showCardPop(cardId: string, anchor: HTMLElement): void;
    makeKeyboardClickable(el: HTMLElement): void;
  }): void;
  renderSecretCandidates(sec: SecretVM | null, on: boolean): void;
}

const SECRETS = {
  count: 1,
  known: [{ cardId: 'K1', name: '寒冰陷阱', cost: 2 }],
  candidates: [
    // C1 已排除、C2 仍可能：VM 序里排除的在前，正好用来验「已排除沉底」
    { cardId: 'C1', name: '法术反制', cost: 3, possible: false, manual: true },
    { cardId: 'C2', name: '镜像实体', cost: 3, possible: true },
  ],
} as unknown as SecretVM;

const ZH: Record<string, string> = JSON.parse(
  fs.readFileSync(path.join(path.resolve(__dirname, '../..'), 'locales/zh-CN.json'), 'utf8'),
) as Record<string, string>;

test('贴屏奥秘浮窗：候选行可点可排除、右键出大图，已确认行只读', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document, window }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { initOverlayBoard, renderSecretCandidates } =
      await importRenderer<BoardModule>('overlayBoard.js');

    initSharedState(() => ({ lang: 'zh-CN', i18n: ZH }) as unknown as AppState);
    const toggled: string[] = [];
    const popped: string[] = [];
    let toggleFails = false;
    const keyboardReady: HTMLElement[] = [];
    initOverlayBoard({
      toggleSecret: (cardId) => {
        toggled.push(cardId);
        return toggleFails ? Promise.reject(new Error('ipc down')) : Promise.resolve();
      },
      showCardPop: (cardId) => {
        popped.push(cardId);
      },
      makeKeyboardClickable: (el) => {
        keyboardReady.push(el);
      },
    });

    renderSecretCandidates(SECRETS, true);
    const host = document.querySelector('#secret-cands') as unknown as HTMLElement;
    assert.ok(!host.classList.contains('hidden'), '浮窗该显示');
    const rows = [...host.querySelectorAll('.row')] as unknown as HTMLElement[];
    assert.equal(rows.length, 3, '一行已确认 + 两行候选');
    /* WP-4b #2 ①：候选走 sortSecretCandidates —— 仍可能的在前、已排除沉底压暗。
       浮窗一屏放不下十几张候选，把已排除的留在中间等于让人绕过一堆删除线找还剩谁。 */
    assert.deepEqual(
      rows.map((r) => r.getAttribute('data-card-id')),
      ['K1', 'C2', 'C1'],
      '已确认在最前，其后仍可能的 C2，已排除的 C1 沉底',
    );
    const [knownRow, cand, excluded] = rows as [HTMLElement, HTMLElement, HTMLElement];

    /* WP-4b #2 ②：标题行「可能 x/y」——排到只剩一张时这一行就是答案本身 */
    const head = host.querySelector('.secret-cands-head') as unknown as HTMLElement;
    assert.ok(head, '缺「可能 x/y」标题行');
    assert.equal(
      head.textContent,
      ZH['overlay.secretsPossible']!.replace('{x}', '1').replace('{y}', '2'),
      '标题计数必须复用 secretPossibleCount（可能 1 / 共 2）',
    );

    /* WP-4b #2 ③：候选落在内层可滚动列表里（外层 overflow:hidden 会把超出的候选整块裁掉） */
    const list = host.querySelector('.secret-cands-list') as unknown as HTMLElement;
    assert.ok(list, '缺内层可滚动列表 .secret-cands-list');
    assert.equal(list.querySelectorAll('.row').length, 3, '三行候选都在内层列表里');
    assert.deepEqual(
      [...host.children].map((el) => (el as unknown as HTMLElement).className),
      ['secret-cands-head', 'secret-cands-list'],
      '外层只放标题行与可滚动列表，行不得直接挂在外层（外层 overflow:hidden）',
    );

    /* ① 穿透白名单：行必须能被 closest 命中（自身或祖先），否则指针压上去也不会解除穿透。
       命中点现在是内层列表——滚轮翻候选要求整层可命中，而逐行报矩形在 12 张候选时
       要吃掉 12 个矩形预算，容器只占 1 个。 */
    assert.ok(
      cand.closest(OVERLAY_IGNORE_CLOSEST_SEL),
      '候选行没进 OVERLAY_IGNORE_CLOSEST_SEL —— CSS 写 pointer-events:auto 也收不到事件',
    );
    assert.ok(list.matches(OVERLAY_IGNORE_CLOSEST_SEL), '内层列表必须自己就在白名单里');
    // 反证：容器本身不在白名单里（整块可命中就会吞掉战场中央的游戏点击）
    assert.equal(host.matches(OVERLAY_IGNORE_CLOSEST_SEL), false, '浮窗容器不该整块吃鼠标');

    /* ② 左键：乐观切换 + 上报；候选行都要可键盘触达 */
    assert.equal(keyboardReady.length, 2, '两行候选都该可键盘触达（已确认行不参与）');
    cand.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    assert.deepEqual(toggled, ['C2']);
    assert.ok(cand.classList.contains('excluded'), '点击后应立刻本地压暗（乐观更新）');
    // 已排除的再点一次 = 恢复
    excluded.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    assert.deepEqual(toggled, ['C2', 'C1']);
    assert.ok(!excluded.classList.contains('excluded'), '再点一次应恢复');

    /* ③ IPC 失败回滚：不能让界面显示与主进程排除态背离 */
    toggleFails = true;
    const before = cand.classList.contains('excluded');
    cand.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    await Promise.resolve();
    await Promise.resolve();
    assert.equal(cand.classList.contains('excluded'), before, 'IPC 失败后应回滚本地切换');
    toggleFails = false;

    /* ④ 右键出大图并吃掉系统菜单 */
    const menu = new window.MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    cand.dispatchEvent(menu);
    assert.deepEqual(popped, ['C2']);
    assert.equal(menu.defaultPrevented, true, '右键必须 preventDefault，否则弹系统菜单');

    /* ⑤ 已确认的行：右键有大图，左键点不掉（事实不该被误操作抹掉） */
    knownRow.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    assert.deepEqual(toggled, ['C2', 'C1', 'C2'], '已确认行不该触发 toggleSecret');
    knownRow.dispatchEvent(
      new window.MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    assert.deepEqual(popped, ['C2', 'K1']);

    /* ⑥ 关掉时清空并 hidden（指纹不能和 DOM 脱节） */
    renderSecretCandidates(null, false);
    assert.ok(host.classList.contains('hidden'));
    assert.equal(host.childElementCount, 0);
  });
});
