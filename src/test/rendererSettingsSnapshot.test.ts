/**
 * IR-E-02：`prevSettingsSnapshot` 单槽两义修复的行为锁。
 *
 * 单槽被三处写（引导选档 / 专家开关 / 皮肤预设与「全部重置外观」）、两处按不同语义读
 * （外观画廊「恢复上一个」= 回滚皮肤；系统组「恢复上次设置」= 回滚模式/展示档位）。
 * 修复在同一个槽位的 JSON 里带一个 `__kind` 标记，两个读者按 kind 过滤：槽位是对方写的，
 * 这一侧看到的就是空快照——按钮保持禁用，点了也不发补丁。
 *
 * 主窗是页面级单例（`createMainApp` 注释：「一个页面只建一次」），各页模块的状态在同一进程里
 * 不会随新文档重置：这里只起一次，逐个场景推新帧。两个恢复入口都在设置页，而
 * `renderActivePanels` 只渲染当前激活的页，所以先切到设置页。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLButtonElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { baseState, fakeBridge, flush } from './fixtures/entry';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

test('IR-E-02：两个恢复入口按快照的 kind 各读各的', async (t) => {
  await withDom(hostBodyHtml('index'), async ({ query }) => {
    const bridge = fakeBridge<object>(baseState({ settings: { uiMode: 'expert' } }));
    const mod = await importRenderer<MainAppModule>('app.js');
    const app = mod.createMainApp(bridge.api);
    await app.start();
    query<HTMLButtonElement>('.nav-btn[data-tab="settings"]').click();
    await flush();

    const show = (prevSettingsSnapshot: string, extra: Record<string, unknown> = {}): void => {
      bridge.push(baseState({ settings: { uiMode: 'expert', prevSettingsSnapshot, ...extra } }));
      app.render();
    };
    /** 点一下之后新增的 setSetting 补丁 */
    const patchesAfter = async (click: () => void): Promise<Record<string, unknown>[]> => {
      const before = bridge.argsOf('setSetting').length;
      click();
      await flush();
      return bridge
        .argsOf('setSetting')
        .slice(before)
        .map((args) => args[0] as Record<string, unknown>);
    };
    const skinRestore = (): HTMLButtonElement =>
      query<HTMLButtonElement>('#skin-presets .skin-card[data-role="restore"]');
    const modeRestore = (): HTMLButtonElement => query<HTMLButtonElement>('#btn-restore-prev');

    await t.test(
      '皮肤画廊「恢复上一个」对 kind=mode 的快照形同空——按钮禁用，点了也不发补丁',
      async () => {
        show(JSON.stringify({ __kind: 'mode', showBgPanel: false }));
        assert.equal(skinRestore().disabled, true, '槽位是 mode 快照，皮肤恢复按钮应保持禁用');
        assert.deepEqual(
          await patchesAfter(() => skinRestore().click()),
          [],
          '修前会把 showBgPanel 当皮肤键写回；修后必须一次都不发',
        );
      },
    );

    await t.test(
      '系统组「恢复上次设置」对 kind=skin 的快照形同空——按钮禁用，点了也不发补丁',
      async () => {
        show(JSON.stringify({ __kind: 'skin', skinAccent: '#112233' }));
        assert.equal(modeRestore().disabled, true, '槽位是 skin 快照，系统组恢复按钮应保持禁用');
        assert.deepEqual(
          await patchesAfter(() => modeRestore().click()),
          [],
          '修前会把 skinAccent 当模式键写回；修后必须一次都不发',
        );
      },
    );

    await t.test('kind 匹配时，皮肤画廊恢复只发皮肤键，不误带模式键，并清空槽位', async () => {
      show(JSON.stringify({ __kind: 'skin', skinAccent: '#112233' }), { skinAccent: '#000000' });
      assert.equal(skinRestore().disabled, false, '槽位是 skin 快照，皮肤恢复按钮应可点');
      const patches = await patchesAfter(() => skinRestore().click());
      assert.equal(patches.length, 1);
      const patch = patches[0]!;
      assert.equal(patch.skinAccent, '#112233');
      assert.equal(patch.prevSettingsSnapshot, '{}', '恢复后槽位必须清空');
      assert.ok(!('uiMode' in patch), '皮肤恢复不该带上模式键');
    });

    await t.test('kind 匹配时，系统组恢复只发模式/展示键，不误带皮肤键，并清空槽位', async () => {
      show(JSON.stringify({ __kind: 'mode', showBgPanel: false }), { showBgPanel: true });
      assert.equal(modeRestore().disabled, false, '槽位是 mode 快照，系统组恢复按钮应可点');
      const patches = await patchesAfter(() => modeRestore().click());
      assert.equal(patches.length, 1);
      const patch = patches[0]!;
      assert.equal(patch.showBgPanel, false);
      assert.equal(patch.prevSettingsSnapshot, '{}', '恢复后槽位必须清空');
      assert.ok(!('skinAccent' in patch), '模式恢复不该带上皮肤键');
    });
  });
});
