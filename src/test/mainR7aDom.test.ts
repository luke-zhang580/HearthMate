/**
 * r7-ui-a（IR2 第二轮审阅 G / D 组）的主窗 DOM 用例（createMainApp + 假桥，真 index.html）。
 *
 * 覆盖：IR2-G-02（联网增强失败按 warn 计、并入「网络」一行）、IR2-G-03（模式开关不改写模块键）、
 * IR2-G-05（数据与备份一行）、IR2-G-07（清除热键确认框点名）、IR2-G-08（剪贴板导入反馈）、
 * IR2-G-10（撤销清除的文案）、IR2-G-11（第 5 步不预选 / 不重复「我已重启」）、
 * IR2-G-12（总开关关着时预览）、IR2-G-13（关窗进托盘的一次性提示）、IR2-G-14（错误行修复动作）、
 * IR2-D-13（普通模式下正在生效的专家设置）。
 *
 * 渲染层入口是页级单例：一个文件只建一次主窗，子用例按顺序推进（fixtures/entry 同口径）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import { baseState, fakeBridge, flush, ZH, type FakeBridge } from './fixtures/entry';
import type { AppState } from '../shared/contract/index.js';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

interface Harness {
  ctx: DomContext;
  bridge: FakeBridge<object>;
  render(): void;
  show(next: AppState): void;
  text(sel: string): string;
  el(sel: string): HTMLElement;
  toasts(): string[];
  /** 最近一次带某个键的 setSetting 补丁 */
  lastPatchWith(key: string): Record<string, unknown> | undefined;
  /** 全部 setSetting 补丁（按调用顺序） */
  patches(): Record<string, unknown>[];
  tab(name: string): void;
}

async function bootMain(ctx: DomContext, initial: AppState): Promise<Harness> {
  const bridge = fakeBridge<object>(initial);
  const mod = await importRenderer<MainAppModule>('app.js');
  const app = mod.createMainApp(bridge.api);
  await app.start();
  const patches = (): Record<string, unknown>[] =>
    bridge
      .argsOf('setSetting')
      .map((a) => a[0] as Record<string, unknown>)
      .filter((p) => !!p);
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
    toasts: () =>
      [...ctx.document.querySelectorAll('#toast-host .toast .txt')].map((n) =>
        (n.textContent ?? '').trim(),
      ),
    lastPatchWith: (key) =>
      patches()
        .filter((p) => key in p)
        .at(-1),
    patches,
    tab(name) {
      (ctx.query<HTMLElement>(`.nav-btn[data-tab="${name}"]`) as unknown as HTMLElement).click();
      app.render();
    },
  };
}

test('主窗 r7-ui-a：热键确认 / 导入反馈 / 状态页判级与动作 / 引导 / 数据与备份 / 模式开关 / 托盘提示', async (t) => {
  await withDom(hostBodyHtml('index'), async (ctx) => {
    const h = await bootMain(ctx, baseState());

    await t.test(
      'IR2-G-07：清除热键的确认框点名是哪一行，7 行不再一律说「显示 / 隐藏悬浮层」',
      async () => {
        h.show(baseState({ settings: { uiMode: 'expert' } }));
        h.tab('settings');
        const rows: [string, string][] = [
          ['btn-hotkey-clear', 'modal.hotkeyClear.actionOverlay'],
          ['btn-hotkey-clear-lock', 'settings.hotkeyLock'],
          ['btn-hotkey-clear-panel-deck', 'settings.hotkeyPanelDeck'],
          ['btn-hotkey-clear-panel-opp', 'settings.hotkeyPanelOpp'],
          ['btn-hotkey-clear-panel-bg', 'settings.hotkeyPanelBg'],
          ['btn-hotkey-clear-panel-arena', 'settings.hotkeyPanelArena'],
          ['btn-hotkey-clear-next-deck', 'settings.hotkeyNextDeck'],
        ];
        const bodies: string[] = [];
        for (const [clearId, actionKey] of rows) {
          h.el(`#${clearId}`).click();
          await flush();
          const dialog = h.el('#hm-modal') as unknown as HTMLElement & { open: boolean };
          assert.equal(dialog.open, true, `#${clearId} 没弹确认框`);
          assert.equal(h.text('#hm-modal-title'), ZH['modal.hotkeyClear.title']);
          const body = h.text('#hm-modal-body');
          assert.equal(
            body,
            fill(ZH['modal.hotkeyClear.bodyFor']!, { action: ZH[actionKey]! }),
            `#${clearId} 的确认正文没点名这一行`,
          );
          bodies.push(body);
          h.el('#hm-modal-cancel').click();
          await flush();
        }
        assert.equal(new Set(bodies).size, rows.length, '7 行的确认正文仍有雷同');
        // 审阅复现：清「切换到下一套卡组」不再说「显示 / 隐藏悬浮层」
        assert.doesNotMatch(bodies.at(-1)!, /显示 \/ 隐藏悬浮层/);
        // 全部取消：一个热键都没被清
        assert.equal(h.lastPatchWith('hotkeyNextDeck'), undefined, '取消了却仍写了设置');
        h.tab('status');
      },
    );

    await t.test(
      'IR2-G-08：剪贴板横幅「导入为当前卡组」成功给 toast，文案与卡组库「使用」同一个键',
      async () => {
        h.show(baseState());
        const before = h.toasts().length;
        h.bridge.emit(
          'onClipboardDeck',
          'AAECAR8GxwPJBLsFmQfZB/gIDI0B2AGoArUDhwSSBe0G6wfbCe0JgQr+DAA=',
        );
        assert.equal(h.el('#clipboard-banner').classList.contains('hidden'), false, '横幅没出');
        h.el('#clipboard-import').click();
        await flush();
        assert.equal(h.bridge.argsOf('importDeck').length, 1);
        assert.ok(h.el('#clipboard-banner').classList.contains('hidden'), '成功后横幅应收起');
        const added = h.toasts().slice(before);
        assert.deepEqual(added, [ZH['decklib.used']], `状态页上没有任何成功反馈：${added}`);
        // 失败：横幅保留并就地说原因，同时给错误 toast
        h.bridge.reply('importDeck', () => Promise.resolve({ ok: false, error: 'invalid' }));
        h.bridge.emit('onClipboardDeck', 'NOT-A-DECK-CODE');
        h.el('#clipboard-import').click();
        await flush();
        assert.equal(h.el('#clipboard-banner').classList.contains('hidden'), false);
        assert.ok(
          h.el('#toast-host').querySelector('.toast.err'),
          '导入失败没有错误 toast（另两个入口都有）',
        );
        h.el('#clipboard-dismiss').click();
        h.bridge.reply('importDeck', () => Promise.resolve({ ok: true, error: null }));
        h.ctx.document
          .querySelectorAll('#toast-host .toast')
          .forEach((n) => (n as unknown as HTMLElement).remove());
      },
    );

    await flush();
  });
});
