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
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { OVERLAY_IGNORE_CLOSEST_SEL } from '../../shared/overlay';
import type { AppState, SecretVM } from '../../shared/types';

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
    { cardId: 'C1', name: '法术反制', cost: 3, possible: true },
    { cardId: 'C2', name: '镜像实体', cost: 3, possible: false, manual: true },
  ],
} as unknown as SecretVM;

test('贴屏奥秘浮窗：候选行可点可排除、右键出大图，已确认行只读', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document, window }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { initOverlayBoard, renderSecretCandidates } =
      await importRenderer<BoardModule>('overlayBoard.js');

    initSharedState(() => ({ lang: 'zh-CN', i18n: {} }) as unknown as AppState);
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
    const [knownRow, cand, excluded] = rows as [HTMLElement, HTMLElement, HTMLElement];

    /* ① 穿透白名单：行必须自己就能被 closest 命中，否则指针压上去也不会解除穿透 */
    assert.ok(
      cand.closest(OVERLAY_IGNORE_CLOSEST_SEL),
      '候选行没进 OVERLAY_IGNORE_CLOSEST_SEL —— CSS 写 pointer-events:auto 也收不到事件',
    );
    // 反证：容器本身不在白名单里（整块可命中就会吞掉战场中央的游戏点击）
    assert.equal(host.matches(OVERLAY_IGNORE_CLOSEST_SEL), false, '浮窗容器不该整块吃鼠标');

    /* ② 左键：乐观切换 + 上报；候选行都要可键盘触达 */
    assert.equal(keyboardReady.length, 2, '两行候选都该可键盘触达（已确认行不参与）');
    cand.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    assert.deepEqual(toggled, ['C1']);
    assert.ok(cand.classList.contains('excluded'), '点击后应立刻本地压暗（乐观更新）');
    // 已排除的再点一次 = 恢复
    excluded.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    assert.deepEqual(toggled, ['C1', 'C2']);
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
    assert.deepEqual(popped, ['C1']);
    assert.equal(menu.defaultPrevented, true, '右键必须 preventDefault，否则弹系统菜单');

    /* ⑤ 已确认的行：右键有大图，左键点不掉（事实不该被误操作抹掉） */
    knownRow.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    assert.deepEqual(toggled, ['C1', 'C2', 'C1'], '已确认行不该触发 toggleSecret');
    knownRow.dispatchEvent(
      new window.MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    assert.deepEqual(popped, ['C1', 'K1']);

    /* ⑥ 关掉时清空并 hidden（指纹不能和 DOM 脱节） */
    renderSecretCandidates(null, false);
    assert.ok(host.classList.contains('hidden'));
    assert.equal(host.childElementCount, 0);
  });
});
