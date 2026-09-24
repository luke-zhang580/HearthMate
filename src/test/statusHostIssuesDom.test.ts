/**
 * 宿主结构化问题在主窗上的本地化（IR-H-10 / IR-E-05 / IR-E-08 / IR2-J-12）。
 *
 * 宿主此前下发拼好的展示串：内存侧车失败是英文常量 `sidecar error`；日志摄入是 watcher 英文串 +
 * 解析器英文串 + 竞技场积压中文串（全角分号）拼成的一句；热键注册失败只给第一个失败的加速键，
 * 设置页又只挂在「显示 / 隐藏悬浮层」那一行。现在宿主给结构化字段，渲染层按 i18n 拼句、挂到对的行，
 * 宿主原文只进悬停提示。
 *
 * 一个文件只开一个窗口、只建一次主窗（入口是页级单例，同文件二次 import 会串状态）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import { baseState, EN, fakeBridge, sleep, ZH, type FakeBridge } from './fixtures/entry';
import type { AppState, IngestIssue } from '../shared/contract/index.js';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

/** 中文字符或全角分号：英文界面里出现任何一个都算混语言 */
const CJK = /[一-鿿；]/;

interface Harness {
  ctx: DomContext;
  bridge: FakeBridge<object>;
  render(): void;
  show(next: AppState): void;
  text(sel: string): string;
  el(sel: string): HTMLElement;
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
  };
}

const tipOf = (el: HTMLElement): string => el.getAttribute('data-tip') ?? '';

