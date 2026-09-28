/**
 * 状态页 / 引导 / 战绩空态 / 组卡器 r5 修复的主窗 DOM 用例（createMainApp + 假桥，真 index.html）。
 *
 * 覆盖：D2-30 #7（结论条最多 3 个主动作 +「更多」，错误态固定带「去设置」）、IR-H-07（衍生关系行
 * 「重试」并被结论条复用）、IR-E-12（今日会话关闭 / 本地玩家未识别）、IR-H2-07（内存侧车行与游戏窗口行
 * 不把宿主枚举原样上屏）、IR-H2-08（手填安装目录被拒）、IR-E-06（第 5 步选档不点亮第 4 步）、
 * IR2-G-01（第 4 步按钮文案随预览开关切换）、IR-E-14 ④（战绩首页拉取失败的空态）、
 * IR-E-11（切语言后组卡器搜索结果重画）。
 *
 * 渲染层入口是页级单例：一个文件只建一次主窗，子用例按顺序推进。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import { baseState, EN, fakeBridge, flush, ZH, type FakeBridge } from './fixtures/entry';
import type { AppState } from '../shared/contract/index.js';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

/** 独占全屏的跟窗快照：游戏窗口行记 err（且该行没有自带修复动作） */
const fullscreenWin = {
  client: { x: 0, y: 0, width: 1920, height: 1080 },
  foreground: true,
  minimized: false,
  mode: 'fullscreen' as const,
  updatedAt: 1_758_600_000_000,
};

interface Harness {
  ctx: DomContext;
  bridge: FakeBridge<object>;
  render(): void;
  show(next: AppState): void;
  text(sel: string): string;
  el(sel: string): HTMLElement;
  lastToast(): string;
  lastPatchWith(key: string): Record<string, unknown> | undefined;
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
    lastToast: () =>
      (ctx.document.querySelector('#toast-host .toast:last-child')?.textContent ?? '').trim(),
    lastPatchWith: (key) =>
      bridge
        .argsOf('setSetting')
        .map((a) => a[0] as Record<string, unknown>)
        .filter((p) => p && key in p)
        .at(-1),
  };
}

/** 结论条上直接露出的动作（不含「更多」里的）：文案或 id */
function heroMain(h: Harness): HTMLElement[] {
  return [
    ...h.ctx.document.querySelectorAll('.status-hero > .btn-row > button'),
  ] as unknown as HTMLElement[];
}

function heroMenu(h: Harness): HTMLElement[] {
  return [
    ...h.ctx.document.querySelectorAll('#status-hero-more .menu > button'),
  ] as unknown as HTMLElement[];
}

const label = (b: HTMLElement): string => (b.textContent ?? '').trim();

