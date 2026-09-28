/**
 * r7-ui-b（IR2 第二轮审阅：主窗行为 / 文案 / 术语 / 跨页信息架构）的主窗 DOM 用例。
 * createMainApp + 假桥 + 真 index.html。
 *
 * 覆盖：IR2-E-14（设置页分组导航高亮）、E-15（清除对手卡组置灰）、E-16（结论条按目标去重 / 首启旅程
 * 不复述）、E-18（严重度口径）、E-33（外观画廊选中项滚入可视区）、E-35（系统错误原文不上屏）、
 * E-36（卡组库空态）、E-37（热键行）、E-38（首启第 5 步说明）、E-41（清除战绩结果只写一处）、
 * G-15（更新源未配置 / 检查失败）、G-16（「本版本新增」按版本）、G-17（代理地址联动）、G-18（图标语义）、
 * G-19（下拉菜单收起）、G-21（状态页噪音）、G-22（热键本应用内重复）、G-23（悬浮层大小归悬浮层组）、
 * G-25（两类快照互不覆盖）。
 *
 * 渲染层入口是页级单例：一个文件只建一次主窗，子用例按顺序推进（每条结束把 state 推回基态）。
 * 设置页导航的 IntersectionObserver 换成可控的替身（建主窗之前装上），好复现「滚动途中观察回调
 * 把高亮改回别组」。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { Element, HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import { baseState, EN, fakeBridge, flush, ZH, type FakeBridge } from './fixtures/entry';
import type { AppSettings, AppState } from '../shared/contract/index.js';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

/** 可点 / 可置灰的控件（happy-dom 的 HTMLElement 类型上没有这几个属性） */
type Control = HTMLElement & { disabled: boolean; value: string; placeholder: string };

interface Harness {
  ctx: DomContext;
  bridge: FakeBridge<object>;
  render(): void;
  show(next: AppState): void;
  text(sel: string): string;
  el(sel: string): HTMLElement;
  ctl(sel: string): Control;
  lastToast(): string;
  /** 最近一次带某个键的 setSetting 补丁 */
  lastPatchWith(key: string): Record<string, unknown> | undefined;
  /** 执行 fn 之后新增的 setSetting 补丁 */
  patchesAfter(fn: () => void): Promise<Record<string, unknown>[]>;
}

async function bootMain(ctx: DomContext, initial: AppState): Promise<Harness> {
  const bridge = fakeBridge<object>(initial);
  const mod = await importRenderer<MainAppModule>('app.js');
  const app = mod.createMainApp(bridge.api);
  await app.start();
  const patches = (): Record<string, unknown>[] =>
    bridge.argsOf('setSetting').map((a) => a[0] as Record<string, unknown>);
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
    lastPatchWith: (key) =>
      patches()
        .filter((p) => p && key in p)
        .at(-1),
    async patchesAfter(fn) {
      const before = patches().length;
      fn();
      await flush();
      return patches().slice(before);
    },
  };
}

/** 专家模式基态（设置页七个折叠组都在）；settings 浅合并 */
function expertState(
  settings: Partial<AppSettings> = {},
  hs: Partial<AppState['hs']> = {},
): AppState {
  return baseState({ settings: { uiMode: 'expert', overlayEnabled: true, ...settings }, hs });
}

/** 本窗口的事件构造器（happy-dom 与 Node 的同名全局不是一个） */
interface WindowEvents {
  Event: new (type: string, init?: { bubbles?: boolean }) => unknown;
  KeyboardEvent: new (
    type: string,
    init?: { key?: string; code?: string; altKey?: boolean; bubbles?: boolean },
  ) => unknown;
}

function events(ctx: DomContext): WindowEvents {
  return ctx.window as unknown as WindowEvents;
}

/** 可控的 IntersectionObserver 替身：记下回调与观察目标，用例自己决定什么时候回调 */
interface FakeIo {
  readonly cb: (entries: unknown[]) => void;
  readonly targets: unknown[];
}

function installFakeIo(): FakeIo[] {
  const made: FakeIo[] = [];
  class FakeIntersectionObserver implements FakeIo {
    readonly targets: unknown[] = [];
    constructor(readonly cb: (entries: unknown[]) => void) {
      made.push(this);
    }
    observe(el: unknown): void {
      this.targets.push(el);
    }
    unobserve(): void {}
    disconnect(): void {}
    takeRecords(): unknown[] {
      return [];
    }
  }
  Object.defineProperty(globalThis, 'IntersectionObserver', {
    value: FakeIntersectionObserver,
    configurable: true,
    writable: true,
  });
  return made;
}

