/**
 * r8-ui（第六波）主窗 DOM 用例：createMainApp + 假桥 + 真 index.html。
 *
 * 覆盖：NEW-ui-css-01（依赖未开启行的「更多说明 ⓘ」不跟着置灰）、IR2-E-35 残留（打开日志目录 / 从备份恢复
 * 失败的 toast 不带宿主原文）。
 *
 * 渲染层入口是页级单例：一个文件只建一次主窗，子用例按顺序推进（每条结束把 state 推回基态）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import { baseState, fakeBridge, flush, ZH, type FakeBridge } from './fixtures/entry';
import type { AppSettings, AppState } from '../shared/contract/index.js';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

/** 可点 / 可置灰的控件（happy-dom 的 HTMLElement 类型上没有这几个属性） */
type Control = HTMLElement & { disabled: boolean; value: string };

interface Harness {
  ctx: DomContext;
  bridge: FakeBridge<object>;
  render(): void;
  show(next: AppState): void;
  text(sel: string): string;
  el(sel: string): HTMLElement;
  ctl(sel: string): Control;
  lastToast(): string;
}

async function bootMain(ctx: DomContext, initial: AppState): Promise<Harness> {
  const bridge = fakeBridge<object>(initial);
  const mod = await importRenderer<MainAppModule>('app.js');
  const app = mod.createMainApp(bridge.api);
  await app.start();
  return {
    ctx,
    bridge,
    render: () => app.render(),
    show(next) {
      bridge.push(next);
      app.render();
    },
    text: (sel) => (ctx.document.querySelector(sel)?.textContent ?? '').trim(),
    el: (sel) => ctx.query<HTMLElement>(sel),
    ctl: (sel) => ctx.query<HTMLElement>(sel) as unknown as Control,
    lastToast: () =>
      (ctx.document.querySelector('#toast-host .toast:last-child')?.textContent ?? '').trim(),
  };
}

/** 专家模式基态（设置页七个折叠组都在）；settings 浅合并 */
function expertState(
  settings: Partial<AppSettings> = {},
  hs: Partial<AppState['hs']> = {},
): AppState {
  return baseState({ settings: { uiMode: 'expert', overlayEnabled: true, ...settings }, hs });
}

test('r8-ui 主窗：依赖行 ⓘ / 失败 toast', async (t) => {
  await withDom(hostBodyHtml('index'), async (ctx) => {
    const h = await bootMain(ctx, expertState());
    await flush();

    await t.test(
      'NEW-ui-css-01：依赖未开启的行里控件停用，「更多说明 ⓘ」不置灰（总开关关着时仍能悬停 / 聚焦读启用前须知）',
      () => {
        h.show(expertState({ obsEnabled: false, twitchEnabled: false, overlayEnabled: false }));
        for (const id of [
          'set-obs-url',
          'set-obs-allow-remote',
          'set-twitch-oauth',
          'set-extra-windows',
        ]) {
          const row = h.el(`#${id}`).closest('.setting-row') as HTMLElement | null;
          assert.ok(row, `#${id} 不在设置行里`);
          assert.ok(row.classList.contains('off'), `#${id} 前提：依赖未开启`);
          assert.equal(h.ctl(`#${id}`).disabled, true, `#${id} 控件本身应停用`);
          const more = row.querySelector('.hnt-more') as unknown as Control | null;
          assert.ok(more, `#${id} 缺「更多说明 ⓘ」，扫描不作数`);
          // 修前：syncDepDisabled 把行里所有 button 置 disabled，ⓘ 随 .btn:disabled 压到 .45 且键盘聚焦不到
          assert.equal(more.disabled, false, `#${id} 的 ⓘ 跟着行一起置灰`);
          assert.ok(more.getAttribute('data-tip'), `#${id} 的 ⓘ 没有 tip 内容`);
        }
        // 总开关打开后控件恢复，ⓘ 照旧可用
        h.show(expertState({ obsEnabled: true, twitchEnabled: true, overlayEnabled: true }));
        assert.equal(h.ctl('#set-obs-url').disabled, false);
        const more = h.el('#set-obs-url').closest('.setting-row')!.querySelector('.hnt-more');
        assert.equal((more as unknown as Control).disabled, false);
        h.show(expertState());
      },
    );

    await t.test(
      'IR2-E-35 残留（r8）：打开日志目录失败时 toast 给本地化说法，不再弹宿主错误码「unavailable」',
      async () => {
        h.bridge.reply('openLogsDir', () => Promise.resolve({ ok: false, error: 'unavailable' }));
        (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
        h.el('#btn-open-logs').click();
        await flush();
        assert.equal(h.bridge.argsOf('openLogsDir').length, 1, '前提：点了「打开日志目录」');
        const msg = h.lastToast();
        assert.ok(msg.includes(ZH['status.openLogsFailed']!), `toast 不是本地化说法：${msg}`);
        assert.doesNotMatch(msg, /unavailable/, '宿主错误码原样进了 toast');
      },
    );

    await t.test(
      'IR2-E-35 残留（r8）：从备份恢复的 IPC 异常原文（EBUSY: …）换成短因再进 toast',
      async () => {
        h.bridge.reply('restoreData', () =>
          Promise.reject(new Error('EBUSY: resource busy or locked, rename matches.json')),
        );
        (h.el('.nav-btn[data-tab="settings"]') as unknown as HTMLElement).click();
        h.render();
        h.el('#btn-settings-restore').click();
        await flush();
        assert.equal(h.bridge.argsOf('restoreData').length, 1, '前提：点了「从备份恢复」');
        const msg = h.lastToast();
        assert.ok(
          msg.includes(ZH['status.restoreFailedWhy']!.replace('{err}', ZH['err.kind.busy']!)),
          `toast 没换成短因：${msg}`,
        );
        assert.doesNotMatch(msg, /EBUSY|matches\.json|resource busy/, '系统错误原文进了 toast');
        (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
      },
    );
  });
});
