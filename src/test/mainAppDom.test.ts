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
import { baseState, EN, fakeBridge, flush, sleep, ZH, type FakeBridge } from './fixtures/entry';
import type { AppState } from '../shared/contract/index.js';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

/** 独占全屏的跟窗快照：游戏窗口行记 err（悬浮层画不上去） */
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
      // IR2-E-18：warn 态结论条与 err 态同式复述那一行（此前只给「有 1 项需要处理」），
      // 组头写「1 项待处理」（此前 err 与 warn 一律「N 项注意」）
      const logRow = (
        h.el('#st-logconfig').closest('.kv')?.querySelector('.k')?.textContent ?? ''
      ).trim();
      assert.equal(
        h.text('#status-hero-lead'),
        fill(ZH['status.hero.errRow']!, { row: logRow, reason: ZH['logConfig.changed']! }),
      );
      assert.equal(
        h.text('.st-group[data-group="game"] h2 .normal'),
        fill(ZH['status.health.pending']!, { n: 1 }),
      );
      assert.equal(h.text('#health-pill .txt'), fill(ZH['status.health.pending']!, { n: 1 }));
      // 隐藏行不计数：OBS 关着时它的认证错误不进汇总
      h.show(baseState({ hs: { obsAuthError: 'bad password' }, settings: { obsEnabled: false } }));
      assert.ok(h.el('#st-obs-row').classList.contains('hidden'));
      assert.ok(h.el('.status-hero').classList.contains('ok'), '隐藏的 OBS 行不该把结论拉成 err');
    });

    await t.test(
      'IR-D-06：密钥缺失原因按键区分，且优先于「认证失败」/「登录失败」的通用文案',
      () => {
        // OBS：占位还在但凭据后端查不到条目——不能说「认证失败，请检查密码」，密码框本来就是空的
        h.show(
          baseState({
            hs: { obsSecretIssue: 'missing', obsAuthError: 'bad password' },
            settings: { obsEnabled: true },
          }),
        );
        assert.equal(h.text('#st-obs'), ZH['status.obsSecretIssue.missing']);
        assert.ok(h.el('#st-obs').classList.contains('err'));
        // Twitch：Electron 密文解不开
        h.show(
          baseState({
            hs: { twitchSecretIssue: 'electron-ciphertext' },
            settings: { twitchEnabled: true },
          }),
        );
        assert.equal(h.text('#st-twitch'), ZH['status.twitchSecretIssue.electronCiphertext']);
      },
    );

    await t.test('err：安装目录未找到 → 结论条 / 胶囊给出「未找到炉石」并深链设置', () => {
      h.show(baseState({ hs: { hsPath: undefined } }));
      assert.ok(h.el('.status-hero').classList.contains('err'));
      assert.equal(h.text('#status-hero-lead'), ZH['status.hero.err']);
      assert.equal(h.text('#health-pill .txt'), ZH['status.health.err']);
      const act = h.el('#st-hspath').closest('.kv')?.querySelector('.kv-act button');
      assert.ok(act, '安装目录行缺「手动指定」动作');
    });

    await t.test(
      'err（F2-03）：结论条 / 胶囊按第一条 err 行的真实摘要，不再一律「未找到炉石」',
      () => {
        const notFound = ZH['status.health.err']!;
        // 只有独占全屏报错：安装目录是绿的，不能把人引去改安装目录
        h.show(baseState({ hs: { hsWindow: { ...fullscreenWin } } }));
        assert.ok(h.el('.status-hero').classList.contains('err'));
        const lead = h.text('#status-hero-lead');
        assert.ok(!lead.includes(notFound), `结论条仍说「${notFound}」：${lead}`);
        assert.equal(
          lead,
          fill(ZH['status.hero.errRow']!, {
            row: ZH['status.hsWindow']!,
            reason: ZH['status.hsWindow.fullscreen']!,
          }),
        );
        const pill = h.text('#health-pill .txt');
        assert.ok(!pill.includes(notFound), `侧栏胶囊仍说「${notFound}」：${pill}`);
        assert.equal(pill, fill(ZH['status.health.errors.one']!, { n: 1 }));
        // 两条 err：按优先级取独占全屏（排在热键之前），并带上总数
        h.show(baseState({ hs: { hsWindow: { ...fullscreenWin }, hotkeyRegisterError: 'Alt+H' } }));
        assert.equal(
          h.text('#status-hero-lead'),
          fill(ZH['status.hero.errRows']!, {
            row: ZH['status.hsWindow']!,
            reason: ZH['status.hsWindow.fullscreen']!,
            n: 2,
          }),
        );
        assert.equal(h.text('#health-pill .txt'), fill(ZH['status.health.errors']!, { n: 2 }));
        // 安装目录也坏了：它优先，仍用原来那句带去向的结论
        h.show(baseState({ hs: { hsPath: undefined, hsWindow: { ...fullscreenWin } } }));
        assert.equal(h.text('#status-hero-lead'), ZH['status.hero.err']);
      },
    );

    await t.test(
      '首启告知内存读取（F2-07 / D-19）：引导卡说明作用与 EULA 风险并给出关闭入口',
      () => {
        h.show(baseState({ settings: { onboardingDone: false, onboardingStep: 0, hsPath: '' } }));
        const note = h.el('#onboard-memory-note');
        assert.equal(note.classList.contains('hidden'), false, '引导期间应显示内存读取说明');
        const text = (note.textContent ?? '').trim();
        assert.match(text, /竞技场/, text);
        assert.match(text, /暴雪|EULA|许可协议/, text);
        const go = note.querySelector('button') as unknown as HTMLElement | null;
        assert.ok(go, '缺「去设置」入口');
        // 状态页进程探测失败的文案不再提 WMI（现走 Toolhelp 快照）
        assert.doesNotMatch(ZH['status.processError']!, /WMI/);
        h.show(baseState());
        assert.ok(
          h.el('#onboard-memory-note').closest('#onboard-card')?.classList.contains('hidden'),
        );
      },
    );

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

    await t.test(
      '重看引导（D1-11）：同一会话折叠之后「重新显示引导」能把卡片展开，折叠行本身可点',
      async () => {
        const card = h.el('#onboard-card');
        // 折叠后落盘回流
        h.show(baseState({ settings: { onboardingDone: true, onboardingStep: 5 } }));
        // 设置页「重新显示引导」写回 {onboardingDone:false, onboardingStep:0}
        h.show(baseState({ settings: { onboardingDone: false, onboardingStep: 0 } }));
        assert.equal(card.classList.contains('hidden'), false);
        assert.equal(card.classList.contains('collapsed'), false, '折叠态没摘掉，重看引导无效');
        const steps = [...card.querySelectorAll('.step')] as unknown as HTMLElement[];
        assert.ok(
          steps.every((st) => !st.classList.contains('hidden')),
          '五步仍被折叠态藏着',
        );
        assert.equal(card.querySelector('[data-onboard-collapsed]:not(.hidden)'), null);
        // 再走完一遍 → 再次折叠；折叠行是按钮，点它 = 重新显示引导
        h.show(baseState({ settings: { onboardingDone: false, onboardingStep: 5 } }));
        await sleep(460);
        assert.ok(card.classList.contains('collapsed'));
        const again = card.querySelector('[data-onboard-collapsed]') as unknown as HTMLElement;
        assert.equal(again.tagName, 'BUTTON', '折叠行「已就绪 · 重看引导」应可点');
        again.click();
        await flush();
        assert.deepEqual(h.bridge.argsOf('setSetting').at(-1), [
          { onboardingDone: false, onboardingStep: 0 },
        ]);
        h.show(baseState());
      },
    );

    await t.test(
      '日志配置行（F2-01）：写失败给「重试 / 复制配置」，沉默给告警，「我已重启」按回包说话',
      async () => {
        const row = (): HTMLElement =>
          h.el('#st-logconfig').closest('.kv') as unknown as HTMLElement;
        const acts = (): string[] =>
          [...(row().querySelectorAll('.kv-act button') as unknown as HTMLElement[])].map((b) =>
            (b.textContent ?? '').trim(),
          );
        // 写失败（只读 / 杀软拦截）：err + 重试 + 复制配置
        h.show(baseState({ hs: { logConfigError: 'EPERM: operation not permitted' } }));
        assert.ok(row().classList.contains('err'));
        assert.deepEqual(acts(), [ZH['act.retry'], ZH['act.copyConfig']]);
        const copied: string[] = [];
        const nav = ctx.window.navigator as unknown as {
          clipboard: { writeText(v: string): Promise<void> };
        };
        nav.clipboard.writeText = (v: string) => {
          copied.push(v);
          return Promise.resolve();
        };
        h.bridge.reply('recheckLogConfig', () =>
          Promise.resolve({
            ok: true,
            changed: false,
            error: 'EPERM',
            path: 'C:\\Users\\me\\AppData\\Local\\Blizzard\\Hearthstone\\log.config',
            config: '[Power]\r\nLogLevel=1\r\n',
          }),
        );
        const copyBtn = [
          ...(row().querySelectorAll('.kv-act button') as unknown as HTMLElement[]),
        ][1]!;
        copyBtn.click();
        await flush();
        assert.deepEqual(
          copied,
          ['[Power]\r\nLogLevel=1\r\n'],
          '「复制配置」应把所需配置放进剪贴板',
        );
        // 炉石在跑却没有对局日志：warn，不再全绿
        h.show(baseState({ hs: { logsSilent: true } }));
        assert.ok(row().classList.contains('warn'));
        assert.equal(h.text('#st-logconfig'), ZH['logConfig.silent']);
        // 「我已重启」：回包仍 changed=true → warn toast 说还没检测到重启，而不是「正常」
        h.show(baseState({ hs: { logConfigChanged: true } }));
        h.bridge.reply('recheckLogConfig', () =>
          Promise.resolve({ ok: true, changed: true, error: null }),
        );
        h.bridge.reply('getState', () => {
          // 回包 seq 必须接着桥上的往后排，否则后续 push 会被当成乱序旧帧丢掉
          h.bridge.state = baseState({ hs: { logConfigChanged: true } }, h.bridge.state.seq + 1);
          return Promise.resolve(h.bridge.state);
        });
        (row().querySelector('.kv-act button') as unknown as HTMLElement).click();
        await flush();
        const last = ctx.document.querySelector('#toast-host .toast:last-child');
        assert.ok(
          (last?.textContent ?? '').includes(ZH['logConfig.stillPending']!),
          last?.textContent ?? '',
        );
        // IR-H-06：真的重启成功（changed:false）时，toast 得是完整句，不能只有「正常」一词
        h.bridge.reply('recheckLogConfig', () =>
          Promise.resolve({ ok: true, changed: false, error: null }),
        );
        h.bridge.reply('getState', () => {
          h.bridge.state = baseState({}, h.bridge.state.seq + 1);
          return Promise.resolve(h.bridge.state);
        });
        (row().querySelector('.kv-act button') as unknown as HTMLElement).click();
        await flush();
        const success = ctx.document.querySelector('#toast-host .toast:last-child');
        const successText = success?.textContent ?? '';
        assert.ok(successText.includes(ZH['logConfig.recheckOk']!), successText);
        assert.ok(!successText.includes(ZH['logConfig.ok']!), successText);
        h.bridge.reply('getState', () => Promise.resolve(h.bridge.state));
      },
    );

    await t.test('悬浮层开关与锁定（F2-02）：关掉 / 锁定时状态页给出一行和恢复动作', async () => {
      const row = (): HTMLElement => h.el('#st-overlay-row');
      h.show(baseState());
      assert.ok(row().classList.contains('hidden'), '悬浮层开着且没锁定时不该有这一行');
      // 误按热键把整层关了：warn +「重新启用」
      h.show(baseState({ settings: { overlayEnabled: false } }));
      assert.equal(row().classList.contains('hidden'), false);
      assert.ok(row().classList.contains('warn'));
      assert.equal(h.text('#st-overlay'), ZH['status.overlay.off']);
      const enable = row().querySelector('.kv-act button') as unknown as HTMLElement;
      assert.equal((enable.textContent ?? '').trim(), ZH['act.enable']);
      enable.click();
      await flush();
      assert.deepEqual(h.bridge.argsOf('setSetting').at(-1), [{ overlayEnabled: true }]);
      // 锁定：info +「解锁」（不计入待处理）
      h.show(baseState({ settings: { clickThroughLocked: true } }));
      assert.ok(row().classList.contains('info'));
      assert.equal(h.text('#st-overlay'), ZH['status.overlay.locked']);
      (row().querySelector('.kv-act button') as unknown as HTMLElement).click();
      await flush();
      assert.deepEqual(h.bridge.argsOf('setSetting').at(-1), [{ clickThroughLocked: false }]);
      assert.ok(h.el('.status-hero').classList.contains('ok'), '锁定是 info，不该拉低结论');
    });

    await t.test('悬浮层锁定后的主窗 toast（F2-02）：带「解锁」动作，一点即解', async () => {
      h.bridge.emit('onOverlayNotify', { kind: 'warn', key: 'tools.lockedToast' });
      const toastEl = ctx.document.querySelector('#toast-host .toast:last-child');
      assert.ok(toastEl, '没有出 toast');
      assert.ok((toastEl.textContent ?? '').includes(ZH['tools.lockedToast']!));
      const btn = [...(toastEl.querySelectorAll('button') as unknown as HTMLElement[])].find(
        (b) => (b.textContent ?? '').trim() === ZH['act.unlock'],
      );
      assert.ok(btn, '锁定 toast 缺「解锁」按钮');
      btn.click();
      await flush();
      assert.deepEqual(h.bridge.argsOf('setSetting').at(-1), [{ clickThroughLocked: false }]);
    });

    await t.test(
      '安装目录（F2-05）：「浏览…」走目录选择并就地回显拒绝原因；自定义路径没被采用时说出原因',
      async () => {
        h.show(baseState({ settings: { uiMode: 'expert', hsPath: 'D:\\Games' } }));
        (h.el('.nav-btn[data-tab="settings"]') as unknown as HTMLElement).click();
        h.render();
        const input = h.el('#set-hspath');
        const row = input.closest('.setting-row') as unknown as HTMLElement;
        const msg = (): string =>
          (row.querySelector('.setting-error-msg')?.textContent ?? '').trim();
        const browse = h.el('#btn-hspath-browse');
        assert.equal((browse.textContent ?? '').trim(), ZH['settings.hsPath.browse']);
        // 选了个不是炉石的目录：不写设置，就地说为什么
        h.bridge.reply('pickHsInstallDir', () =>
          Promise.resolve({ ok: false, error: 'notHs', path: 'C:\\Windows' }),
        );
        browse.click();
        await flush();
        assert.equal(h.bridge.argsOf('pickHsInstallDir').length, 1);
        assert.ok(msg().includes(ZH['settings.hsPath.reject.notHs']!), `没回显拒绝原因：${msg()}`);
        // 选对了：清掉错误并提示已设置
        h.bridge.reply('pickHsInstallDir', () =>
          Promise.resolve({ ok: true, error: null, path: 'D:\\Games\\Hearthstone' }),
        );
        browse.click();
        await flush();
        assert.equal(msg(), '');
        // 主进程说设置里的自定义路径没被采用（手敲错了）：状态随帧回显
        h.show(
          baseState({
            settings: { uiMode: 'expert', hsPath: 'D:\\Games\\Oops' },
            hs: { hsPathRejected: 'missing' },
          }),
        );
        assert.ok(msg().includes(ZH['settings.hsPath.reject.missing']!), `没回显：${msg()}`);
        (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
        h.show(baseState());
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

    await t.test(
      '卡组库深链（D1-12）：普通模式下被悬浮层点名时就地露出，不再落回状态页',
      async () => {
        h.show(baseState({ settings: { uiMode: 'normal' } }));
        const nav = h.el('.nav-btn[data-tab="decklib"]');
        assert.ok(nav.classList.contains('hidden'), '前提：普通模式默认不露卡组库');
        // 悬浮层「切换卡组 → 打开卡组库」= focusMain('decklib')
        h.bridge.emit('onFocusMain', { tab: 'decklib' });
        await flush();
        assert.ok(h.el('#tab-decklib').classList.contains('active'), '被点名的卡组库没有切过去');
        assert.equal(nav.classList.contains('hidden'), false, '侧栏应就地露出卡组库');
        assert.equal(nav.getAttribute('aria-current'), 'page');
        // 本会话保留（与竞技场「被点名即算上下文」同口径）：切走再推一帧也不消失
        (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
        h.show(baseState({ settings: { uiMode: 'normal' } }));
        assert.equal(nav.classList.contains('hidden'), false);
      },
    );

    await t.test('追赶进度（C2-08）：冷启动追赶大 Power.log 时状态页显示阶段与字节进度', () => {
      h.show(baseState());
      assert.ok(h.el('#st-catchup-row').classList.contains('hidden'), '空闲时不该有这一行');
      h.show(
        baseState({
          hs: { catchup: { phase: 'replay', bytesDone: 12_582_912, bytesTotal: 41_943_040 } },
        }),
      );
      const row = h.el('#st-catchup-row');
      assert.equal(row.classList.contains('hidden'), false);
      assert.equal(
        h.text('#st-catchup'),
        fill(ZH['status.catchup.progress']!, {
          phase: ZH['status.catchup.replay']!,
          done: '12.0',
          total: '40.0',
          pct: 30,
        }),
      );
      assert.ok(row.classList.contains('info'), '追赶是过程提示，不计入待处理');
      assert.ok(h.el('.status-hero').classList.contains('ok'));
      h.show(baseState());
    });

    await t.test(
      'IR-H-07 + IR2-G-02：衍生关系刷新失败并进「网络」一行，正文不重复标签、系统原文只进悬停',
      () => {
        h.show(
          baseState({
            cardsDb: { relatedError: { message: 'getaddrinfo ENOTFOUND api.example.com' } },
          }),
        );
        assert.equal(
          h.ctx.document.getElementById('st-related-row'),
          null,
          '单独的衍生关系行应已并入',
        );
        const row = h.el('#st-net-row');
        assert.equal(row.classList.contains('hidden'), false);
        const label = (row.querySelector('.k')?.textContent ?? '').trim();
        const value = h.text('#st-net');
        assert.equal(label, ZH['status.net']);
        assert.ok(!value.includes(label), `一行里 label 与 value 重复：${value}`);
        assert.ok(value.includes(ZH['status.net.item.related']!), value);
        // 修前正文直接拼宿主英文串；现在原文只进悬停
        assert.ok(!value.includes('getaddrinfo ENOTFOUND'), value);
        assert.ok(
          (h.el('#st-net').getAttribute('data-tip') ?? '').includes('getaddrinfo ENOTFOUND'),
          '宿主原文没进悬停',
        );
        h.show(baseState());
      },
    );

    await t.test(
      '恢复说明（F2-12）：「查看恢复说明」弹出内置说明并指向「从备份恢复」，不再叫人看 README / 跑 npm',
      async () => {
        h.show(baseState({ settings: { uiMode: 'expert' } }));
        (h.el('.nav-btn[data-tab="settings"]') as unknown as HTMLElement).click();
        h.render();
        // IR-G1c-12：原来这里连同已经不用的 'settings.clearMatchesHint'（无后缀）一起断言——
        // 生产早已拆成 clearMatchesHint1/2/3 三段（index.html 的三个 data-i18n），无后缀那个
        // 键零生产引用，只被这条断言自己钉住，改成断言真正渲染的 clearMatchesHint1
        for (const key of ['settings.clearMatchesHint1', 'settings.clearMatchesHint3']) {
          assert.doesNotMatch(ZH[key]!, /README|npm/, `${key} 仍叫终端用户看 README / 跑 npm`);
        }
        // R7-X1：第 3 段与确认框 / 恢复说明同口径——恢复入口只在设置页（IR2-G-05 裁决），清除连带清零
        // 竞技场轮次胜负、撤销时恢复（IR2-I-05 裁决）；此前仍写「状态页从备份恢复」「竞技场轮次不受影响」
        const hint3 = {
          zh: ZH['settings.clearMatchesHint3']!,
          en: EN['settings.clearMatchesHint3']!,
        };
        assert.doesNotMatch(hint3.zh, /状态页|不受影响/, '清除说明仍指向状态页或说竞技场不受影响');
        assert.match(hint3.zh, /清零/);
        assert.match(hint3.zh, /撤销/);
        assert.doesNotMatch(hint3.en, /Status page|not affected/i);
        assert.match(hint3.en, /zero/i);
        assert.match(hint3.en, /undo/i);
        h.el('#btn-restore-doc').click();
        const dialog = h.el('#hm-info') as unknown as HTMLElement & { open: boolean };
        assert.equal(dialog.open, true, '「查看恢复说明」是死按钮');
        assert.equal(h.text('#hm-info-title'), ZH['settings.restoreGuide.title']);
        const body = h.text('#hm-info-body');
        assert.ok(body.includes(ZH['btn.restoreData']!), `说明没指向「从备份恢复」：${body}`);
        assert.doesNotMatch(body, /README|npm/);
        // 说明框里的「从备份恢复」：关框并走设置页同一份恢复动作（IR2-G-05：恢复只留设置页，不再跳状态页）
        const go = [...(dialog.querySelectorAll('button') as unknown as HTMLElement[])].find(
          (b) => (b.textContent ?? '').trim() === ZH['btn.restoreData'],
        );
        assert.ok(go, '说明框缺「从备份恢复」');
        const restores = h.bridge.argsOf('restoreData').length;
        go.click();
        await flush();
        assert.equal(dialog.open, false);
        assert.equal(
          h.bridge.argsOf('restoreData').length,
          restores + 1,
          '说明框的「从备份恢复」没走恢复',
        );
        assert.ok(h.el('#tab-settings').classList.contains('active'), '不该再切去状态页');
      },
    );

    await t.test(
      '内存读取降级（F2-10）：权限被拒 / 没读到候选各有自己的说法，不再说「炉石未运行」',
      () => {
        h.show(baseState({ hs: { memReader: { attached: false, accessDenied: true } } }));
        const row = h.el('#st-mem').closest('.kv') as unknown as HTMLElement;
        assert.equal(h.text('#st-mem'), ZH['status.memReader.accessDenied']);
        assert.ok(row.classList.contains('warn'));
        assert.doesNotMatch(h.text('#st-mem'), /未运行/);
        h.show(
          baseState({ hs: { memReader: { attached: true, arenaMiss: 'DraftDisplay:noInst' } } }),
        );
        assert.ok(
          h.text('#st-mem').includes(ZH['status.memReader.arenaMiss']!),
          `没说出选秀读取失败：${h.text('#st-mem')}`,
        );
        assert.ok(row.classList.contains('warn'));
        assert.ok(
          (row.querySelector('.v')?.getAttribute('data-tip') ?? '').includes('DraftDisplay'),
        );
        h.show(baseState());
      },
    );

    await t.test(
      '关于（F2-14 / D-11）：点版本号打开，含构建信息、目录、数据来源与授权状态；未配置发布源不给检查更新',
      async () => {
        h.show(baseState());
        h.bridge.reply('getAboutInfo', () =>
          Promise.resolve({
            version: '0.9.0',
            commit: 'abc1234def',
            buildDate: '2026-09-23',
            dataDir: 'C:\\Users\\me\\AppData\\Roaming\\HearthMate',
            logsDir: 'C:\\Users\\me\\AppData\\Roaming\\HearthMate\\logs',
            updateRepo: '',
          }),
        );
        const version = h.el('#version');
        assert.equal(version.tagName, 'BUTTON', '版本号应是可点的按钮');
        version.click();
        await flush();
        const dialog = h.el('#hm-info') as unknown as HTMLElement & { open: boolean };
        assert.equal(dialog.open, true, '点版本号没打开「关于」');
        assert.equal(h.text('#hm-info-title'), ZH['about.title']);
        const body = h.text('#hm-info-body');
        for (const needle of ['abc1234def', '2026-09-23', 'AppData\\Roaming\\HearthMate']) {
          assert.ok(body.includes(needle), `关于页缺 ${needle}：${body}`);
        }
        // D-11：数据来源与授权状态逐条都在，Firestone 那条如实写「未获授权、仅供个人使用」
        for (const key of [
          'about.source.cards',
          'about.source.relatedCards',
          'about.source.firestone',
          'about.source.archetypes',
          'about.source.golden',
          'about.source.blizzard',
        ]) {
          assert.ok(body.includes(ZH[key]!), `缺来源标注 ${key}`);
        }
        assert.match(ZH['about.source.firestone']!, /未获授权/);
        assert.match(ZH['about.source.firestone']!, /仅供个人使用/);
        // IR-E-03：口径必须与随包 NOTICE 一致——卡牌数据版权归暴雪（HearthstoneJSON 只是转手），
        // 不是「HearthSim 以 CC0 发布」；关联卡快照是暴雪官网接口，不该算进 Firestone 名下；
        // 金标日志是 HearthSim 的真实对局（CC0-1.0），不是合成数据。
        assert.doesNotMatch(ZH['about.source.cards']!, /CC0/, 'IR-E-03：卡牌数据不是 CC0 发布');
        assert.match(ZH['about.source.cards']!, /暴雪/, 'IR-E-03：卡牌数据版权应标注暴雪');
        assert.doesNotMatch(
          ZH['about.source.firestone']!,
          /关联卡/,
          'IR-E-03：关联卡快照不该算进 Firestone 名下（实际来自暴雪官网）',
        );
        assert.match(
          ZH['about.source.relatedCards']!,
          /hearthstone\.blizzard\.com/,
          'IR-E-03：关联卡快照的真实来源（暴雪官网）必须标注',
        );
        assert.doesNotMatch(
          ZH['about.source.golden']!,
          /合成数据/,
          'IR-E-03：金标对局日志是 HearthSim 真实对局，不是合成数据',
        );
        assert.match(
          ZH['about.source.golden']!,
          /真实对局/,
          'IR-E-03：金标日志应如实标注为真实对局',
        );
        assert.ok(body.includes(ZH['about.releaseNone']!), '未配置发布源应如实说明');
        const labels = [...(dialog.querySelectorAll('button') as unknown as HTMLElement[])].map(
          (b) => (b.textContent ?? '').trim(),
        );
        assert.ok(
          !labels.includes(ZH['about.checkUpdates']!),
          'updateRepo 为空时不该有「检查更新」',
        );
        // 「打开」数据目录走白名单通道
        const openBtn = dialog.querySelector('.about-dir button') as unknown as HTMLElement;
        openBtn.click();
        await flush();
        assert.deepEqual(h.bridge.argsOf('openAppDir').at(-1), ['data']);
        h.el('#hm-info-close').click();
        assert.equal(dialog.open, false);
        // 配了发布源：给「检查更新」与发布页地址
        h.bridge.reply('getAboutInfo', () =>
          Promise.resolve({
            version: '0.9.0',
            commit: 'abc1234def',
            buildDate: '2026-09-23',
            dataDir: 'D',
            logsDir: 'L',
            updateRepo: 'owner/hearthmate',
          }),
        );
        version.click();
        await flush();
        assert.ok(h.text('#hm-info-body').includes('https://github.com/owner/hearthmate/releases'));
        const labels2 = [...(dialog.querySelectorAll('button') as unknown as HTMLElement[])].map(
          (b) => (b.textContent ?? '').trim(),
        );
        assert.ok(labels2.includes(ZH['about.checkUpdates']!));
        h.el('#hm-info-close').click();
        // 补丁日两处「等待适配 / 待更新」给出去向：行尾「关于」动作
        h.show(baseState({ hs: { memReader: { attached: true, offsetsSuspect: true } } }));
        const memAct = h.el('#st-mem').closest('.kv')?.querySelector('.kv-act button');
        assert.equal((memAct?.textContent ?? '').trim(), ZH['act.about']);
        h.show(baseState({ cloud: { archetypesStale: true, archetypesPatch: '33.4' } as never }));
        const archAct = h.el('#st-archetypes').closest('.kv')?.querySelector('.kv-act button');
        assert.equal((archAct?.textContent ?? '').trim(), ZH['act.about']);
        h.show(baseState());
      },
    );

    await t.test(
      'IR-E-19：更新横幅「查看更新」直接打开关于页，不再送到空落落的设置页顶',
      async () => {
        h.show(baseState({ hs: { updateAvailable: '0.9.5' } }));
        const dialog = h.el('#hm-info') as unknown as HTMLElement & { open: boolean };
        assert.equal(dialog.open, false);
        h.el('#btn-update-view').click();
        await flush();
        assert.equal(dialog.open, true, '「查看更新」应该直接打开关于页，而不是深链设置页顶');
        assert.equal(h.text('#hm-info-title'), ZH['about.title']);
        h.el('#hm-info-close').click();
        h.show(baseState());
      },
    );

    await t.test('IR-E-11：切语言后组卡器草稿计数跟着变，不停在切换前那门语言', () => {
      h.show({ ...baseState(), seq: h.bridge.state.seq + 1 } as AppState);
      const zhText = h.text('#builder-meta .hint');
      assert.match(zhText, /张/, zhText);
      h.show({ ...baseState(), lang: 'en-US', i18n: EN, seq: h.bridge.state.seq + 1 } as AppState);
      const enText = h.text('#builder-meta .hint');
      assert.match(enText, /cards/, enText);
      assert.notEqual(enText, zhText);
      h.show(baseState());
    });

    await t.test(
      'IR-E-16：「清除手动卡组」只在真是手动卡组时可点；空态不再放重复的「保存当前卡组」（IR2-E-36）',
      () => {
        // 卡组页真的会渲染这份卡组（下面 IR-H2-14 要看卡组页的卡片），必填字段给全
        const withDeck = (source: 'auto' | 'manual', code: string): AppState =>
          ({
            ...baseState(),
            deck: {
              name: '测试卡组',
              source,
              code,
              totalRemaining: 0,
              handSize: 0,
              cards: [],
              createdCards: [],
              unknownCount: 0,
              sideboards: [],
              topKnown: [],
              bottomKnown: [],
            } satisfies AppState['deck'],
            seq: h.bridge.state.seq + 1,
          }) as AppState;
        const clearBtn = () =>
          h.el('#btn-clear-manual') as unknown as HTMLElement & { disabled: boolean };
        const saveBtn = () =>
          h.el('#btn-decklib-save-current') as unknown as HTMLElement & { disabled: boolean };
        // IR2-E-36：空态只留「新增卡组」，「保存当前卡组」只在右侧表单里（此前空态两颗与表单重复）
        assert.equal(h.ctx.document.getElementById('btn-decklib-empty-save-current'), null);

        // IR-H2-14 的断言看的是卡组页的「本套对阵」卡：renderActivePanels 只渲染当前 tab，
        // 不切过去 renderDeck / toggleDeckEmpty 根本不跑，卡片停在 index.html 的初始态
        (h.el('.nav-btn[data-tab="deck"]') as unknown as HTMLElement).click();
        // 自动识别的卡组：清除手动卡组不该可点（清了也什么都不会变）
        h.show(withDeck('auto', 'AAECAR8AAAA='));
        assert.equal(clearBtn().disabled, true, '自动识别的卡组下「清除手动卡组」不该可点');
        assert.equal(saveBtn().disabled, false);
        // IR-H2-14：有卡组时「本套对阵」卡应该在
        assert.ok(h.el('#tab-deck').classList.contains('active'), '前提：卡组页是当前页');
        assert.equal(h.el('#deck-matchup-card').classList.contains('hidden'), false);

        // 手动粘贴的卡组：可以清
        h.show(withDeck('manual', 'AAECAR8AAAA='));
        assert.equal(clearBtn().disabled, false);

        // 没有卡组：两个「保存当前卡组」都不该可点
        h.show({ ...baseState(), deck: null, seq: h.bridge.state.seq + 1 } as AppState);
        assert.equal(clearBtn().disabled, true);
        assert.equal(saveBtn().disabled, true);
        // IR-H2-14：D2-20 只处理了「有卡组、无对局」的空态，无卡组时「本套对阵」卡
        // 之前只清了内容、卡片本身还在，变成一张只剩标题的空卡——现在应整卡收起
        assert.equal(
          h.el('#deck-matchup-card').classList.contains('hidden'),
          true,
          'IR-H2-14：无卡组时「本套对阵」卡应该跟着卡组信息 / 列表一起收起',
        );
        assert.equal(h.el('#deck-info').classList.contains('hidden'), true);
        assert.equal(h.el('#deck-empty').classList.contains('hidden'), false);
        // 再有卡组：三张卡一起回来
        h.show(withDeck('auto', 'AAECAR8AAAA='));
        assert.equal(h.el('#deck-matchup-card').classList.contains('hidden'), false);
        (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
        h.show(baseState());
      },
    );

    // 战绩摘要等拉取是异步的：关窗前让它们落地，免得回调打到已销毁的文档上
    await sleep(30);
  });
});
