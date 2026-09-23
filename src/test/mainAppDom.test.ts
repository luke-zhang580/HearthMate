/**
 * 主窗入口编排的 DOM 用例（D1-14 / C3-07）：app.ts 拆成 `createMainApp(api)` 之后，
 * 状态页汇总 → 结论条 → 侧栏胶囊 → 就绪旅程 → 侧栏分模式这条链第一次在 happy-dom 里真跑。
 *
 * 一个文件只开一个窗口、只建一次主窗：各页模块（appSettings / appDeck …）是模块级单例，
 * 换窗口重建会让它们手里的旧节点与新文档脱钩。场景按子用例顺序推进，每步都是
 * 「推一帧 state → 同步 render → 断言 DOM」。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import { baseState, fakeBridge, flush, sleep, ZH, type FakeBridge } from './fixtures/entry';
import type { AppState } from '../shared/types';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

interface Harness {
  ctx: DomContext;
  bridge: FakeBridge<object>;
  render(): void;
  /** 推一帧并同步渲染 */
  show(next: AppState): void;
  text(sel: string): string;
  el(sel: string): HTMLElement;
}

async function bootMain(ctx: DomContext, initial: AppState): Promise<Harness> {
  const bridge = fakeBridge<object>(initial);
  const mod = await importRenderer<MainAppModule>('app.js');
  const app = mod.createMainApp(bridge.api);
  await app.start();
  const h: Harness = {
    ctx,
    bridge,
    render: () => app.render(),
    show(next) {
      bridge.push(next);
      app.render();
    },
    text: (sel) => (ctx.document.querySelector(sel)?.textContent ?? '').trim(),
    el: (sel) => ctx.query<HTMLElement>(sel),
  };
  return h;
}

test('主窗入口：createMainApp 带假桥可起、状态页汇总 / 就绪旅程 / 侧栏分模式按 state 渲染', async (t) => {
  await withDom(hostBodyHtml('index'), async (ctx) => {
    const h = await bootMain(ctx, baseState());

    await t.test('启动：取一次 state、回 rendererReady、无致命横幅', () => {
      assert.equal(h.bridge.argsOf('getState').length, 1);
      assert.equal(h.bridge.argsOf('rendererReady').length, 1);
      assert.ok(h.el('#fatal-banner').classList.contains('hidden'), h.text('#fatal-banner-text'));
      assert.equal(h.text('#version'), 'v0.9.0');
    });

    await t.test('全绿：结论条 ok、各组「正常」、侧栏胶囊「运行正常」', () => {
      const hero = h.el('.status-hero');
      assert.ok(hero.classList.contains('ok'));
      assert.equal(h.text('#status-hero-lead'), ZH['status.hero.ok']);
      assert.equal(h.text('.st-group[data-group="game"] h2 .normal'), ZH['status.normal']);
      const pill = h.el('#health-pill');
      assert.equal(pill.classList.contains('hidden'), false, '引导已完成时胶囊应露出');
      assert.equal(h.text('#health-pill .txt'), ZH['status.health.ok']);
    });

    await t.test('warn：只数可见行；结论条 / 组标题 / 胶囊同一个计数', () => {
      h.show(baseState({ hs: { logConfigChanged: true } }));
      assert.ok(h.el('.status-hero').classList.contains('warn'));
      assert.equal(h.text('#status-hero-lead'), fill(ZH['status.hero.warn.one']!, { n: 1 }));
      assert.equal(
        h.text('.st-group[data-group="game"] h2 .normal'),
        fill(ZH['status.attention']!, { n: 1 }),
      );
      assert.equal(h.text('#health-pill .txt'), fill(ZH['status.health.pending']!, { n: 1 }));
      // 隐藏行不计数：OBS 关着时它的认证错误不进汇总
      h.show(baseState({ hs: { obsAuthError: 'bad password' }, settings: { obsEnabled: false } }));
      assert.ok(h.el('#st-obs-row').classList.contains('hidden'));
      assert.ok(h.el('.status-hero').classList.contains('ok'), '隐藏的 OBS 行不该把结论拉成 err');
    });

    await t.test('err：安装目录未找到 → 结论条 / 胶囊给出「未找到炉石」并深链设置', () => {
      h.show(baseState({ hs: { hsPath: undefined } }));
      assert.ok(h.el('.status-hero').classList.contains('err'));
      assert.equal(h.text('#status-hero-lead'), ZH['status.hero.err']);
      assert.equal(h.text('#health-pill .txt'), ZH['status.health.err']);
      const act = h.el('#st-hspath').closest('.kv')?.querySelector('.kv-act button');
      assert.ok(act, '安装目录行缺「手动指定」动作');
    });

    await t.test(
      '就绪旅程：未完成时显示五步与进度、胶囊让位；全绿 400ms 后折叠并落 onboardingDone',
      async () => {
        h.show(
          baseState({
            hs: { hsPath: undefined },
            settings: { onboardingDone: false, onboardingStep: 0 },
          }),
        );
        const card = h.el('#onboard-card');
        assert.equal(card.classList.contains('hidden'), false);
        const steps = [...card.querySelectorAll('.step')] as unknown as HTMLElement[];
        assert.equal(steps.length, 5);
        assert.ok(steps[0]!.classList.contains('err'), '第 1 步（安装目录）应为 err');
        assert.equal(
          (steps[0]!.querySelector('.act button')?.textContent ?? '').trim(),
          ZH['onboard.act.manualPath'],
        );
        assert.ok(steps[1]!.classList.contains('done'), '日志配置正常 → 第 2 步 done');
        assert.ok(h.el('#health-pill').classList.contains('hidden'), '引导期间胶囊让位给就绪进度');
        assert.equal(h.el('.readiness').classList.contains('hidden'), false);
        // 完成：安装目录 / 日志 / 卡库 ok，第 4 步 onboardingStep≥4，第 5 步 onboardingStep≥5
        h.show(baseState({ settings: { onboardingDone: false, onboardingStep: 5 } }));
        assert.equal(h.text('.readiness .txt'), fill(ZH['status.readiness']!, { n: 5 }));
        assert.equal(card.classList.contains('collapsed'), false, '400ms 之前不该折叠');
        await sleep(460);
        assert.ok(card.classList.contains('collapsed'), '全绿 400ms 后应折叠');
        assert.equal(
          (card.querySelector('[data-onboard-collapsed]')?.textContent ?? '').trim(),
          ZH['onboard.done'],
        );
        await flush();
        assert.ok(
          h.bridge
            .argsOf('setSetting')
            .some((a) => (a[0] as { onboardingDone?: boolean }).onboardingDone === true),
          '折叠时应写 onboardingDone:true',
        );
      },
    );

    await t.test('侧栏分模式：普通模式只留白名单页，专家模式全露', () => {
      h.show(baseState({ settings: { uiMode: 'normal' } }));
      const nav = (tab: string): HTMLElement => h.el(`.nav-btn[data-tab="${tab}"]`);
      assert.ok(nav('decklib').classList.contains('hidden'), '普通模式应藏卡组库');
      assert.equal(nav('deck').classList.contains('hidden'), false);
      h.show(baseState({ settings: { uiMode: 'expert' } }));
      assert.equal(nav('decklib').classList.contains('hidden'), false, '专家模式应露出卡组库');
    });

    // 战绩摘要等拉取是异步的：关窗前让它们落地，免得回调打到已销毁的文档上
    await sleep(30);
  });
});