/** 给实例定义一个数值属性（量 DOM 布局用；happy-dom 不做布局）。写入忽略：别的代码复位滚动时不抛 */
function defineNumber(el: object, key: string, value: number): void {
  Object.defineProperty(el, key, { configurable: true, get: () => value, set: () => {} });
}

const label = (b: Element | null | undefined): string => (b?.textContent ?? '').trim();

test('r7-ui-b 主窗：状态页口径 / 结论条 / 图标 / 设置页交互 / 空态 / 下拉菜单', async (t) => {
  await withDom(hostBodyHtml('index'), async (ctx) => {
    const ios = installFakeIo();
    const h = await bootMain(ctx, baseState());
    const doc = ctx.document;

    /* ───────────── 静态结构 ───────────── */

    await t.test('IR2-G-18：语言切换用地球图标；应用内弹窗不用外链图标；备份与恢复图标不同', () => {
      const icon = (sel: string): string => h.el(`${sel} use`).getAttribute('href') ?? '';
      assert.equal(icon('#btn-lang-quick'), '#i-globe', '侧栏语言切换仍是「外链」图标');
      assert.notEqual(
        icon('#btn-update-view'),
        '#i-external',
        '「查看更新」打开的是应用内「关于」',
      );
      assert.notEqual(icon('#btn-restore-doc'), '#i-external', '「查看恢复说明」是应用内说明框');
      // 备份按钮只留设置页「数据与备份」一行（IR2-G-05 用户裁决）
      assert.notEqual(
        icon('#btn-settings-backup'),
        icon('#btn-settings-restore'),
        '备份与恢复同一图标',
      );
      assert.equal(icon('#btn-settings-backup'), icon('#btn-export-csv'), '备份是写出，与导出同向');
    });

    await t.test('IR2-E-36：卡组库空态只留一句说明 + 一颗按钮；名称占位是示例值', () => {
      assert.equal(doc.querySelector('#decklib-empty .desc'), null, '空态仍有同义副标');
      assert.equal(doc.querySelectorAll('#decklib-empty button').length, 1);
      assert.equal(doc.getElementById('btn-decklib-empty-save-current'), null);
      for (const dict of [ZH, EN]) {
        assert.notEqual(dict['decklib.namePlaceholder'], dict['decklib.name'], '标签与占位同文');
        assert.notEqual(dict['decklib.empty'], undefined);
      }
    });

    await t.test('IR2-E-38：首启第 5 步两句说明带选项名前缀，对得上「普通 / 专家」', () => {
      const helps = [...doc.querySelectorAll('#onboard-card .seg-help p')].map(label);
      assert.equal(helps.length, 2);
      assert.ok(helps[0]!.startsWith(ZH['onboard.uiMode.normal']!), helps[0]);
      assert.ok(helps[1]!.startsWith(ZH['onboard.uiMode.expert']!), helps[1]);
      assert.ok(EN['onboard.uiMode.normalDesc']!.startsWith(EN['onboard.uiMode.normal']!));
      assert.ok(EN['onboard.uiMode.expertDesc']!.startsWith(EN['onboard.uiMode.expert']!));
    });

    /* ───────────── 状态页 ───────────── */

    await t.test('IR2-E-15：没导入过对手卡组时「清除对手卡组」置灰，导入后可点', () => {
      const clearOpp = (): Control => h.ctl('#btn-clear-opp');
      h.show(baseState());
      assert.equal(clearOpp().disabled, true, '没有可清的对手卡组，按钮仍可点');
      h.show(baseState({ opp: { ...baseState().opp, deckImported: true } }));
      assert.equal(clearOpp().disabled, false);
      h.show(baseState());
      assert.equal(clearOpp().disabled, true);
    });

    await t.test('IR2-E-16：结论条按目标去重；首启旅程展开时不复述旅程已列出的行', () => {
      const heroFixes = (): string[] =>
        [...doc.querySelectorAll('.status-hero [data-hero-fix]')].map(label);
      // 未找到炉石：行动作「手动指定」就是去设置页安装目录行，不再并排一颗同去处的「去设置」
      h.show(baseState({ hs: { hsPath: undefined } }));
      assert.deepEqual(heroFixes(), [ZH['act.manualPath']]);
      // 首启旅程展开 + 同一个错误：旅程卡与状态行各一颗，结论条不再第三次复述
      h.show(
        baseState({
          hs: { hsPath: undefined },
          settings: { onboardingDone: false, onboardingStep: 0 },
        }),
      );
      assert.deepEqual(heroFixes(), [], '旅程卡已给出修复按钮，结论条又挂一遍');
      assert.equal(h.text('#status-hero-lead'), fill(ZH['status.hero.journey']!, { n: 2 }));
      assert.equal(h.text('.readiness .txt'), fill(ZH['status.readiness']!, { n: 2 }));
      const pickers = [...doc.querySelectorAll('#tab-status button')].filter((b) =>
        [ZH['act.manualPath'], ZH['onboard.act.manualPath']].includes(label(b)),
      );
      assert.ok(pickers.length <= 2, `一屏 ${pickers.length} 颗「手动指定」`);
      // 旅程之外的错误照常复述
      h.show(
        baseState({
          hs: {
            hsPath: undefined,
            hsWindow: {
              client: { x: 0, y: 0, width: 1920, height: 1080 },
              foreground: true,
              minimized: false,
              mode: 'fullscreen',
              updatedAt: 1_758_600_000_000,
            },
          },
          settings: { onboardingDone: false, onboardingStep: 0 },
        }),
      );
      assert.ok(
        h.text('#status-hero-lead').includes(ZH['status.hsWindow.fullscreen']!),
        h.text('#status-hero-lead'),
      );
      h.show(baseState());
      assert.equal(h.text('#status-hero-lead'), ZH['status.hero.ok']);
    });

    await t.test(
      'IR2-E-18：进行中记 info、数据降级 warn；组头分「错误 / 待处理」；warn 先于 unknown 复述',
      () => {
        const rowOf = (sel: string): HTMLElement =>
          h.el(sel).closest('.kv') as unknown as HTMLElement;
        const groupHead = (sel: string): string =>
          label(h.el(sel).closest('.st-group')?.querySelector(':scope > h2 .normal'));
        // 卡库首次下载：进行中，不计入
        h.show(
          baseState({
            cardsDb: { status: 'downloading', downloadedBytes: 1000, totalBytes: 4000 },
          }),
        );
        assert.ok(rowOf('#st-cards').classList.contains('info'), '下载中不该计入待处理');
        assert.ok(h.el('.status-hero').classList.contains('ok'));
        // 卡库落后于游戏且连不上数据源：数据降级，warn，结论条复述这一行
        h.show(baseState({ cardsDb: { status: 'ready', gameBuild: 999_999, build: 1 } }));
        assert.ok(rowOf('#st-cards').classList.contains('warn'), '落后且连不上被当成一切正常');
        assert.ok(h.el('.status-hero').classList.contains('warn'));
        const cardsRow = label(rowOf('#st-cards').querySelector('.k'));
        assert.equal(
          h.text('#status-hero-lead'),
          fill(ZH['status.hero.errRow']!, { row: cardsRow, reason: h.text('#st-cards') }),
        );
        assert.equal(groupHead('#st-cards'), fill(ZH['status.health.pending']!, { n: 1 }));
        // 两条错误在同一组：组头写「2 项错误」，不再与待处理同一个说法
        h.show(baseState({ hs: { hsPath: undefined, logConfigError: 'EPERM' } }));
        assert.equal(groupHead('#st-hspath'), fill(ZH['status.health.errors']!, { n: 2 }));
        // warn（日志配置需重启）+ unknown（本地玩家未识别）：先复述 warn，带总数
        h.show(baseState({ hs: { logConfigChanged: true }, game: { localUnresolved: true } }));
        assert.equal(
          h.text('#status-hero-lead'),
          fill(ZH['status.hero.warnRows']!, {
            row: label(rowOf('#st-logconfig').querySelector('.k')),
            reason: ZH['logConfig.changed']!,
            n: 2,
          }),
        );
        h.show(baseState());
      },
    );

    await t.test(
      'IR2-E-35：EPERM / getaddrinfo / 完整路径不上屏，换成短因，原文进悬停',
      async () => {
        h.show(
          baseState({
            hs: {
              logConfigError: "EPERM: operation not permitted, open 'C:\\Users\\me\\log.config'",
            },
          }),
        );
        const lead = h.text('#status-hero-lead');
        assert.doesNotMatch(lead, /E[A-Z]{3,}:/, lead);
        assert.doesNotMatch(h.text('#st-logconfig'), /EPERM|C:\\/);
        assert.ok(h.text('#st-logconfig').includes(ZH['err.kind.perm']!), h.text('#st-logconfig'));
        assert.ok((h.el('#st-logconfig').getAttribute('data-tip') ?? '').includes('EPERM'));

        h.show(
          baseState({
            cardsDb: { relatedError: { message: 'getaddrinfo ENOTFOUND api.example.com' } },
          }),
        );
        // 不绑定具体哪一行：并行包 r7-ui-a（IR2-G-02）把衍生关系并进「网络」一行——任何露着的状态行
        // 与结论条都不得出现宿主原文
        const shown = [...doc.querySelectorAll('#tab-status .kv:not(.hidden) .v')]
          .map(label)
          .join('\n');
        assert.doesNotMatch(shown, /getaddrinfo|ENOTFOUND/, shown);
        assert.doesNotMatch(h.text('#status-hero-lead'), /getaddrinfo|ENOTFOUND/);
        const related = doc.getElementById('st-related') as unknown as HTMLElement | null;
        if (related && !related.closest('.hidden')) {
          assert.ok(label(related).includes(ZH['err.kind.net']!), label(related));
          assert.ok((related.getAttribute('data-tip') ?? '').includes('getaddrinfo'));
        }

        h.show(
          baseState({
            hs: {
              storeIssues: [
                { store: 'matches', kind: 'persist-failed', ts: 1, detail: 'disk full' },
              ],
            },
          }),
        );
        assert.doesNotMatch(h.text('#st-store'), /disk full/, h.text('#st-store'));
        assert.ok(h.text('#st-store').includes(ZH['err.kind.disk']!));

        h.show(
          baseState({
            hs: {
              restoreNotice: {
                kind: 'failed',
                files: 0,
                attempts: 2,
                ts: 424_242,
                error: 'EBUSY: resource busy or locked, rename matches.json',
              },
            },
          }),
        );
        await flush();
        assert.doesNotMatch(h.lastToast(), /EBUSY/, h.lastToast());
        assert.ok(h.lastToast().includes(ZH['err.kind.busy']!), h.lastToast());
        h.show(baseState());
      },
    );

    await t.test('IR2-G-15：更新检查失败不按 err 计，不把结论条与侧栏胶囊染红', () => {
      h.show(baseState({ hs: { updateCheckError: 'timeout', updateSourceConfigured: true } }));
      // 验收口径：行级别 info / warn、不进结论条 err。并行包 r7-ui-a（IR2-G-02）把联网增强失败并进
      // 「网络」一行后，更新行可能整行不出——只要露着就不得是 err
      const row = doc.getElementById('st-update-row') as unknown as HTMLElement | null;
      if (row && !row.classList.contains('hidden'))
        assert.equal(row.classList.contains('err'), false, '更新检查失败仍按 err 计');
      assert.equal(h.el('.status-hero').classList.contains('err'), false, '结论条被染红');
      assert.equal(h.el('#health-pill').classList.contains('err'), false, '侧栏胶囊被染红');
      h.show(baseState());
    });

    await t.test(
      'IR2-G-21：内存场景不与日志场景并列；诊断度量只在专家模式；无战棋不挂三格；页脚提示按窗口模式',
      () => {
        const sceneText = (key: string): string =>
          fill(ZH['status.memReader.scene']!, { scene: ZH[`scene.${key}`]! });
        // 一致：不重复显示，也不进悬停
        h.show(baseState({ hs: { scene: 'HUB', memReader: { attached: true, scene: 3 } } }));
        assert.ok(!h.text('#st-mem').includes(sceneText('HUB')), h.text('#st-mem'));
        assert.ok(!(h.el('#st-mem').getAttribute('data-tip') ?? '').includes(sceneText('HUB')));
        // 不一致：只在悬停
        h.show(baseState({ hs: { scene: 'HUB', memReader: { attached: true, scene: 2 } } }));
        assert.ok(!h.text('#st-mem').includes(sceneText('LOGIN')), h.text('#st-mem'));
        assert.ok((h.el('#st-mem').getAttribute('data-tip') ?? '').includes(sceneText('LOGIN')));

        // 侧车牌集帧：普通模式不上屏，专家模式才有
        const frames = { 'run/nonEmpty/scene10': { frames: 120, firstTs: 1, lastTs: 2 } };
        const framesRow = (): HTMLElement => h.el('#st-mem-arena-row');
        h.show(baseState({ hs: { memReader: { attached: true, arenaDeckFrameStats: frames } } }));
        assert.ok(framesRow().classList.contains('hidden'), '内部度量对普通用户上屏');
        h.show(
          baseState({
            settings: { uiMode: 'expert' },
            hs: { memReader: { attached: true, arenaDeckFrameStats: frames } },
          }),
        );
        assert.equal(framesRow().classList.contains('hidden'), false);

        // 今日没打战棋：三格战棋指标整组收起；打了就回来
        const minis = (): HTMLElement[] =>
          [
            ...doc.querySelectorAll('#status-session-strip > .metric.mini'),
          ] as unknown as HTMLElement[];
        h.show(baseState({ session: { wins: 2, losses: 1, tied: 0, bgGames: 0 } }));
        assert.equal(minis().length, 3);
        assert.ok(
          minis().every((m) => m.classList.contains('hidden')),
          '纯构筑仍挂三格「—」',
        );
        h.show(
          baseState({
            session: {
              wins: 2,
              losses: 1,
              tied: 0,
              bgGames: 2,
              bgAvgPlace: 3.5,
              bgTop4: 1,
              bgTop1: 0,
            },
          }),
        );
        assert.ok(minis().every((m) => !m.classList.contains('hidden')));

        // 页脚「独占全屏」提示：已识别为无边框时收起，独占全屏 / 未知时出现
        h.show(baseState());
        assert.ok(
          h.el('#status-tip').classList.contains('hidden'),
          '无边框窗口下仍常驻独占全屏提示',
        );
        h.show(baseState({ hs: { hsWindow: undefined } }));
        assert.equal(h.el('#status-tip').classList.contains('hidden'), false);
        h.show(baseState());
      },
    );

    await t.test('IR2-G-19：结论条「更多」点别处 / 按 Esc 收起，Esc 后焦点回到 summary', () => {
      const { Event, KeyboardEvent } = events(ctx);
      // NEW-ui-flow-03 起 ok 态只溢出一颗、直接平铺不再有菜单；「更多」只在溢出两颗及以上时出现
      //（err 态行上两个修复动作 + 常驻四颗），用例改在这种状态下开菜单
      h.show(baseState({ hs: { logConfigError: 'EPERM' } }));
      const more = h.el('#status-hero-more') as unknown as HTMLElement & { open: boolean };
      assert.equal(more.classList.contains('hidden'), false, '前提：err 态结论条有「更多」');
      more.open = true;
      h.el('#content').dispatchEvent(new Event('pointerdown', { bubbles: true }) as never);
      assert.equal(more.open, false, '点页面别处菜单不收');
      more.open = true;
      // 焦点先落回页面空处（前面的用例可能把焦点留在别的控件上）
      (doc.activeElement as unknown as { blur?: () => void } | null)?.blur?.();
      doc.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }) as never);
      assert.equal(more.open, false, '按 Esc 菜单不收');
      assert.equal(doc.activeElement, h.el('#status-hero-more > summary'), '焦点没回到 summary');
      // 菜单里按下指针不算「别处」
      more.open = true;
      h.el('#status-hero-more .menu').dispatchEvent(
        new Event('pointerdown', { bubbles: true }) as never,
      );
      assert.equal(more.open, true);
      more.open = false;
      h.show(baseState());
    });

    /* ───────────── 设置页（专家模式） ───────────── */

    await t.test(
      'IR2-G-23：不透明度 / 大小 / 字号在专家模式属悬浮层组，不再有「已移到外观组」',
      () => {
        h.show(expertState());
        (h.el('.nav-btn[data-tab="settings"]') as unknown as HTMLElement).click();
        h.render();
        const overlayFold = h.el('.settings-fold[data-group="overlay"]');
        for (const id of ['set-opacity', 'set-scale', 'set-font-scale'])
          assert.ok(overlayFold.querySelector(`#${id}`), `#${id} 不在悬浮层组`);
        assert.equal(doc.querySelector('[data-i18n="settings.movedToAppearance"]'), null);
      },
    );

    await t.test(
      'IR2-E-14：点「数据」后滚动途中的观察回调不把高亮改回「主播工具」；滚到底高亮最后一组',
      () => {
        const io = ios.find((o) =>
          o.targets.some((el) => (el as HTMLElement).matches?.('.settings-fold[data-group]')),
        );
        assert.ok(io, '设置页分组导航没建 IntersectionObserver');
        const entry = (group: string, top: number): unknown => ({
          target: h.el(`.settings-fold[data-group="${group}"]`),
          isIntersecting: true,
          boundingClientRect: { top },
        });
        const active = (): string[] =>
          [...doc.querySelectorAll('.settings-nav .nav-btn.active')].map(
            (b) => (b as unknown as HTMLElement).dataset.group ?? '',
          );
        h.el('.settings-nav .nav-btn[data-group="data"]').click();
        io.cb([entry('streamer', 80)]);
        assert.deepEqual(active(), ['data'], '平滑滚动途中高亮被改回别组');

        const content = h.el('#content');
        const realNow = Date.now;
        Date.now = () => realNow() + 60_000;
        try {
          defineNumber(content, 'scrollHeight', 3000);
          defineNumber(content, 'clientHeight', 700);
          defineNumber(content, 'scrollTop', 2300);
          io.cb([entry('streamer', 80)]);
          assert.deepEqual(active(), ['data'], '滚到底时应高亮最后一组');
          defineNumber(content, 'scrollTop', 0);
          io.cb([entry('streamer', 80)]);
          assert.deepEqual(active(), ['streamer'], '不在页底时仍按观察带高亮');
        } finally {
          Date.now = realNow;
          for (const key of ['scrollHeight', 'clientHeight', 'scrollTop'])
            delete (content as unknown as Record<string, unknown>)[key];
        }
      },
    );

    await t.test('IR2-E-33：切换预设后，选中卡被滚进画廊可视区', () => {
      h.show(expertState());
      const host = h.el('#skin-presets');
      let scrollLeft = 0;
      Object.defineProperty(host, 'scrollLeft', {
        configurable: true,
        get: () => scrollLeft,
        set: (v: number) => {
          scrollLeft = v;
        },
      });
      const rect = (left: number, right: number): unknown => ({
        left,
        right,
        width: right - left,
        top: 0,
        bottom: 100,
        height: 100,
        x: left,
        y: 0,
      });
      const stub = (el: HTMLElement, r: unknown): void => {
        (el as unknown as { getBoundingClientRect: () => unknown }).getBoundingClientRect = () => r;
      };
      stub(host, rect(0, 500));
      stub(h.el('#skin-presets .skin-card[data-preset="ivory"]'), rect(820, 960));
      h.show(expertState({ skinPreset: 'ivory' }));
      assert.ok(
        h.el('#skin-presets .skin-card[data-preset="ivory"]').classList.contains('selected'),
      );
      assert.equal(scrollLeft, 460, '选中的「象牙」没被滚进可视区');
      delete (host as unknown as Record<string, unknown>).scrollLeft;
      h.show(expertState());
    });

    await t.test(
      'IR2-E-37：热键行单行排布、空值有占位说明、没设置的行「清除」置灰且不弹确认',
      async () => {
        h.show(expertState({ hotkeyToggleOverlay: 'Alt+H', hotkeyToggleLock: '' }));
        const lock = h.ctl('#set-hotkey-lock');
        assert.equal(lock.placeholder, ZH['settings.hotkeyUnset']);
        assert.equal(h.ctl('#btn-hotkey-clear-lock').disabled, true, '没设置的行「清除」仍可点');
        assert.equal(h.ctl('#btn-hotkey-clear').disabled, false);
        for (const id of ['set-hotkey', 'set-hotkey-lock', 'set-hotkey-next-deck'])
          assert.ok(
            !h.el(`#${id}`).closest('.setting-row')?.classList.contains('col'),
            `#${id} 仍竖排`,
          );
        assert.doesNotMatch(ZH['settings.hotkey']!, /留空禁用/);
        // 空值行里按退格：不弹「清空热键」确认，也不写
        const { KeyboardEvent } = events(ctx);
        const modal = h.el('#hm-modal') as unknown as HTMLElement & { open: boolean };
        const before = h.bridge.argsOf('setSetting').length;
        lock.click();
        lock.dispatchEvent(
          new KeyboardEvent('keydown', { key: 'Backspace', bubbles: true }) as never,
        );
        await flush();
        assert.equal(modal.open, false, '空值行按退格仍弹「清空热键」确认');
        assert.equal(h.bridge.argsOf('setSetting').length, before);
      },
    );

    await t.test(
      'IR2-G-22：录到与另一行相同的组合时就地提示「已被『X』使用」且不写入',
      async () => {
        h.show(expertState({ hotkeyToggleOverlay: 'Alt+H', hotkeyPanelOpp: '' }));
        const opp = h.ctl('#set-hotkey-panel-opp');
        const { KeyboardEvent } = events(ctx);
        const patches = await h.patchesAfter(() => {
          opp.click();
          opp.dispatchEvent(
            new KeyboardEvent('keydown', {
              key: 'h',
              code: 'KeyH',
              altKey: true,
              bubbles: true,
            }) as never,
          );
        });
        assert.ok(
          patches.every((p) => !('hotkeyPanelOpp' in p)),
          `重复组合照样写了：${JSON.stringify(patches)}`,
        );
        const msg = label(
          opp.closest('.setting-row')?.querySelector('.setting-error-msg[data-local]'),
        );
        assert.equal(
          msg,
          fill(ZH['settings.hotkeyDuplicate']!, { accel: 'Alt+H', name: ZH['settings.hotkey']! }),
        );
      },
    );

    await t.test(
      'IR2-G-16：「本版本新增」只认当前版本；无匹配时 chip 藏起；命中行露出「新」角标',
      () => {
        const chip = h.el('#btn-settings-new');
        h.show(expertState({}, { appVersion: '0.9.0' }));
        assert.ok(chip.classList.contains('hidden'), '标 0.9.1 的行在 0.9.0 里仍算「本版本」');
        assert.equal(doc.querySelectorAll('.setting-row > .new-in:not(.hidden)').length, 0);
        h.show(expertState({}, { appVersion: '0.9.1' }));
        assert.equal(chip.classList.contains('hidden'), false);
        const badges = doc.querySelectorAll(
          '.setting-row[data-new-in="0.9.1"] > .new-in:not(.hidden)',
        );
        assert.ok(badges.length > 0, '被标记的行上没有可见角标');
        chip.click();
        const visible = [...doc.querySelectorAll('.settings-fold .setting-row')].filter(
          (r) => !r.closest('.hidden'),
        );
        assert.ok(visible.length > 0);
        assert.ok(
          visible.every((r) => r.hasAttribute('data-new-current')),
          '过滤后仍露出非本版本新增的行',
        );
        chip.click();
        h.show(expertState());
        assert.ok(chip.classList.contains('hidden'));
      },
    );

    await t.test('IR2-G-17：代理地址只在「手动指定」时可填；手动 + 非法 / 空地址就地提示', () => {
      const msg = (): string =>
        label(
          h
            .el('#set-proxy-url')
            .closest('.setting-row')
            ?.querySelector('.setting-error-msg[data-local]'),
        );
      h.show(expertState({ proxyMode: 'system', proxyUrl: '' }));
      assert.equal(h.ctl('#set-proxy-url').disabled, true, '跟随系统时代理地址仍可填');
      assert.equal(msg(), '');
      h.show(expertState({ proxyMode: 'manual', proxyUrl: 'ftp://h' }));
      assert.equal(h.ctl('#set-proxy-url').disabled, false);
      assert.equal(msg(), ZH['settings.proxyUrlInvalid']);
      h.show(expertState({ proxyMode: 'manual', proxyUrl: 'http://127.0.0.1:7890' }));
      assert.equal(msg(), '');
      h.show(expertState({ proxyMode: 'manual', proxyUrl: '' }));
      assert.equal(msg(), ZH['settings.proxyUrlEmpty']);
      h.show(expertState());
    });

    await t.test('IR2-G-25：选皮肤预设不冲掉模式快照；两个恢复入口各恢复各的', async () => {
      const legacyMode = JSON.stringify({ __kind: 'mode', showBgPanel: false });
      h.show(expertState({ prevSettingsSnapshot: legacyMode }));
      const pick = await h.patchesAfter(() =>
        h.el('#skin-presets .skin-card[data-preset="ivory"]').click(),
      );
      const snapPatch = pick.find((p) => 'prevSettingsSnapshot' in p);
      assert.ok(snapPatch, '选预设没写快照');
      const slot = JSON.parse(String(snapPatch.prevSettingsSnapshot)) as {
        mode?: Record<string, unknown>;
        skin?: Record<string, unknown>;
      };
      assert.equal(slot.mode?.showBgPanel, false, '模式快照被皮肤快照覆盖');
      assert.ok(slot.skin && 'skinPreset' in slot.skin, '皮肤快照没写进去');

      h.show(
        expertState({
          prevSettingsSnapshot: String(snapPatch.prevSettingsSnapshot),
          showBgPanel: true,
        }),
      );
      assert.equal(h.ctl('#btn-restore-prev').disabled, false, '系统组「恢复上次设置」静默变灰');
      assert.equal(h.ctl('#skin-presets .skin-card[data-role="restore"]').disabled, false);
      const restore = await h.patchesAfter(() => h.el('#btn-restore-prev').click());
      assert.equal(restore.length, 1);
      assert.equal(restore[0]!.showBgPanel, false);
      const rest = JSON.parse(String(restore[0]!.prevSettingsSnapshot)) as Record<string, unknown>;
      assert.equal(rest.mode, undefined, '恢复后模式那一类应清掉');
      assert.ok(rest.skin, '恢复模式时把皮肤快照也清掉了');
      h.show(expertState());
    });

    await t.test('IR2-E-41：清除全部战绩的结果只写一处；撤销后行内不再挂「已清除」', async () => {
      h.show(expertState());
      h.bridge.reply('clearMatches', () =>
        Promise.resolve({ ok: true, cleared: 30, backupPath: 'C:\\bk', undoBackup: 'C:\\bk\\pre' }),
      );
      h.el('#btn-clear-matches').click();
      await flush();
      h.el('#hm-modal-confirm').click();
      await flush();
      assert.equal(h.text('#clear-matches-msg'), '', '成功结果在行内与 toast 各写一遍');
      const undo = doc.querySelector(
        '#toast-host .toast:last-child .action',
      ) as unknown as HTMLElement | null;
      assert.ok(undo, '成功 toast 缺「撤销」');
      h.bridge.reply('restoreData', () => Promise.resolve({ ok: true, restored: ['a', 'b'] }));
      undo.click();
      await flush();
      assert.equal(h.text('#clear-matches-msg'), '');

      h.bridge.reply('clearMatches', () =>
        Promise.resolve({ ok: false, cleared: 0, error: 'backup' }),
      );
      h.el('#btn-clear-matches').click();
      await flush();
      h.el('#hm-modal-confirm').click();
      await flush();
      assert.equal(h.text('#clear-matches-msg'), ZH['settings.clearMatches.backupFailed']);
      assert.ok(
        !h.lastToast().includes(ZH['settings.clearMatches.backupFailed']!),
        '失败原因在行内与 toast 各写一遍',
      );
    });

    /* ───────────── 设置页（普通模式） ───────────── */

    await t.test(
      'IR2-G-15：未配置更新源时普通模式不放「启动时检查更新」这一行（专家模式保留）',
      () => {
        h.show(
          baseState({ settings: { uiMode: 'normal' }, hs: { updateSourceConfigured: false } }),
        );
        h.render();
        assert.ok(doc.getElementById('settings-normal'), '前提：普通模式平铺容器');
        assert.equal(
          doc.querySelector('#settings-normal #set-updates'),
          null,
          '普通模式仍放死开关',
        );
        h.show(baseState({ settings: { uiMode: 'normal' }, hs: { updateSourceConfigured: true } }));
        assert.ok(doc.querySelector('#settings-normal #set-updates'), '配置了更新源应出现');
        h.show(
          baseState({ settings: { uiMode: 'normal' }, hs: { updateSourceConfigured: false } }),
        );
        assert.equal(doc.querySelector('#settings-normal #set-updates'), null, '滞留在平铺容器里');
        h.show(expertState({}, { updateSourceConfigured: false }));
        assert.ok(doc.querySelector('.settings-fold[data-group="system"] #set-updates'));
      },
    );

    /* ───────────── 卡组库 ───────────── */

    await t.test('IR2-G-19：卡组库行「⋯」点别处收起', async () => {
      h.bridge.reply('deckLibList', () =>
        Promise.resolve([
          {
            id: 'd1',
            name: '快攻猎',
            code: 'AAECAR8=',
            klass: 'HUNTER',
            tags: [],
            notes: '',
            createdAt: 1,
            updatedAt: 1,
          },
        ]),
      );
      h.show(expertState());
      (h.el('.nav-btn[data-tab="decklib"]') as unknown as HTMLElement).click();
      await flush();
      h.render();
      const more = h.el('.decklib-more') as unknown as HTMLElement & { open: boolean };
      more.open = true;
      const { Event } = events(ctx);
      h.el('#content').dispatchEvent(new Event('pointerdown', { bubbles: true }) as never);
      assert.equal(more.open, false, '「⋯」菜单点别处不收');
      (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
      h.show(baseState());
    });
  });
});
