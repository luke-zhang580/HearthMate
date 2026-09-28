/**
 * r8-ui（第六波）主窗 DOM 用例：createMainApp + 假桥 + 真 index.html。
 *
 * 覆盖：NEW-ui-css-01（依赖未开启行的「更多说明 ⓘ」不跟着置灰）、IR2-E-35 残留（打开日志目录 / 从备份恢复
 * 失败的 toast 不带宿主原文）、IR2-G-22 残留（「已被『X』使用」在占用行改掉后撤下）。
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

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

/** 本窗口的键盘事件构造器（happy-dom 与 Node 的同名全局不是一个） */
type KeyboardEventCtor = new (
  type: string,
  init?: { key?: string; code?: string; altKey?: boolean; bubbles?: boolean },
) => unknown;

/** 专家模式基态（设置页七个折叠组都在）；settings 浅合并 */
function expertState(
  settings: Partial<AppSettings> = {},
  hs: Partial<AppState['hs']> = {},
): AppState {
  return baseState({ settings: { uiMode: 'expert', overlayEnabled: true, ...settings }, hs });
}

test('r8-ui 主窗：依赖行 ⓘ / 失败 toast / 热键重复提示', async (t) => {
  await withDom(hostBodyHtml('index'), async (ctx) => {
    const h = await bootMain(ctx, expertState());
    await flush();

    await t.test(
      'NEW-ui-css-01：依赖未开启的行里控件停用，「更多说明 ⓘ」不置灰（总开关关着时仍能悬停 / 聚焦读启用前须知）',
      () => {
        // 设置页只在当前页签时重渲染（依赖行的 .off / 控件停用由它同步）：先切到设置页，否则读到的是上一段的陈旧状态
        (h.el('.nav-btn[data-tab="settings"]') as unknown as HTMLElement).click();
        h.render();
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

    await t.test(
      'IR2-G-22 残留（r8）：「已被『X』使用」在占用的那一行改成别的组合 / 被宿主清空后撤下',
      async () => {
        const KeyboardEvent = (ctx.window as unknown as { KeyboardEvent: KeyboardEventCtor })
          .KeyboardEvent;
        const press = (input: Control, code: string): void => {
          input.click();
          input.dispatchEvent(
            new KeyboardEvent('keydown', {
              key: code.slice(-1).toLowerCase(),
              code,
              altKey: true,
              bubbles: true,
            }) as never,
          );
        };
        // 设置页只在当前页签时重渲染（依赖行的 .off / 控件停用由它同步）：先切到设置页，否则读到的是上一段的陈旧状态
        (h.el('.nav-btn[data-tab="settings"]') as unknown as HTMLElement).click();
        h.render();
        h.show(expertState({ hotkeyToggleOverlay: 'Alt+H', hotkeyPanelOpp: '' }));
        const overlay = h.ctl('#set-hotkey');
        const opp = h.ctl('#set-hotkey-panel-opp');
        const msg = (): string =>
          (
            opp.closest('.setting-row')?.querySelector('.setting-error-msg[data-local]')
              ?.textContent ?? ''
          ).trim();
        const dupText = fill(ZH['settings.hotkeyDuplicate']!, {
          accel: 'Alt+H',
          name: ZH['settings.hotkey']!,
        });

        // ① 对手面板行录 Alt+H：与整层开关重复，就地提示、不写入（r7 口径）
        press(opp, 'KeyH');
        await flush();
        assert.equal(msg(), dupText, '前提：重复提示没出来');
        // 整层开关行改录 Alt+J：冲突已不存在——修前提示仍挂着，要等对手面板行下次录制或清空。
        // 捕获处理是同步的（写入 + 同步热键行），宿主回推之前就该撤下；假桥不回推新值，这里先同步断言
        press(overlay, 'KeyJ');
        assert.equal(overlay.value, 'Alt+J', '前提：整层开关行改录成功');
        assert.equal(msg(), '', '占用的那一行改掉后，「已被使用」提示没撤');
        assert.equal(opp.classList.contains('is-invalid'), false);
        // 宿主回推新值后仍无提示；等写入回包落定（待确认层清空），下一段按宿主值回显
        h.show(expertState({ hotkeyToggleOverlay: 'Alt+J', hotkeyPanelOpp: '' }));
        await flush();
        assert.equal(msg(), '');

        // ② 宿主回推：整层开关仍是 Alt+H 时再撞一次，随后宿主把它清空（别处改的），提示随这一帧撤下
        h.show(expertState({ hotkeyToggleOverlay: 'Alt+H', hotkeyPanelOpp: '' }));
        assert.equal(overlay.value, 'Alt+H', '前提：整层开关行按宿主值回显');
        press(opp, 'KeyH');
        await flush();
        assert.equal(msg(), dupText, '前提：第二次重复提示没出来');
        h.show(expertState({ hotkeyToggleOverlay: '', hotkeyPanelOpp: '' }));
        assert.equal(msg(), '', '宿主清空占用行后提示仍挂着');
        h.show(expertState());
      },
    );
  });
});
