/**
 * r7-ui-a（IR2 第二轮审阅 G / D 组）的主窗 DOM 用例（createMainApp + 假桥，真 index.html）。
 *
 * 覆盖：IR2-G-02（联网增强失败按 warn 计、并入「网络」一行）、IR2-G-03（模式开关一键开启模块，用户裁决）、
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
import {
  baseState,
  defaultSettings,
  fakeBridge,
  flush,
  ZH,
  type FakeBridge,
} from './fixtures/entry';
import type { AppSettings, AppState } from '../shared/contract/index.js';
import { UI_MODE_SHOW_KEYS, uiModeShowPatch } from '../shared/uiMode.js';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

/** appSettings 的导出面（与主窗同一个模块实例：ESM 缓存，不是第二次起入口） */
interface AppSettingsModule {
  expertActiveAnchors(s: AppSettings | undefined): string[];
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

/** 派发一次冒泡的普通事件（input / change）：取本窗口的 Event 构造器 */
function dispatch(ctx: DomContext, el: HTMLElement, type: string): void {
  const Ev = (
    ctx.window as unknown as { Event: new (type: string, init: { bubbles: boolean }) => unknown }
  ).Event;
  el.dispatchEvent(new Ev(type, { bubbles: true }) as never);
}

/** 行上的修复动作按钮文案 */
function rowActs(h: Harness, valueSel: string): string[] {
  const row = h.el(valueSel).closest('.kv');
  return [...(row?.querySelectorAll('.kv-act button') ?? [])].map((b) =>
    (b.textContent ?? '').trim(),
  );
}

/** 点行上的第 i 个修复动作 */
function clickRowAct(h: Harness, valueSel: string, i = 0): void {
  const btn = [...(h.el(valueSel).closest('.kv')?.querySelectorAll('.kv-act button') ?? [])][i];
  assert.ok(btn, `${valueSel} 行没有第 ${i + 1} 个动作`);
  (btn as unknown as HTMLElement).click();
}

test('主窗 r7-ui-a：热键确认 / 导入反馈 / 状态页判级与动作 / 引导 / 数据与备份 / 模式开关 / 托盘提示', async (t) => {
  await withDom(hostBodyHtml('index'), async (ctx) => {
    const h = await bootMain(ctx, baseState());

    await t.test(
      'IR2-G-07：清除热键的确认框点名是哪一行，7 行不再一律说「显示 / 隐藏悬浮层」',
      async () => {
        // 7 行都先录上各不相同的组合：没设置的行「清除」置灰、也不弹确认（IR2-E-37），
        // 出厂又不设任何全局热键（IR2-J-12）——空值场景测不到确认框
        h.show(
          baseState({
            settings: {
              uiMode: 'expert',
              hotkeyToggleOverlay: 'Alt+H',
              hotkeyToggleLock: 'Ctrl+Alt+L',
              hotkeyPanelDeck: 'Ctrl+Alt+1',
              hotkeyPanelOpp: 'Ctrl+Alt+2',
              hotkeyPanelBg: 'Ctrl+Alt+3',
              hotkeyPanelArena: 'Ctrl+Alt+4',
              hotkeyNextDeck: 'Ctrl+Alt+N',
            },
          }),
        );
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

    await t.test(
      'IR2-G-14：状态页 err 行都有修复动作；「了解原因」不复述行内；OBS 没连上不叫人去填密码',
      async () => {
        h.show(
          baseState({
            settings: { obsEnabled: true, twitchEnabled: true, httpOverlayEnabled: true },
            hs: {
              autoLaunchError: 'registry write denied',
              pendingMatchWrites: { retrying: 2, failed: 1, spillError: 'EACCES' },
              twitchAuthError: 'Login authentication failed',
              httpOverlayReady: false,
              obsConnected: false,
              loopHealth: { restarts: 3, loops: [] },
              logIngestError: 'catch-up degraded',
            },
            cardsDb: { status: 'error', error: 'bad json' },
            game: { localUnresolved: true },
          }),
        );
        // 审阅列出的无动作 err 行：每行至少一个去向
        assert.deepEqual(rowActs(h, '#st-autolaunch'), [ZH['act.goSettings']]);
        assert.deepEqual(rowActs(h, '#st-pending-matches'), [ZH['act.openDataDir']]);
        assert.deepEqual(rowActs(h, '#st-twitch'), [ZH['act.goSettings']]);
        assert.deepEqual(rowActs(h, '#st-http-overlay'), [ZH['act.goSettings']]);
        assert.deepEqual(rowActs(h, '#st-cards'), [ZH['act.retry']]);
        assert.deepEqual(rowActs(h, '#st-ingest'), [ZH['btn.exportDiagnostics']]);
        assert.deepEqual(rowActs(h, '#st-loops'), [ZH['btn.exportDiagnostics']]);
        // OBS 只是没连上：看地址，不是去填密码
        assert.deepEqual(rowActs(h, '#st-obs'), [ZH['act.checkObsAddress']]);

        // 动作真的有去处
        clickRowAct(h, '#st-pending-matches');
        await flush();
        assert.deepEqual(h.bridge.argsOf('openAppDir').at(-1), ['data']);
        clickRowAct(h, '#st-loops');
        await flush();
        assert.equal(h.bridge.argsOf('exportDiagnostics').length >= 1, true, '导出键没导出');
        const refreshes = h.bridge.argsOf('refreshCards').length;
        clickRowAct(h, '#st-cards');
        await flush();
        assert.equal(h.bridge.argsOf('refreshCards').length, refreshes + 1);

        // 「了解原因」给的是原因与去向，不是把行内那句再弹一遍
        clickRowAct(h, '#st-local-unresolved');
        const why = h.toasts().at(-1) ?? '';
        assert.notEqual(
          why,
          h.text('#st-local-unresolved'),
          '「了解原因」弹出与行内一字不差的句子',
        );
        assert.equal(why, ZH['status.localUnresolved.why']);

        // IR2-E-27：第一条 err 行没有对应设置行（日志摄入）时，结论条不补「去设置」
        h.show(baseState({ hs: { logIngestError: 'catch-up degraded' } }));
        const hero = [...h.ctx.document.querySelectorAll('.status-hero > .btn-row > button')].map(
          (b) => (b.textContent ?? '').trim(),
        );
        assert.ok(!hero.includes(ZH['act.goSettings']!), `结论条仍补了「去设置」：${hero}`);
        assert.equal(hero[0], ZH['btn.exportDiagnostics'], '结论条应复用该行的「导出诊断包」');

        // OBS 认证失败才「去填密码」；地址被拒去开远程开关
        h.show(
          baseState({
            settings: { obsEnabled: true },
            hs: { obsAuthError: 'auth', obsConnected: false },
          }),
        );
        assert.deepEqual(rowActs(h, '#st-obs'), [ZH['act.fillPassword']]);
        h.show(
          baseState({
            settings: { obsEnabled: true },
            hs: { obsRemoteBlocked: true, obsConnected: false },
          }),
        );
        assert.deepEqual(rowActs(h, '#st-obs'), [ZH['act.goSettings']]);
        clickRowAct(h, '#st-obs');
        await flush();
        assert.ok(h.el('#tab-settings').classList.contains('active'));
        h.tab('status');
        h.show(baseState({ settings: { obsEnabled: true }, hs: { obsConnected: true } }));
        assert.deepEqual(rowActs(h, '#st-obs'), [], '连上了就不给动作');
        h.show(baseState());
        h.ctx.document
          .querySelectorAll('#toast-host .toast')
          .forEach((n) => (n as unknown as HTMLElement).remove());
      },
    );

    await t.test(
      'IR2-G-02：一次断网（衍生关系 / 云统计 / 更新检查 + 侧车）不再记成「N 项错误」，同类合并为一行',
      async () => {
        // 与截图场景 err-offline 同构
        h.show(
          baseState({
            hs: {
              cloudStatsFetchedAt: undefined,
              cloudStatsStaleAt: 1_758_300_000_000,
              updateCheckError: 'network timeout',
              memReader: { attached: false, error: '侧车进程未响应（握手超时 5s）' },
            },
            cardsDb: {
              relatedError: {
                message: 'getaddrinfo ENOTFOUND api.hearthstonejson.com',
                page: 3,
                attempts: 4,
              },
            },
            cloud: { degraded: true } as never,
          }),
        );
        const pill = h.el('#health-pill');
        assert.equal(
          pill.classList.contains('err'),
          false,
          `侧栏胶囊仍是 err：${h.text('#health-pill .txt')}`,
        );
        assert.ok(pill.classList.contains('warn'));
        assert.ok(h.el('.status-hero').classList.contains('warn'));
        assert.doesNotMatch(h.text('#status-hero-lead'), /getaddrinfo|ENOTFOUND|timeout/);
        // 网络一行：三项联网增强同列一句，带【重试】（衍生关系走 refresh-cards）与【去设置】（代理）
        const net = h.el('#st-net-row');
        assert.equal(net.classList.contains('hidden'), false);
        assert.ok(net.classList.contains('warn'));
        const text = h.text('#st-net');
        for (const key of [
          'status.net.item.related',
          'status.net.item.cloud',
          'status.net.item.update',
        ])
          assert.ok(text.includes(ZH[key]!), `网络行没列出 ${key}：${text}`);
        assert.doesNotMatch(text, /getaddrinfo|timeout/, '正文不带宿主英文串');
        assert.match(h.el('#st-net').getAttribute('data-tip') ?? '', /getaddrinfo ENOTFOUND/);
        assert.deepEqual(rowActs(h, '#st-net'), [ZH['act.retry'], ZH['act.goSettings']]);
        // 原来各自判 err 的三行：衍生关系行并入、更新行收起、云统计行只指个去向（info，不计待处理）
        assert.equal(h.ctx.document.getElementById('st-related-row'), null);
        assert.ok(h.el('#st-update-row').classList.contains('hidden'));
        assert.ok(h.el('#st-cloud-row').classList.contains('info'));
        assert.equal(h.text('#st-cloud'), ZH['status.cloudStats.degraded']);
        // 内存读取出错：warn 且保留【重试】
        assert.ok(h.el('#st-mem-row').classList.contains('warn'));
        assert.deepEqual(rowActs(h, '#st-mem'), [ZH['act.retry']]);
        // 【去设置】落到代理那一行
        clickRowAct(h, '#st-net', 1);
        await flush();
        assert.ok(h.el('#tab-settings').classList.contains('active'));
        h.tab('status');
        h.show(baseState());
        assert.ok(h.el('#st-net-row').classList.contains('hidden'), '恢复后网络行收起');
      },
    );

    /** 引导卡第 n 步（1 起） */
    const step = (n: number): HTMLElement =>
      ([...h.ctx.document.querySelectorAll('#onboard-card .step')] as unknown as HTMLElement[])[
        n - 1
      ]!;
    const stepText = (n: number): string =>
      (step(n).querySelector('.state')?.textContent ?? '').trim();
    const stepAct = (n: number): string =>
      (step(n).querySelector('.act button')?.textContent ?? '').trim();

    await t.test(
      'IR2-G-12：总开关关着时预览键与第 4 步改为「启用并预览」、一次写两个键；只开关预览不算完成',
      async () => {
        const pending = { onboardingDone: false, onboardingStep: 0 };
        h.show(
          baseState({ settings: { ...pending, overlayEnabled: false, overlayPreview: false } }),
        );
        assert.equal(h.text('#btn-preview span'), ZH['btn.overlayPreview.enable']);
        assert.equal(stepText(4), ZH['onboard.hint.previewDisabled']);
        assert.equal(stepAct(4), ZH['onboard.act.previewEnable']);
        h.el('#btn-preview').click();
        await flush();
        assert.deepEqual(
          h.lastPatchWith('overlayPreview'),
          { overlayEnabled: true, overlayPreview: true },
          '总开关关着时应一次打开总开关并预览',
        );
        // 旧数据：总开关关着但预览残留 true，之后关掉预览——游戏里从没出现过，第 4 步不该打勾
        h.show(
          baseState({ settings: { ...pending, overlayEnabled: false, overlayPreview: true } }),
        );
        assert.equal(
          h.text('#btn-preview span'),
          ZH['btn.overlayPreview.enable'],
          '总开关关着时按钮不该翻成「关闭悬浮层预览」',
        );
        h.show(
          baseState({ settings: { ...pending, overlayEnabled: false, overlayPreview: false } }),
        );
        assert.equal(
          step(4).classList.contains('done'),
          false,
          '没见过任何悬浮层却算完成了第 4 步',
        );
        // 总开关开着：照常「预览悬浮层」、只翻预览
        h.show(baseState({ settings: { ...pending, overlayPreview: false } }));
        assert.equal(h.text('#btn-preview span'), ZH['btn.overlayPreview.off']);
        h.el('#btn-preview').click();
        await flush();
        assert.deepEqual(h.lastPatchWith('overlayPreview'), { overlayPreview: true });
        h.show(baseState());
      },
    );

    await t.test(
      'IR2-G-11：出厂第 5 步两项都不预选；引导卡展开时状态页只有一枚「我已重启」；第 1 / 3 步不复述状态行',
      () => {
        h.show(
          baseState({
            hs: { hsPath: undefined, logConfigChanged: true },
            cardsDb: { status: 'idle' },
            settings: { onboardingDone: false, onboardingStep: 0, uiMode: 'normal' },
          }),
        );
        const checked = (): string[] =>
          [...h.ctx.document.querySelectorAll('#onboard-ui-mode .seg-item')].map(
            (b) =>
              `${(b as unknown as HTMLElement).dataset.level}:${b.getAttribute('aria-checked')}`,
          );
        assert.deepEqual(checked(), ['normal:false', 'expert:false'], '出厂「普通」看着像已经选过');
        assert.equal(stepText(5), ZH['onboard.hint.uiModePick']);
        assert.notEqual(stepText(5), ZH['onboard.uiMode.normal']);
        // 同屏「我已重启」≤ 1 枚（第 2 步留着，日志配置行这期间不再挂）
        const restarted = [...h.ctx.document.querySelectorAll('#tab-status button')].filter((b) =>
          [ZH['act.restarted'], ZH['onboard.act.restarted']].includes((b.textContent ?? '').trim()),
        );
        assert.equal(restarted.length, 1, `同屏有 ${restarted.length} 个「我已重启」`);
        assert.equal(stepAct(2), ZH['onboard.act.restarted']);
        // 第 1 / 3 步说这一步要做什么，不与下方状态行逐字重复
        assert.equal(stepText(1), ZH['onboard.hint.hsPath']);
        assert.notEqual(stepText(1), h.text('#st-hspath'));
        assert.equal(stepText(3), ZH['onboard.hint.cards']);
        assert.notEqual(stepText(3), h.text('#st-cards'));
        // 选过档（onboardingStep 3 = 只选了档）之后才高亮当前档、写档名
        h.show(
          baseState({
            settings: { onboardingDone: false, onboardingStep: 3, uiMode: 'normal' },
          }),
        );
        assert.deepEqual(checked(), ['normal:true', 'expert:false']);
        assert.equal(stepText(5), ZH['onboard.uiMode.normal']);
        // 引导完成后，日志配置行恢复自己的「我已重启」
        h.show(baseState({ hs: { logConfigChanged: true } }));
        assert.deepEqual(rowActs(h, '#st-logconfig'), [ZH['act.restarted']]);
        h.show(baseState());
      },
    );

    await t.test(
      'IR2-G-05：普通模式设置页同一行可达备份 / 恢复 / 打开备份目录；战绩页页头不再有备份（用户裁决）；备份成功说出目录；备份与恢复图标不同',
      async () => {
        h.show(baseState({ settings: { uiMode: 'normal' } }));
        h.tab('settings');
        const row = h.el('#settings-normal #set-data-backup-row');
        assert.deepEqual(
          [...row.querySelectorAll('button')].map((b) => b.id),
          ['btn-settings-backup', 'btn-settings-restore', 'btn-settings-open-backups'],
          '三枚按钮应同处「数据与备份」一行',
        );
        const iconOf = (sel: string): string =>
          h.el(sel).querySelector('use')?.getAttribute('href') ?? '';
        // 用户裁决：备份 / 恢复只留设置页——战绩页页头只剩导出与分享
        assert.equal(h.ctx.document.getElementById('btn-backup'), null, '战绩页页头仍有备份按钮');
        assert.deepEqual(
          [...h.ctx.document.querySelectorAll('#tab-matches .page-tools button')].map((b) => b.id),
          ['btn-export-csv', 'btn-share-image'],
          '战绩页页头只该留导出与分享',
        );
        assert.notEqual(iconOf('#btn-settings-backup'), iconOf('#btn-settings-restore'));
        // 状态页结论条也不再放「打开备份目录 / 从备份恢复」（同一裁决：只留设置页）
        assert.equal(
          h.ctx.document.getElementById('btn-open-backups'),
          null,
          '状态页仍有打开备份目录',
        );
        assert.equal(
          h.ctx.document.getElementById('btn-restore-data'),
          null,
          '状态页仍有从备份恢复',
        );

        const dir = 'C:\\Users\\me\\AppData\\Roaming\\HearthMate\\backups\\hearthmate-backup-2026';
        h.bridge.reply('backupData', () =>
          Promise.resolve({ ok: true, copied: ['matches.json', 'settings.json'], path: dir }),
        );
        h.el('#btn-settings-backup').click();
        await flush();
        assert.equal(h.bridge.argsOf('backupData').length, 1);
        const saved = h.toasts().at(-1) ?? '';
        assert.equal(
          saved,
          fill(ZH['matches.backup.ok']!, { n: 2, path: dir }),
          '备份结果没说存在哪',
        );
        const action = h.ctx.document.querySelector(
          '#toast-host .toast:last-child button.action',
        ) as unknown as HTMLElement | null;
        assert.equal((action?.textContent ?? '').trim(), ZH['btn.openBackups']);
        const opens = h.bridge.argsOf('openBackupsDir').length;
        action!.click();
        await flush();
        assert.equal(h.bridge.argsOf('openBackupsDir').length, opens + 1, '「打开备份目录」没打开');

        h.el('#btn-settings-restore').click();
        await flush();
        assert.equal(h.bridge.argsOf('restoreData').length, 1, '「从备份恢复」没走恢复');
        h.el('#btn-settings-open-backups').click();
        await flush();
        assert.equal(h.bridge.argsOf('openBackupsDir').length, opens + 2);
        h.tab('status');
        h.show(baseState());
        h.ctx.document
          .querySelectorAll('#toast-host .toast')
          .forEach((n) => (n as unknown as HTMLElement).remove());
      },
    );

    await t.test(
      'IR2-G-06：按状态页 / 确认框的叫法在设置页搜得到对应行；状态行与设置行同一个词；竞技场提示点名的就是设置行',
      () => {
        h.show(baseState({ settings: { uiMode: 'expert' } }));
        h.tab('settings');
        const search = h.el('#settings-search') as unknown as HTMLElement & { value: string };
        const hits = (q: string): string[] => {
          search.value = q;
          dispatch(h.ctx, search, 'input');
          return [...h.ctx.document.querySelectorAll('.settings-fold .setting-row')]
            .filter((r) => !r.classList.contains('hidden') && !r.closest('.hidden'))
            .map((r) => r.querySelector('input, select')?.id ?? '');
        };
        // 审阅实测：「侧车 / 云端数据 / 快捷键」三个词在设置页都是 0 命中
        assert.ok(hits('侧车').includes('set-memory-reader'), '搜「侧车」找不到内存读取那一行');
        assert.ok(hits('云端数据').includes('set-cloud-stats'), '搜「云端数据」找不到云统计那一行');
        const hotkeys = hits('快捷键');
        for (const id of ['set-hotkey', 'set-hotkey-lock', 'set-hotkey-next-deck'])
          assert.ok(hotkeys.includes(id), `搜「快捷键」找不到 #${id}：${hotkeys}`);
        assert.ok(hits('').length > hotkeys.length, '清空搜索后应全部回来');

        // 状态行标签与设置行标签取同一个词
        assert.ok(ZH['settings.memoryReader']!.includes(ZH['status.memReader']!));
        assert.equal(ZH['status.cloudStats'], ZH['settings.cloudStats']);
        // 面向用户的文案里不再有「侧车」（只剩设置页的搜索别名）
        const sidecar = Object.entries(ZH).filter(
          ([k, v]) => v.includes('侧车') && !k.endsWith('.keywords'),
        );
        assert.deepEqual(sidecar, [], '仍有面向用户的「侧车」');
        // 竞技场提示引号里的名字 == 设置行标签（取标签本身，改名也跟着走）
        assert.match(ZH['arena.offerNeedMemory']!, /\{name\}/);
        h.tab('status');
        h.show(baseState());
      },
    );

    await t.test(
      'IR2-G-03（用户裁决：恢复一键开启）：切专家一键打开全部模块 / 计数器，切普通回到普通口径；被改写的逐项设置进「恢复上次设置」；引导第 5 步首次选档同口径',
      async () => {
        const base = defaultSettings();
        const counterModes: AppSettings['counterModes'] = {
          ...base.counterModes,
          spells: { mine: 'never', opp: 'always' },
        };
        const tuned: Partial<AppSettings> = {
          showTimer: false,
          showEffects: true,
          showCounters: true,
          counterModes,
        };
        let s: AppSettings = { ...base, onboardingDone: true, uiMode: 'expert', ...tuned };
        h.show(baseState({ settings: s }));
        h.tab('settings');
        const box = h.el('#set-ui-mode') as unknown as HTMLElement & { checked: boolean };
        // 每一步都像宿主一样把补丁合并回 state 再推一帧
        const toggle = async (expert: boolean): Promise<Record<string, unknown>> => {
          box.checked = expert;
          dispatch(h.ctx, box, 'change');
          await flush();
          const patch = h.lastPatchWith('uiMode')!;
          s = { ...s, ...(patch as Partial<AppSettings>) };
          h.show(baseState({ settings: s }));
          return patch;
        };
        type Slot = { mode?: Record<string, unknown> };

        // 专家 → 普通：模块开关回到普通口径（uiModeShowPatch('normal')），计数器表一律 auto
        const toNormal = await toggle(false);
        assert.equal(toNormal.uiMode, 'normal');
        for (const [key, on] of Object.entries(uiModeShowPatch('normal')))
          assert.equal(toNormal[key], on, `切普通没把 ${key} 放回普通口径`);
        assert.equal(s.showEffects, false);
        assert.equal(s.showCounters, false);
        assert.equal(s.showTimer, true);
        assert.deepEqual(s.counterModes.spells, { mine: 'auto', opp: 'auto' });
        // 接受覆盖逐项设置，但被改写的旧值进「恢复上次设置」的 mode 快照
        const snapNormal = JSON.parse(String(toNormal.prevSettingsSnapshot)) as Slot;
        assert.equal(snapNormal.mode?.showTimer, false, '快照没存切换前的回合计时');
        assert.deepEqual(
          (snapNormal.mode?.counterModes as AppSettings['counterModes']).spells,
          { mine: 'never', opp: 'always' },
          '快照没存切换前的计数器表',
        );

        // 普通 → 专家：一键打开 12 个模块（持续物 / 入场顺序 / 发现助手 / 计数器在内），计数器 auto 抬成 always
        const toExpert = await toggle(true);
        assert.equal(toExpert.uiMode, 'expert');
        for (const key of UI_MODE_SHOW_KEYS)
          assert.equal(toExpert[key], true, `切专家没有一键打开 ${key}`);
        assert.equal(s.counterModes.spells.mine, 'always');

        // 「恢复上次设置」退回最近一次切换前的整组值（普通态），模块键一并退回
        const restore = h.el('#btn-restore-prev') as unknown as HTMLElement & { disabled: boolean };
        assert.equal(restore.disabled, false);
        restore.click();
        await flush();
        const back = h.lastPatchWith('uiMode')!;
        assert.equal(back.uiMode, 'normal');
        assert.equal(back.showEffects, false, '恢复上次设置没退回模块开关');
        assert.ok('counterModes' in back, '恢复上次设置没退回计数器表');
        h.tab('status');

        // 引导第 5 步首次选档：同一份补丁（模块开关 + 计数器表）+ onboardingStep + mode 快照（回到 r7 前口径）
        h.show(
          baseState({
            settings: { ...base, onboardingDone: false, onboardingStep: 0, uiMode: 'normal' },
          }),
        );
        (h.el('#onboard-ui-mode [data-level="expert"]') as unknown as HTMLElement).click();
        await flush();
        const step5 = h.lastPatchWith('onboardingStep')!;
        assert.equal(step5.uiMode, 'expert');
        for (const key of ['showEffects', 'showPlayOrder', 'showDiscover', 'showCounters'])
          assert.equal(step5[key], true, `引导选专家没有一键打开 ${key}`);
        assert.ok('counterModes' in step5, '引导选专家没带计数器表');
        const snapStep5 = JSON.parse(String(step5.prevSettingsSnapshot)) as Slot;
        assert.equal(snapStep5.mode?.showEffects, false, '引导选档没存切换前的模块开关');
        h.show(baseState());
      },
    );

    await t.test(
      'IR2-D-13：普通模式下专家专属设置偏离出厂值时，平铺页露出「有 N 项专家设置正在生效 · 查看」',
      async () => {
        const mod = await importRenderer<AppSettingsModule>('appSettings.js');
        // 表里的出厂值与 Rust 缺省一致：出厂设置一项都不算「正在生效」
        assert.deepEqual(mod.expertActiveAnchors(defaultSettings()), []);

        h.show(baseState({ settings: { uiMode: 'normal' } }));
        h.tab('settings');
        assert.equal(
          h.ctx.document.querySelector('#settings-normal #set-expert-active'),
          null,
          '没有偏离出厂值时不该出这一行',
        );
        // 审阅场景：专家模式开过独立面板窗、主播模式，重看引导选了「普通」
        h.show(
          baseState({ settings: { uiMode: 'normal', extraWindows: true, streamerMode: true } }),
        );
        const row = h.el('#settings-normal #set-expert-active');
        assert.equal(row.classList.contains('hidden'), false);
        assert.equal(
          (row.querySelector('.hnt')?.textContent ?? '').trim(),
          fill(ZH['settings.expertActive.hint']!, {
            n: 2,
            names: `${ZH['settings.extraWindows']}${ZH['list.sep']}${ZH['settings.streamerMode']}`,
          }),
        );
        // 「查看」：就地露出这些行（普通模式下它们所在的折叠组整体收着）
        const extra = (): HTMLElement =>
          h.el('#set-extra-windows').closest('.setting-row') as unknown as HTMLElement;
        assert.ok(extra().closest('.hidden'), '前提：普通模式下独立面板窗那一行不可见');
        h.el('#btn-expert-active-view').click();
        await flush();
        assert.equal(extra().closest('.hidden'), null, '「查看」没把独立面板窗那一行露出来');
        assert.equal(h.el('#set-streamer-mode').closest('.hidden'), null);
        // 关回出厂值：这一行撤掉；切到专家模式时本来就不出
        h.show(baseState({ settings: { uiMode: 'normal' } }));
        assert.equal(
          h.ctx.document.getElementById('set-expert-active')?.isConnected ?? false,
          false,
        );
        h.show(baseState({ settings: { uiMode: 'expert', extraWindows: true } }));
        assert.equal(
          h.ctx.document.getElementById('set-expert-active')?.isConnected ?? false,
          false,
        );
        h.tab('status');
        h.show(baseState());
      },
    );

    await t.test(
      'IR2-G-13：第一次关窗被拦成藏进托盘时给一条常驻提示（带「去设置」），之后不再提示',
      async () => {
        // happy-dom 窗口的 localStorage（withDom 搬到了全局上）；类型按用到的两个方法写，不依赖 DOM lib
        const store = (
          globalThis as unknown as {
            localStorage: { getItem(k: string): string | null; removeItem(k: string): void };
          }
        ).localStorage;
        store.removeItem('hm.trayHintShown');
        h.ctx.document
          .querySelectorAll('#toast-host .toast')
          .forEach((n) => (n as unknown as HTMLElement).remove());
        h.bridge.emit('onMainHiddenToTray', true);
        const want = fill(ZH['tray.hint.stillRunning']!, {
          quit: ZH['tray.quit']!,
          setting: ZH['settings.tray']!,
        });
        assert.deepEqual(h.toasts(), [want], '第一次藏进托盘没有任何提示');
        const toastEl = h.el('#toast-host .toast');
        assert.ok(toastEl.querySelector('button.close'), '窗口此刻已隐藏，提示必须常驻到下次露面');
        assert.equal(store.getItem('hm.trayHintShown'), '1', '已提示过没落本机记录');
        // 之后每次关窗都不再提示
        h.bridge.emit('onMainHiddenToTray', true);
        assert.equal(h.toasts().length, 1);
        // 「去设置」直达「关闭窗口时最小化到托盘」那一行
        (toastEl.querySelector('button.action') as unknown as HTMLElement).click();
        await flush();
        assert.ok(h.el('#tab-settings').classList.contains('active'));
        h.tab('status');
      },
    );

    await flush();
  });
});
