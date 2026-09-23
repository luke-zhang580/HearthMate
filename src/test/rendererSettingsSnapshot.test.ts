/**
 * IR-E-02：`prevSettingsSnapshot` 单槽两义修复的行为锁。
 *
 * 单槽被三处写（引导选档 / 专家开关 / 皮肤预设与「全部重置外观」）、两处按不同语义读
 * （外观画廊「恢复上一个」= 回滚皮肤；系统组「恢复上次设置」= 回滚模式/展示档位）。
 * 修复在同一个槽位的 JSON 里带一个 `__kind` 标记，两个读者按 kind 过滤：槽位是对方写的，
 * 这一侧看到的就是空快照——按钮保持禁用，点了也不发补丁。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLButtonElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { baseState, fakeBridge } from './fixtures/entry';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

const boot = async (
  prevSettingsSnapshot: string,
  extraSettings: Record<string, unknown> = {},
): Promise<{ bridge: ReturnType<typeof fakeBridge<object>> }> => {
  const bridge = fakeBridge<object>(
    baseState({ settings: { uiMode: 'expert', prevSettingsSnapshot, ...extraSettings } }),
  );
  const mod = await importRenderer<MainAppModule>('app.js');
  const app = mod.createMainApp(bridge.api);
  await app.start();
  return { bridge };
};

test('IR-E-02：皮肤画廊「恢复上一个」对 kind=mode 的快照形同空——按钮禁用，点了也不发补丁', async () => {
  await withDom(hostBodyHtml('index'), async ({ query }) => {
    const modeSnapshot = JSON.stringify({ __kind: 'mode', showBgPanel: false });
    const { bridge } = await boot(modeSnapshot);

    const restoreCard = query<HTMLButtonElement>('#skin-presets .skin-card[data-role="restore"]');
    assert.equal(restoreCard.disabled, true, '槽位是 mode 快照，皮肤恢复按钮应保持禁用');
    restoreCard.click();
    await Promise.resolve();
    assert.equal(
      bridge.argsOf('setSetting').length,
      0,
      '修前会把 showBgPanel 当皮肤键写回；修后必须一次都不发',
    );
  });
});

test('IR-E-02：系统组「恢复上次设置」对 kind=skin 的快照形同空——按钮禁用，点了也不发补丁', async () => {
  await withDom(hostBodyHtml('index'), async ({ query }) => {
    const skinSnapshot = JSON.stringify({ __kind: 'skin', skinAccent: '#112233' });
    const { bridge } = await boot(skinSnapshot);

    const restoreBtn = query<HTMLButtonElement>('#btn-restore-prev');
    assert.equal(restoreBtn.disabled, true, '槽位是 skin 快照，系统组恢复按钮应保持禁用');
    restoreBtn.click();
    await Promise.resolve();
    assert.equal(
      bridge.argsOf('setSetting').length,
      0,
      '修前会把 skinAccent 当模式键写回；修后必须一次都不发',
    );
  });
});

test('IR-E-02：kind 匹配时，皮肤画廊恢复只发皮肤键，不误带模式键，并清空槽位', async () => {
  await withDom(hostBodyHtml('index'), async ({ query }) => {
    const skinSnapshot = JSON.stringify({ __kind: 'skin', skinAccent: '#112233' });
    const { bridge } = await boot(skinSnapshot, { skinAccent: '#000000' });

    const restoreCard = query<HTMLButtonElement>('#skin-presets .skin-card[data-role="restore"]');
    assert.equal(restoreCard.disabled, false, '槽位是 skin 快照，皮肤恢复按钮应可点');
    restoreCard.click();
    await Promise.resolve();

    const calls = bridge.argsOf('setSetting');
    assert.equal(calls.length, 1);
    const patch = calls[0]![0] as Record<string, unknown>;
    assert.equal(patch.skinAccent, '#112233');
    assert.equal(patch.prevSettingsSnapshot, '{}', '恢复后槽位必须清空');
    assert.ok(!('uiMode' in patch), '皮肤恢复不该带上模式键');
  });
});

test('IR-E-02：kind 匹配时，系统组恢复只发模式/展示键，不误带皮肤键，并清空槽位', async () => {
  await withDom(hostBodyHtml('index'), async ({ query }) => {
    const modeSnapshot = JSON.stringify({ __kind: 'mode', showBgPanel: false });
    const { bridge } = await boot(modeSnapshot, { showBgPanel: true });

    const restoreBtn = query<HTMLButtonElement>('#btn-restore-prev');
    assert.equal(restoreBtn.disabled, false, '槽位是 mode 快照，系统组恢复按钮应可点');
    restoreBtn.click();
    await Promise.resolve();

    const calls = bridge.argsOf('setSetting');
    assert.equal(calls.length, 1);
    const patch = calls[0]![0] as Record<string, unknown>;
    assert.equal(patch.showBgPanel, false);
    assert.equal(patch.prevSettingsSnapshot, '{}', '恢复后槽位必须清空');
    assert.ok(!('skinAccent' in patch), '模式恢复不该带上皮肤键');
  });
});