test('宿主结构化问题：状态页 / 设置页按 i18n 说、挂到对的行，宿主原文只进悬停', async (t) => {
  await withDom(hostBodyHtml('index'), async (ctx) => {
    const h = await bootMain(ctx, baseState());

    await t.test('IR-H-10：侧车失败按 i18n 说，宿主英文常量只进悬停', () => {
      h.show(baseState({ hs: { memReader: { attached: false, error: 'sidecar error' } } }));
      const v = h.el('#st-mem');
      assert.equal(h.text('#st-mem'), ZH['status.memReader.sidecarError']);
      // IR2-G-02：内存读取是可选的实验性增强，出错按 warn 计（记牌与战绩走日志，照常）
      assert.ok((v.closest('.kv') as unknown as HTMLElement).classList.contains('warn'));
      assert.ok(tipOf(v).includes('sidecar error'), `宿主原文没进悬停：${tipOf(v)}`);
      // 结论条复述的是本地化文案，不是宿主常量
      assert.doesNotMatch(h.text('#status-hero-lead'), /sidecar error/);
    });

    await t.test(
      'IR-E-05 + IR2-G-21：侧车行不上屏裸场景号；内存场景与日志场景不一致时按译名进悬停',
      () => {
        // 场景按译名说（IR-H2-07：`status.memReader.scene` =「场景：{scene}」）。IR2-G-21 起内存场景不再与
        // 「当前场景」（日志）并列上屏——一致时不重复，不一致时只进悬停；认不出的编号只留原值
        h.show(baseState({ hs: { memReader: { attached: true, scene: 2 } } }));
        const text = h.text('#st-mem');
        const named = fill(ZH['status.memReader.scene']!, { scene: ZH['scene.LOGIN']! });
        assert.ok(text.startsWith(ZH['status.memReader.attached']!), text);
        assert.ok(!text.includes(named), `内存场景仍与日志场景并列上屏：${text}`);
        assert.doesNotMatch(text, /场景 ?2|\{scene\}|\{n\}/, text);
        const tip = tipOf(h.el('#st-mem'));
        assert.ok(tip.includes(named), `与日志不一致的内存场景应按译名进悬停：${tip}`);
        assert.ok(tip.includes('scene=2'), '原值应进悬停');

        // 与日志同一场景：悬停里不再复述译名，只留原值
        h.show(baseState({ hs: { scene: 'LOGIN', memReader: { attached: true, scene: 2 } } }));
        assert.ok(!h.text('#st-mem').includes(named));
        assert.ok(!tipOf(h.el('#st-mem')).includes(named), '一致时悬停不该再复述场景');
        assert.ok(tipOf(h.el('#st-mem')).includes('scene=2'));

        h.show(baseState({ hs: { memReader: { attached: true, scene: 99 } } }));
        assert.doesNotMatch(h.text('#st-mem'), /99/, '认不出的场景号不上屏');
        assert.ok(tipOf(h.el('#st-mem')).includes('scene=99'), '认不出的原值也进悬停');
      },
    );

    const issues: IngestIssue[] = [
      { kind: 'read-failing', n: 3, file: 'Power.log', detail: 'os error 32' },
      { kind: 'arena-dropped', n: 7, file: 'Arena.log' },
    ];
    const diag =
      'Power.log: os error 32 ×3, incremental read failing; Arena.log: event backlog full, dropped 7 oldest events';

    await t.test('IR-E-05：日志摄入按结构化问题逐条本地化（中文界面）', () => {
      h.show(baseState({ hs: { logIngestIssues: issues, logIngestError: diag } }));
      const want = fill(ZH['status.logIngestError']!, {
        err: [
          fill(ZH['status.ingest.readFailing']!, { n: 3, file: 'Power.log' }),
          fill(ZH['status.ingest.arenaDropped']!, { n: 7, file: 'Arena.log' }),
        ].join(ZH['list.sepClause']!),
      });
      assert.equal(h.text('#st-ingest'), want);
      assert.doesNotMatch(h.text('#st-ingest'), /incremental read failing|event backlog/);
      assert.ok(tipOf(h.el('#st-ingest')).includes('os error 32'), '原始诊断进悬停');
    });

    await t.test('IR-E-05：英文界面没有中文句子与全角分号', () => {
      h.show({
        ...baseState({ hs: { logIngestIssues: issues, logIngestError: diag } }),
        lang: 'en-US',
        i18n: EN,
      } as AppState);
      const en = h.text('#st-ingest');
      assert.ok(
        en.includes(fill(EN['status.ingest.readFailing']!, { n: 3, file: 'Power.log' })),
        en,
      );
      assert.ok(
        en.includes(fill(EN['status.ingest.arenaDropped']!, { n: 7, file: 'Arena.log' })),
        en,
      );
      assert.doesNotMatch(en, CJK);
      // 回到中文界面，后续子用例按中文断言
      h.show(baseState());
      assert.ok(h.el('#st-ingest-row').classList.contains('hidden'), '问题消失后行收起');
    });

    await t.test(
      'IR-E-08：每个失败热键挂到各自那一行；状态页报全部失败并深链到第一个失败的行',
      async () => {
        h.show(
          baseState({
            settings: { uiMode: 'expert' },
            hs: {
              hotkeyRegisterError: 'Ctrl+L',
              hotkeyRegisterFailures: [
                { key: 'hotkeyToggleLock', accel: 'Ctrl+L' },
                { key: 'hotkeyNextDeck', accel: 'Ctrl+N' },
              ],
            },
          }),
        );
        const status = h.text('#st-hotkey');
        assert.ok(status.includes('Ctrl+L') && status.includes('Ctrl+N'), status);
        const goSettings = (): HTMLElement | null =>
          h
            .el('#st-hotkey')
            .closest('.kv')
            ?.querySelector('.kv-act button') as unknown as HTMLElement | null;
        assert.ok(goSettings(), '热键行缺「去设置」');

        (h.el('.nav-btn[data-tab="settings"]') as unknown as HTMLElement).click();
        h.render();
        const rowOf = (id: string): HTMLElement =>
          h.el(`#${id}`).closest('.setting-row') as unknown as HTMLElement;
        const msg = (id: string): string =>
          (rowOf(id).querySelector('.setting-error-msg')?.textContent ?? '').trim();
        assert.equal(msg('set-hotkey'), '', '「显示 / 隐藏悬浮层」没失败，不得挂错误');
        assert.equal(h.el('#set-hotkey').classList.contains('is-invalid'), false);
        assert.ok(msg('set-hotkey-lock').includes('Ctrl+L'), msg('set-hotkey-lock'));
        assert.ok(h.el('#set-hotkey-lock').classList.contains('is-invalid'));
        assert.ok(msg('set-hotkey-next-deck').includes('Ctrl+N'), msg('set-hotkey-next-deck'));

        // 状态页「去设置」深链到第一个失败的那一行
        (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
        h.render();
        const act = goSettings();
        assert.ok(act, '热键行缺「去设置」');
        act.click();
        await sleep(50);
        assert.ok(
          rowOf('set-hotkey-lock').classList.contains('deeplink-hit'),
          '深链没落在第一个失败的热键行',
        );
        assert.equal(rowOf('set-hotkey').classList.contains('deeplink-hit'), false);

        // 全部注册成功：错误全部收起
        h.show(baseState({ settings: { uiMode: 'expert' } }));
        (h.el('.nav-btn[data-tab="settings"]') as unknown as HTMLElement).click();
        h.render();
        assert.equal(msg('set-hotkey-lock'), '');
        assert.equal(h.el('#set-hotkey-lock').classList.contains('is-invalid'), false);
      },
    );

    await t.test(
      'IR2-J-12：宿主判为本应用内重复的热键说「与本应用另一项热键重复」，不再归因于其它程序；设置页点名先占用的那一行',
      () => {
        h.show(
          baseState({
            settings: {
              uiMode: 'expert',
              hotkeyToggleOverlay: 'Alt+H',
              hotkeyPanelOpp: 'Alt+H',
              hotkeyToggleLock: 'Ctrl+L',
            },
            hs: {
              hotkeyRegisterError: 'Ctrl+L',
              hotkeyRegisterFailures: [
                { key: 'hotkeyToggleLock', accel: 'Ctrl+L' },
                {
                  key: 'hotkeyPanelOpp',
                  accel: 'Alt+H',
                  reason: 'duplicate',
                  conflictsWith: 'hotkeyToggleOverlay',
                },
              ],
            },
          }),
        );
        (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
        h.render();
        const status = h.text('#st-hotkey');
        const occupied = (accel: string): string =>
          fill(ZH['status.hotkeyRegisterFailed']!, { accel });
        assert.ok(status.includes(occupied('Ctrl+L')), `系统拒绝的那一个照旧说：${status}`);
        assert.ok(
          status.includes(fill(ZH['status.hotkeyDuplicate']!, { accel: 'Alt+H' })),
          `重复的没说「与本应用另一项热键重复」：${status}`,
        );
        assert.ok(!status.includes(occupied('Alt+H')), `重复的仍说「被其它程序占用」：${status}`);

        (h.el('.nav-btn[data-tab="settings"]') as unknown as HTMLElement).click();
        h.render();
        const rowOf = (id: string): HTMLElement =>
          h.el(`#${id}`).closest('.setting-row') as unknown as HTMLElement;
        const msg = (id: string): string =>
          (rowOf(id).querySelector('.setting-error-msg')?.textContent ?? '').trim();
        assert.equal(
          msg('set-hotkey-panel-opp'),
          fill(ZH['settings.hotkeyDuplicate']!, { accel: 'Alt+H', name: ZH['settings.hotkey']! }),
          '设置页没点名先占用这个组合的那一行',
        );
        assert.ok(h.el('#set-hotkey-panel-opp').classList.contains('is-invalid'));
        assert.equal(msg('set-hotkey'), '', '先占用的那一行照常注册，不挂错误');
        assert.equal(msg('set-hotkey-lock'), occupied('Ctrl+L'));
        h.show(baseState({ settings: { uiMode: 'expert' } }));
        (h.el('.nav-btn[data-tab="status"]') as unknown as HTMLElement).click();
        h.render();
      },
    );
  });
});