test('状态页 r5：结论条动作 / 衍生关系重试 / 会话关闭与未识别 / 侧车与窗口行 / 目录被拒 / 引导 / 战绩空态 / 组卡器换语言', async (t) => {
  await withDom(hostBodyHtml('index'), async (ctx) => {
    const h = await bootMain(ctx, baseState());

    await t.test(
      '拍板 D2-30 #7 + NEW-ui-flow-03：主动作最多 3 个、溢出不止一颗才进「更多」；ok / warn 态只多「导出诊断包」一颗，直接平铺不开菜单',
      async () => {
        // G-05 之后 ok / warn 态常驻四颗、只溢出「导出诊断包」一颗：此前为这一项开一个下拉（多点一次），
        // 旧断言锁的正是那个菜单——口径随 NEW-ui-flow-03 改为「只溢出一颗时平铺」
        const more = h.el('#status-hero-more') as unknown as HTMLElement & { open: boolean };
        const inline = [
          'btn-preview',
          'btn-refresh-cards',
          'btn-open-logs',
          'btn-export-diagnostics',
        ];
        assert.deepEqual(
          heroMain(h).map((b) => b.id),
          inline,
          'ok 态四颗应平铺',
        );
        assert.deepEqual(heroMenu(h), [], 'ok 态不该再有菜单项');
        assert.ok(more.classList.contains('hidden'), '只溢出一颗时「更多」仍在');
        assert.equal(more.open, false);
        // 平铺后仍是原来那颗按钮（监听不丢），也不再带菜单项的 class / role
        const diag = h.el('#btn-export-diagnostics');
        assert.equal(diag.classList.contains('item'), false);
        assert.equal(diag.getAttribute('role'), null);
        diag.click();
        await flush();
        assert.equal(h.bridge.argsOf('exportDiagnostics').length, 1, '平铺后按钮失去了原来的动作');
        // warn 态同样四颗平铺
        h.show(baseState({ hs: { logConfigChanged: true } }));
        assert.deepEqual(
          heroMain(h).map((b) => b.id),
          inline,
        );
        assert.ok(more.classList.contains('hidden'));

        // 溢出两颗及以上（err 态行上两个修复动作 + 常驻四颗）：照旧 3 颗 + 「更多」，菜单项点完即收起
        h.show(baseState({ hs: { logConfigError: 'EPERM' } }));
        assert.equal(heroMain(h).length, 3);
        assert.deepEqual(
          heroMenu(h).map((b) => b.id),
          ['btn-refresh-cards', 'btn-open-logs', 'btn-export-diagnostics'],
        );
        assert.equal(more.classList.contains('hidden'), false);
        assert.equal(h.text('#status-hero-more > summary'), ZH['status.hero.more']);
        more.open = true;
        h.el('#btn-export-diagnostics').click();
        await flush();
        assert.equal(
          h.bridge.argsOf('exportDiagnostics').length,
          2,
          '菜单里的按钮失去了原来的动作',
        );
        assert.equal(more.open, false, '点完菜单项没收起');
        assert.ok(h.el('#btn-export-diagnostics').classList.contains('item'));
        assert.equal(h.el('#btn-export-diagnostics').getAttribute('role'), 'menuitem');
        // 回到 ok 态：菜单项回到按钮行，「更多」收起
        h.show(baseState());
        assert.deepEqual(
          heroMain(h).map((b) => b.id),
          inline,
        );
        assert.ok(more.classList.contains('hidden'));
      },
    );

    await t.test(
      '拍板 D2-30 #7 + IR2-E-27：错误态复用第一条 err 行的修复动作，登记了设置行的才带「去设置」，主动作仍不超过 3 个',
      async () => {
        // 独占全屏：该行没有自带动作、也没有可改的设置项（IR2-E-27）→ 不补「去设置」，结论条就是常驻三颗
        h.show(baseState({ hs: { hsWindow: { ...fullscreenWin } } }));
        let main = heroMain(h);
        assert.ok(h.el('.status-hero').classList.contains('err'), '前提：结论条是 err 态');
        // 常驻四颗只溢出一颗：平铺（NEW-ui-flow-03）
        assert.deepEqual(
          main.map((b) => b.id),
          ['btn-preview', 'btn-refresh-cards', 'btn-open-logs', 'btn-export-diagnostics'],
          '没有设置项可改的错误不该补一颗只跳到设置页顶的「去设置」',
        );
        assert.ok(!main.some((b) => label(b) === ZH['act.goSettings']));
        assert.ok(
          h.el('#btn-preview').classList.contains('primary'),
          '没有修复动作时预览仍是主按钮（同一行至少一颗 primary）',
        );

        // 日志配置写失败：行上两个动作（重试 / 复制配置），没有对应设置行 → 不补「去设置」，第三个名额给预览
        h.show(baseState({ hs: { logConfigError: 'EPERM' } }));
        main = heroMain(h);
        assert.deepEqual(main.slice(0, 2).map(label), [ZH['act.retry'], ZH['act.copyConfig']]);
        assert.equal(main[2]!.id, 'btn-preview');
        assert.ok(!main.some((b) => label(b) === ZH['act.goSettings']));
        assert.ok(main[0]!.classList.contains('primary'), '错误态的主按钮应是修复动作');
        assert.equal(
          main.filter((b) => b.classList.contains('primary')).length,
          1,
          '同一行出现两颗 primary',
        );
        assert.equal(heroMenu(h).length, 3);
        assert.ok(
          heroMenu(h).some((b) => b.id === 'btn-open-logs'),
          '挤出去的按钮应进「更多」',
        );

        // 安装目录未找到：行上「手动指定」就是去设置页安装目录行——结论条按目标去重，不再并排一颗
        // 同去处的「去设置」（IR2-E-16）；其余名额给常驻的预览 / 刷新
        h.show(baseState({ hs: { hsPath: undefined } }));
        main = heroMain(h);
        assert.equal(label(main[0]!), ZH['act.manualPath']);
        assert.ok(
          !main.map(label).includes(ZH['act.goSettings']!),
          '「手动指定」「去设置」跳同一锚点',
        );
        assert.equal(main.length, 3);
        main[0]!.click();
        await flush();
        assert.ok(h.el('#tab-settings').classList.contains('active'), '「手动指定」没切到设置页');
        (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
        h.show(baseState());
        assert.deepEqual(
          heroMain(h).map((b) => b.id),
          ['btn-preview', 'btn-refresh-cards', 'btn-open-logs', 'btn-export-diagnostics'],
          '恢复正常后结论条回到常驻四颗平铺（NEW-ui-flow-03）',
        );
        assert.ok(h.el('#btn-preview').classList.contains('primary'), '恢复后预览应回到 primary');
      },
    );

    await t.test(
      'IR-H-07 + IR2-G-02：衍生关系刷新失败并进「网络」一行带「重试」（点了真的去刷新），按 warn 计、结论条不复述英文系统串',
      async () => {
        h.show(
          baseState({
            cardsDb: { relatedError: { message: 'getaddrinfo ENOTFOUND api.example.com' } },
          }),
        );
        const acts = [
          ...(h.el('#st-net').closest('.kv')?.querySelectorAll('.kv-act button') ?? []),
        ];
        assert.deepEqual(
          acts.map((b) => (b.textContent ?? '').trim()),
          [ZH['act.retry'], ZH['act.goSettings']],
          '网络行缺「重试」/「去设置」',
        );
        assert.ok(
          h.el('.status-hero').classList.contains('warn'),
          '联网增强失败不该把结论条染成 err',
        );
        assert.doesNotMatch(h.text('#status-hero-lead'), /getaddrinfo/);
        const before = h.bridge.argsOf('refreshCards').length;
        (acts[0] as unknown as HTMLElement).click();
        await flush();
        assert.equal(h.bridge.argsOf('refreshCards').length, before + 1, '「重试」没触发刷新');
        h.show(baseState());
      },
    );

    await t.test('IR-E-12：关掉「今日会话」写「已关闭」而不是「还没有对局记录」', () => {
      h.show(baseState({ settings: { showSession: false } }));
      assert.equal(h.text('#st-session-sub'), ZH['session.off']);
      assert.notEqual(h.text('#st-session-sub'), ZH['matches.empty.none']);
      h.show(baseState({ settings: { showSession: true } }));
      assert.equal(h.text('#st-session-sub'), ZH['matches.empty.none']);
    });

    await t.test(
      'IR-E-12：本地玩家未识别时结论条落 warn 并复述该行，侧栏胶囊不再「运行正常」',
      () => {
        h.show(baseState({ game: { localUnresolved: true } }));
        const hero = h.el('.status-hero');
        assert.ok(hero.classList.contains('warn'), '本局不会入库，结论条却仍是 ok');
        assert.equal(
          h.text('#status-hero-lead'),
          fill(ZH['status.hero.errRow']!, {
            row: ZH['status.localUnresolved']!,
            reason: ZH['overlay.localUnresolved']!,
          }),
        );
        assert.ok(h.el('#health-pill').classList.contains('warn'));
        assert.equal(h.text('#health-pill .txt'), fill(ZH['status.health.pending']!, { n: 1 }));
        assert.notEqual(h.text('#health-pill .txt'), ZH['status.health.ok']);
        h.show(baseState());
        assert.ok(h.el('.status-hero').classList.contains('ok'));
      },
    );

    await t.test(
      'IR-H2-07：侧车行场景 / 窗口模式按 i18n 显示，偏移可疑不重复「已附加」，告警排在段位分之前',
      () => {
        h.show(
          baseState({
            hs: {
              memReader: {
                attached: true,
                scene: 3,
                offsetsSuspect: true,
                arenaMiss: 'DraftDisplay:noInst',
                bgRating: 6123,
              },
            },
          }),
        );
        const text = h.text('#st-mem');
        const attached = ZH['status.memReader.attached']!;
        assert.equal(text.split(attached).length - 1, 1, `「${attached}」出现不止一次：${text}`);
        // IR2-G-21：内存场景不再与「当前场景」（日志）并列上屏；与日志不一致时按译名进悬停
        const sceneText = fill(ZH['status.memReader.scene']!, { scene: ZH['scene.HUB']! });
        assert.ok(!text.includes(sceneText), `内存场景仍并列上屏：${text}`);
        assert.ok(
          (h.el('#st-mem').getAttribute('data-tip') ?? '').includes(sceneText),
          '与日志不一致的内存场景应按译名进悬停',
        );
        assert.doesNotMatch(text, /场景 3|scene 3/, text);
        const miss = text.indexOf(ZH['status.memReader.arenaMiss']!);
        const rating = text.indexOf(fill(ZH['status.memReader.bgRating']!, { n: 6123 }));
        assert.ok(miss >= 0 && rating >= 0, text);
        assert.ok(miss < rating, `告警短因排在了战棋分之后（行宽不够时会被截掉）：${text}`);
        assert.ok(
          (h.el('#st-mem').getAttribute('data-tip') ?? '').includes('scene=3'),
          '原值应进悬停',
        );
        // 游戏窗口行：模式按 i18n 显示，原值进悬停
        h.show(baseState());
        assert.equal(
          h.text('#st-hswindow'),
          fill(ZH['status.hsWindow.tracking']!, {
            mode: ZH['status.hsWindow.mode.borderless']!,
            w: 1920,
            h: 1080,
          }),
        );
        assert.doesNotMatch(h.text('#st-hswindow'), /borderless/);
        assert.ok(
          (h.el('#st-hswindow').getAttribute('data-tip') ?? '').includes('mode=borderless'),
        );
      },
    );

    await t.test(
      'IR-H2-08：手填目录被拒时状态行 / 结论条 / 首启第 1 步说出原因并给「重新选择」',
      async () => {
        type Over = NonNullable<Parameters<typeof baseState>[0]>;
        const rejected = (over: Over = {}): AppState =>
          baseState({
            ...over,
            hs: { hsPath: undefined, hsPathRejected: 'notHs' },
            settings: { hsPath: 'D:\\Games\\Battle.net', ...(over.settings ?? {}) },
          });
        h.show(rejected());
        const want = fill(ZH['status.hsPathRejected.notHs']!, { path: 'D:\\Games\\Battle.net' });
        assert.equal(h.text('#st-hspath'), want);
        assert.notEqual(h.text('#st-hspath'), ZH['status.notFound']);
        const rowAct = h.el('#st-hspath').closest('.kv')?.querySelector('.kv-act button');
        assert.equal((rowAct?.textContent ?? '').trim(), ZH['act.repick']);
        assert.notEqual(
          h.text('#status-hero-lead'),
          ZH['status.hero.err'],
          '结论条仍叫人「去设置中指定」',
        );
        assert.equal(
          h.text('#status-hero-lead'),
          fill(ZH['status.hero.errRow']!, { row: ZH['status.hsPath']!, reason: want }),
        );
        assert.notEqual(h.text('#health-pill .txt'), ZH['status.health.err']);
        // 「重新选择」直接弹目录选择（与设置页「浏览…」同一条 IPC）
        h.bridge.reply('pickHsInstallDir', () =>
          Promise.resolve({ ok: true, error: null, path: 'D:\\Games\\Hearthstone' }),
        );
        (rowAct as unknown as HTMLElement).click();
        await flush();
        assert.equal(h.bridge.argsOf('pickHsInstallDir').length, 1);
        assert.ok(
          h
            .lastToast()
            .includes(fill(ZH['settings.hsPath.picked']!, { path: 'D:\\Games\\Hearthstone' })),
          h.lastToast(),
        );
        // 首启第 1 步同口径
        h.show(rejected({ settings: { onboardingDone: false, onboardingStep: 0 } }));
        const step1 = h.el('#onboard-card .step');
        assert.equal((step1.querySelector('.state')?.textContent ?? '').trim(), want);
        assert.equal(
          (step1.querySelector('.act button')?.textContent ?? '').trim(),
          ZH['act.repick'],
        );
        h.show(baseState());
      },
    );

    await t.test(
      'IR-E-06：第 5 步直接选档不点亮第 4 步「预览」，五步不会因此全绿折叠',
      async () => {
        const steps = (): HTMLElement[] =>
          [...h.ctx.document.querySelectorAll('#onboard-card .step')] as unknown as HTMLElement[];
        h.show(
          baseState({
            settings: { onboardingDone: false, onboardingStep: 0, overlayPreview: false },
          }),
        );
        assert.equal(steps()[3]!.classList.contains('done'), false, '前提：没开过预览');
        (h.el('#onboard-ui-mode [data-level="normal"]') as unknown as HTMLElement).click();
        await flush();
        const patch = h.lastPatchWith('onboardingStep')!;
        assert.equal(patch.uiMode, 'normal');
        assert.notEqual(patch.onboardingStep, 5, '选档写成了「两步都完成」');
        // 宿主回流该值：第 5 步绿、第 4 步仍待办
        h.show(
          baseState({
            settings: {
              onboardingDone: false,
              onboardingStep: patch.onboardingStep as number,
              uiMode: 'normal',
            },
          }),
        );
        assert.ok(steps()[4]!.classList.contains('done'), '第 5 步没完成');
        assert.equal(steps()[3]!.classList.contains('done'), false, '第 4 步被第 5 步一并点亮');
        assert.equal(h.el('#onboard-card').classList.contains('collapsed'), false);
        // 旧数据里的 5 仍按两步都完成读（R2）
        h.show(baseState({ settings: { onboardingDone: false, onboardingStep: 4 } }));
        assert.ok(steps()[3]!.classList.contains('done'));
        assert.equal(steps()[4]!.classList.contains('done'), false, '只完成预览时第 5 步不该绿');
        h.show(baseState({ settings: { onboardingDone: false, onboardingStep: 5 } }));
        assert.ok(steps()[3]!.classList.contains('done') && steps()[4]!.classList.contains('done'));
        h.show(baseState());
      },
    );

    // 放在 IR-E-06 之后：本用例会让页级单例记下「开过预览」（previewOpenSeen / markedPreview），
    // 放在前面会让 IR-E-06 的选档补丁带上预览位
    await t.test('IR2-G-01：第 4 步按钮文案随预览开关切换，与点击动作一致', async () => {
      const step4 = (): HTMLElement =>
        (
          [...h.ctx.document.querySelectorAll('#onboard-card .step')] as unknown as HTMLElement[]
        )[3]!;
      const btn = (): HTMLElement | null =>
        step4().querySelector('.act button') as unknown as HTMLElement | null;
      const stateText = (): string => (step4().querySelector('.state')?.textContent ?? '').trim();
      const previewPatch = (): unknown => h.lastPatchWith('overlayPreview')?.overlayPreview;
      const pending = { onboardingDone: false, onboardingStep: 0 };

      // 预览关着：按钮「打开预览」，点了写 overlayPreview: true
      h.show(baseState({ settings: { ...pending, overlayPreview: false } }));
      assert.equal(step4().classList.contains('done'), false, '前提：第 4 步未完成');
      assert.equal(label(btn()!), ZH['onboard.act.preview']);
      assert.equal(stateText(), ZH['onboard.hint.preview']);
      btn()!.click();
      await flush();
      assert.equal(previewPatch(), true, '「打开预览」应打开预览');

      // 宿主回流「预览已打开」：按钮改写「关闭预览」；状态格写下一步，不再把按钮文案塞进状态格
      h.show(baseState({ settings: { ...pending, overlayPreview: true } }));
      assert.equal(step4().classList.contains('done'), false, '预览开着时这一步还没完成');
      assert.equal(
        label(btn()!),
        ZH['onboard.act.previewClose'],
        '预览已打开，按钮仍写「打开预览」',
      );
      assert.equal(stateText(), ZH['onboard.hint.previewOn']);
      assert.notEqual(stateText(), ZH['btn.overlayPreview.on']);
      btn()!.click();
      await flush();
      assert.equal(previewPatch(), false, '「关闭预览」应关闭预览');

      // 宿主回流「预览已关闭」：开过又关掉即完成，这一步打勾、按钮收起
      h.show(baseState({ settings: { ...pending, overlayPreview: false } }));
      assert.ok(step4().classList.contains('done'), '开过又关掉应算完成');
      assert.equal(btn(), null, '完成后不再给按钮');
      h.show(baseState());
    });

    await t.test(
      'IR-E-14：战绩首页拉取失败显示错误空态 + 重试，不冒充「还没有对局记录」',
      async () => {
        h.bridge.reply('getMatchPage', () => Promise.reject(new Error('store busy')));
        h.show({ ...baseState(), matchesRevision: 7 } as AppState);
        await flush();
        (h.el('.nav-btn[data-tab="matches"]') as unknown as HTMLElement).click();
        // IR2-H-05：停在别的页签时版本号刷新只标脏，切回战绩页才拉——等这次拉取（失败）落地
        await flush();
        h.render();
        const variant = (v: string): HTMLElement =>
          h.el(`#matches-empty [data-variant="${v}"]`) as unknown as HTMLElement;
        assert.equal(variant('error').classList.contains('hidden'), false, '拉取失败没有错误空态');
        assert.ok(variant('none').classList.contains('hidden'), '拉取失败仍显示「还没有对局记录」');
        assert.equal(
          (variant('error').querySelector('.title')?.textContent ?? '').trim(),
          ZH['matches.empty.loadFailed'],
        );
        // IR2-E-08：页顶还有一条错误横幅 +「重试」（页底那份在出厂 1000×700 首屏之外），
        // 与「无对局」同形的四格「—」指标整行收起
        const banner = h.el('#matches-load-error') as unknown as HTMLElement;
        assert.equal(banner.classList.contains('hidden'), false, '拉取失败时页顶没有错误横幅');
        assert.equal(
          (banner.querySelector('.txt')?.textContent ?? '').trim(),
          ZH['matches.empty.loadFailed'],
        );
        const metrics = h.el('#matches-metrics') as unknown as HTMLElement;
        assert.ok(metrics.classList.contains('hidden'), '拉取失败时四格「—」指标应收起');
        const tab = h.el('#tab-matches') as unknown as HTMLElement;
        assert.ok(
          [...tab.children].indexOf(banner as never) < [...tab.children].indexOf(metrics as never),
          '错误横幅应在指标行之上（页顶）',
        );
        // 「重试」立即重拉；这次成功（确实没有记录）→ 回到「还没有对局记录」
        h.bridge.reply('getMatchPage', () => Promise.resolve({ records: [], total: 0 }));
        const before = h.bridge.argsOf('getMatchPage').length;
        h.el('#btn-matches-load-retry').click();
        await flush();
        h.render();
        assert.ok(h.bridge.argsOf('getMatchPage').length > before, '页顶「重试」没有重拉');
        assert.ok(variant('error').classList.contains('hidden'));
        assert.equal(variant('none').classList.contains('hidden'), false);
        assert.ok(banner.classList.contains('hidden'), '拉到以后错误横幅应收起');
        assert.equal(metrics.classList.contains('hidden'), false, '拉到以后指标行回来');
        (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
      },
    );

    await t.test(
      'IR2-E-23（用户裁决）：范围里只有战棋局时顶部四格换成战棋口径（局数 / 平均名次 / 前四率 / 最佳名次），原型对阵收起；有构筑局时照常',
      async () => {
        const bgRec = (i: number, place: number): Record<string, unknown> => ({
          ts: 1_758_500_000_000 + i * 60_000,
          sourceKey: `bg-${i}`,
          gameType: 'GT_BATTLEGROUNDS',
          result: place <= 4 ? 'WON' : 'LOST',
          turns: 12,
          durationSec: 1200,
          bgPlace: place,
          bgHeroCardId: 'TB_BaconShop_HERO_56',
          bgHeroName: 'Hero',
        });
        const bgOnly = [bgRec(1, 6), bgRec(2, 3), bgRec(3, 1)];
        h.bridge.reply('getMatchPage', () => Promise.resolve({ records: bgOnly, total: 3 }));
        h.bridge.reply('getMatchSummary', () =>
          Promise.resolve({
            w: 0,
            l: 0,
            tied: 0,
            total: 0,
            byClass: {},
            vsClass: {},
            months: {},
            byCoin: {},
            byDuration: {},
            facets: { gameTypes: [], myClasses: [], formatTypes: [], months: [], oppClasses: [] },
            bg: {
              games: 3,
              placeN: 3,
              placeSum: 10,
              top4: 2,
              top1: 1,
              places: [1, 0, 1, 0, 0, 1, 0, 0],
              heroes: {},
            },
            scope: 'active',
          }),
        );
        h.show({ ...baseState(), matchesRevision: 8 } as AppState);
        await flush();
        (h.el('.nav-btn[data-tab="matches"]') as unknown as HTMLElement).click();
        await flush();
        h.render();
        const metrics = h.el('#matches-metrics') as unknown as HTMLElement;
        const bgMetrics = h.el('#matches-bg-metrics') as unknown as HTMLElement;
        const matrix = h.el('#matches-archetype-matrix') as unknown as HTMLElement;
        const bgCard = h.el('#matches-bg-stats') as unknown as HTMLElement;
        assert.ok(metrics.classList.contains('hidden'), '只有战棋局时构筑四格（恒「—」）应收起');
        // 用户裁决：同一位置换成战棋四格——局数 3 / 平均名次 (6+3+1)/3 = 3.3 / 前四率 2/3 = 67% / 最佳第 1 名
        //（r7-uicss 的旧口径是整行收起、首屏没有任何指标卡）
        assert.equal(
          bgMetrics.classList.contains('hidden'),
          false,
          '只有战棋局时顶部应显示战棋四格',
        );
        const tab = h.el('#tab-matches') as unknown as HTMLElement;
        assert.equal(
          [...tab.children].indexOf(bgMetrics as never),
          [...tab.children].indexOf(metrics as never) + 1,
          '战棋四格与构筑四格同一位置（紧挨着、二选一）',
        );
        assert.deepEqual(
          [...bgMetrics.querySelectorAll('.metric > .label')].map((el) =>
            (el.textContent ?? '').trim(),
          ),
          [
            ZH['matches.metric.bgGames'],
            ZH['matches.metric.bgAvgPlace'],
            ZH['matches.bgTop4'],
            ZH['matches.metric.bgBest'],
          ],
        );
        assert.deepEqual(
          [...bgMetrics.querySelectorAll('.metric > .value')].map((el) =>
            (el.textContent ?? '').trim(),
          ),
          ['3', '3.3', '67%', '1'],
        );
        assert.equal(h.text('#matches-bgm-games-sub'), '', '没有 Duo 局时局数副行留空');
        assert.ok(matrix.classList.contains('hidden'), '只有战棋局时原型对阵（只统计构筑）应收起');
        assert.equal(bgCard.classList.contains('hidden'), false, '战棋统计卡照常');
        assert.equal(
          (h.el('#matches-load-error') as unknown as HTMLElement).classList.contains('hidden'),
          true,
        );
        // 回到有构筑局的范围：两块都回来
        h.bridge.reply('getMatchPage', () =>
          Promise.resolve({
            records: [
              ...bgOnly,
              {
                ts: 1_758_500_900_000,
                sourceKey: 'r-1',
                gameType: 'GT_RANKED',
                result: 'WON',
                myClass: 'MAGE',
                oppClass: 'DRUID',
                turns: 8,
              },
            ],
            total: 4,
          }),
        );
        h.bridge.reply('getMatchSummary', () =>
          Promise.resolve({
            w: 1,
            l: 0,
            tied: 0,
            total: 1,
            byClass: { MAGE: { w: 1, l: 0, tied: 0, total: 1 } },
            vsClass: { DRUID: { w: 1, l: 0, tied: 0, total: 1 } },
            months: {},
            byCoin: {},
            byDuration: {},
            facets: { gameTypes: [], myClasses: [], formatTypes: [], months: [], oppClasses: [] },
            bg: {
              games: 3,
              placeN: 3,
              placeSum: 10,
              top4: 2,
              top1: 1,
              places: [1, 0, 1, 0, 0, 1, 0, 0],
              heroes: {},
            },
            scope: 'active',
          }),
        );
        h.show({ ...baseState(), matchesRevision: 9 } as AppState);
        await flush();
        h.render();
        await flush();
        h.render();
        assert.equal(metrics.classList.contains('hidden'), false, '有构筑局时四格照常');
        assert.ok(
          bgMetrics.classList.contains('hidden'),
          '有构筑局时不出战棋四格（战棋在指标卡④）',
        );
        assert.equal(matrix.classList.contains('hidden'), false, '有构筑局时原型对阵照常');
        (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
      },
    );

    await t.test('IR-E-11：切语言后组卡器搜索结果（卡名 / 职业后缀）按新语言重画', async () => {
      h.bridge.reply('searchCards', () =>
        Promise.resolve({
          ok: true,
          error: null,
          truncated: false,
          cards: [
            {
              cardId: 'CS2_029',
              dbfId: 315,
              name: h.bridge.state.lang === 'en-US' ? 'Fireball' : '火球术',
              cost: 4,
              cardClass: 'MAGE',
              rarity: 'FREE',
            },
          ],
        }),
      );
      h.show(baseState({ settings: { uiMode: 'expert' } }));
      (h.el('.nav-btn[data-tab="decklib"]') as unknown as HTMLElement).click();
      h.render();
      const Ev = (ctx.window as unknown as { Event: new (type: string) => unknown }).Event;
      // 搜索词 ≥ 2 字：不依赖职业下拉的缺省值也会真的发 search-cards（change 路径不走 200 ms 防抖）
      (h.el('#builder-search') as unknown as HTMLElement & { value: string }).value = 'fire';
      h.el('#builder-type').dispatchEvent(new Ev('change') as never);
      await flush();
      const row = (): string => h.text('#builder-results [data-card-id="CS2_029"]');
      assert.ok(row().includes('火球术') && row().includes(ZH['class.MAGE']!), row());
      const searches = h.bridge.argsOf('searchCards').length;
      h.show({
        ...baseState({ settings: { uiMode: 'expert' }, cardsDb: { locale: 'enUS' } }),
        lang: 'en-US',
        i18n: EN,
      } as AppState);
      await flush();
      assert.ok(h.bridge.argsOf('searchCards').length > searches, '切语言后没有重查');
      assert.ok(row().includes('Fireball') && row().includes(EN['class.MAGE']!), row());
      assert.ok(!row().includes('火球术'), `仍是切换前的语言：${row()}`);
      h.show(baseState());
      (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
    });

    // 战绩摘要等拉取是异步的：关窗前让它们落地，免得回调打到已销毁的文档上
    await flush();
  });
});
