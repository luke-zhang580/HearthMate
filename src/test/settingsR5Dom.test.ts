/**
 * 设置页 r5 修复的主窗 DOM 用例（createMainApp + 假桥，真 index.html）。
 *
 * 覆盖：IR-E-04 + D2-30 #3（删「高级」死开关、计数器按 tone 五小节折叠、每个控件有绑定或填充）、
 * IR-E-22（开关一套结构、模式补丁一份包装）、IR-E-17（普通模式「简洁」档）、IR-G1c-08（多依赖取 AND）、
 * IR-H-09（取色器回显生效底色）、IR-E-18（取色预览不被 render 循环写回）、
 * IR-E-14 / IR-E-15（主播模式 / 皮肤 IPC 失败的反馈与文案）。
 *
 * 渲染层入口是页级单例：一个文件只建一次主窗，子用例按顺序推进（fixtures/entry 同口径）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import {
  baseState,
  defaultSettings,
  EN,
  fakeBridge,
  flush,
  ZH,
  type FakeBridge,
} from './fixtures/entry';
import type { AppSettings, AppState } from '../shared/contract/index.js';
import { COUNTER_TONES, SPECIAL_COUNTER_IDS, SPECIAL_COUNTER_TONE } from '../shared/counters.js';
import { UI_MODE_SHOW_KEYS, uiModeCounterModes, uiModeShowPatch } from '../shared/uiMode.js';
import { presetBgColor } from '../shared/skin.js';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), 'utf8');

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

/** 渲染层 TS 源码全文：控件「按 id 被代码引用」的静态证据（读值 / 回写型控件不一定挂监听） */
function rendererSources(): string {
  const out: string[] = [];
  const walk = (dir: string): void => {
    for (const name of fs.readdirSync(path.join(ROOT, dir))) {
      const rel = `${dir}/${name}`;
      if (fs.statSync(path.join(ROOT, rel)).isDirectory()) walk(rel);
      else if (rel.endsWith('.ts') && !rel.endsWith('.d.ts')) out.push(read(rel));
    }
  };
  walk('src/renderer/src');
  assert.ok(out.length > 40, `只扫到 ${out.length} 个渲染层源文件，扫描不作数`);
  return out.join('\n');
}

/** 专家模式的计数器表：模式基线（auto → always）上手调两格 never（回合 / 部落各一） */
function expertCounters(): AppSettings['counterModes'] {
  const modes = uiModeCounterModes('expert', () => 'auto');
  return {
    ...modes,
    spells: { ...modes.spells, mine: 'never' },
    dragons: { ...modes.dragons, opp: 'never' },
  };
}

interface Harness {
  ctx: DomContext;
  bridge: FakeBridge<object>;
  render(): void;
  show(next: AppState): void;
  text(sel: string): string;
  el(sel: string): HTMLElement;
  lastToast(): string;
  /** 最近一次带某个键的 setSetting 补丁 */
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

/** 专家模式基态（计数器组可见）；over 里的 settings 浅合并 */
function expertState(settings: Partial<AppSettings> = {}, seq = 1): AppState {
  return baseState(
    { settings: { uiMode: 'expert', counterModes: expertCounters(), ...settings } },
    seq,
  );
}

/** 派发一次冒泡的普通事件（input / change）：取本窗口的 Event 构造器 */
function dispatch(ctx: DomContext, el: HTMLElement, type: string): void {
  const Ev = (
    ctx.window as unknown as { Event: new (type: string, init: { bubbles: boolean }) => unknown }
  ).Event;
  el.dispatchEvent(new Ev(type, { bubbles: true }) as never);
}

test('设置页 r5：计数器五小节 / 死控件清零 / 模式档位 / 依赖 AND / 取色回显与预览 / 失败反馈', async (t) => {
  await withDom(hostBodyHtml('index'), async (ctx) => {
    // 「绑定」的运行期证据：记下所有挂过监听的节点（在建主窗之前装上）
    const listened = new WeakSet<object>();
    const etProto = (
      ctx.window as unknown as { EventTarget: { prototype: Record<string, unknown> } }
    ).EventTarget.prototype;
    const origAdd = etProto.addEventListener as (this: object, ...a: unknown[]) => unknown;
    etProto.addEventListener = function (this: object, ...a: unknown[]): unknown {
      listened.add(this);
      return origAdd.apply(this, a);
    };
    try {
      const h = await bootMain(ctx, expertState());
      (h.el('.nav-btn[data-tab="settings"]') as unknown as HTMLElement).click();
      h.render();

      await t.test(
        '拍板 IR-E-04：「高级」开关整行删掉（HTML / CSS / 文案一起），不留死控件',
        () => {
          assert.equal(ctx.document.getElementById('set-advanced'), null, '#set-advanced 仍在');
          assert.equal(ctx.document.querySelector('.settings-nav-advanced'), null);
          assert.doesNotMatch(
            read('src/renderer/index.html'),
            /set-advanced|settings-nav-advanced/,
          );
          for (const css of [
            'src/renderer/styles/main.css',
            'src/renderer/styles/components-main.css',
          ])
            assert.doesNotMatch(
              read(css),
              /settings-nav-advanced/,
              `${css} 仍有「高级」开关的样式`,
            );
          assert.equal(ZH['settings.advanced'], undefined, 'zh-CN 仍有「高级」文案');
          assert.equal(EN['settings.advanced'], undefined, 'en-US 仍有「高级」文案');
          // 设置导航只剩七个分组按钮
          assert.equal(
            ctx.document.querySelectorAll('.settings-nav .nav-btn[data-group]').length,
            7,
          );
        },
      );

      await t.test(
        '拍板 IR-E-04 / D2-30 #3：57 行按 tone 分进五个小节，#counter-modes 只留表头',
        () => {
          let total = 0;
          for (const tone of COUNTER_TONES) {
            const rows = [
              ...ctx.document.querySelectorAll(
                `.counter-tone-rows[data-tone="${tone}"] [data-counter-row]`,
              ),
            ].map((r) => (r as unknown as HTMLElement).dataset.counterRow);
            const want = SPECIAL_COUNTER_IDS.filter((id) => SPECIAL_COUNTER_TONE[id] === tone);
            assert.ok(want.length > 0, `${tone} 小节一个计数器都没有`);
            assert.deepEqual(rows, want, `${tone} 小节的行与分类表不一致`);
            total += rows.length;
          }
          assert.equal(total, SPECIAL_COUNTER_IDS.length, '有计数器没分进任何小节');
          assert.equal(
            ctx.document.querySelectorAll('#counter-modes [data-counter-row]').length,
            0,
            '行仍平铺在 #counter-modes',
          );
          // 每行仍是「名称 + 我方 / 对手两个下拉」
          const first = ctx.query<HTMLElement>('[data-counter-row="fatigue"]');
          assert.equal(first.querySelectorAll('select[data-counter-id]').length, 2);
        },
      );

      await t.test(
        '拍板 D2-30 #3：默认只展开含「已改动」项的小节，标题与组内总述写出改动数',
        () => {
          const fold = (tone: string) =>
            ctx.query<HTMLElement>(
              `details.fold[data-tone="${tone}"]`,
            ) as unknown as HTMLElement & {
              open: boolean;
            };
          const toneTotal = (tone: string): number =>
            SPECIAL_COUNTER_IDS.filter((id) => SPECIAL_COUNTER_TONE[id] === tone).length;
          // spells（回合）我方、dragons（部落）对手各改成 never：只有这两节展开
          assert.equal(fold('turn').open, true, '有改动的「回合」没展开');
          assert.equal(fold('tribe').open, true, '有改动的「部落」没展开');
          for (const tone of ['match', 'resource', 'card'])
            assert.equal(fold(tone).open, false, `没改动的 ${tone} 小节默认应收起`);
          const summary = (tone: string) =>
            (fold(tone).querySelector(':scope > summary')?.textContent ?? '').trim();
          assert.equal(
            summary('turn'),
            fill(ZH['settings.counterTone.summaryChanged']!, {
              tone: ZH['settings.counterTone.turn']!,
              total: toneTotal('turn'),
              n: 1,
            }),
          );
          assert.equal(
            summary('match'),
            fill(ZH['settings.counterTone.summary']!, {
              tone: ZH['settings.counterTone.match']!,
              total: toneTotal('match'),
            }),
          );
          assert.equal(
            h.text('#counter-modes-changed'),
            fill(ZH['settings.counterChanged']!, { n: 2, rest: SPECIAL_COUNTER_IDS.length - 2 }),
          );
          // 改一格：小节标题跟着变，但不替用户开合（首帧之后尊重手动开合）
          const died = ctx.query<HTMLElement>(
            'select[data-counter-id="died"][data-counter-side="mine"]',
          ) as unknown as HTMLElement & { value: string };
          died.value = 'never';
          dispatch(ctx, died as unknown as HTMLElement, 'change');
          assert.equal(fold('match').open, false);
          assert.equal(
            summary('match'),
            fill(ZH['settings.counterTone.summaryChanged']!, {
              tone: ZH['settings.counterTone.match']!,
              total: toneTotal('match'),
              n: 1,
            }),
          );
          const patch = h.lastPatchWith('counterModes')!
            .counterModes as AppSettings['counterModes'];
          assert.equal(patch.died.mine, 'never');
          assert.equal(patch.spells.mine, 'never', '以 state ⊕ 待确认层为底，别的改动不丢');
          // 宿主回流：待确认层撤掉
          h.show(
            expertState({
              counterModes: { ...expertCounters(), died: { mine: 'never', opp: 'always' } },
            }),
          );
        },
      );

      await t.test(
        'IR-E-04：index.html 里每个 input / select / textarea / details 都有绑定或填充',
        () => {
          const box = ctx.document.createElement('div');
          box.innerHTML = hostBodyHtml('index');
          const sources = rendererSources();
          const referenced = (id: string): boolean =>
            new RegExp(`['"\`]#?${id.replace(/[-]/g, '\\-')}['"\`]`).test(sources);
          const controls = [...box.querySelectorAll('input, select, textarea')];
          assert.ok(controls.length >= 20, `只扫到 ${controls.length} 个静态控件，扫描不作数`);
          const unbound: string[] = [];
          for (const c of controls) {
            const id = c.id;
            assert.ok(id, `静态控件缺 id：${c.outerHTML.slice(0, 80)}`);
            const live = ctx.document.getElementById(id);
            assert.ok(live, `#${id} 不在活文档里`);
            const ok = live.hasAttribute('data-setting') || listened.has(live) || referenced(id);
            if (!ok) unbound.push(`#${id}`);
          }
          assert.deepEqual(
            unbound,
            [],
            '这些控件既没有监听、没有 data-setting，也没有代码读写它：',
          );
          // details：除 summary 外得有内容；计数器的行容器必须真被填过
          const folds = [...box.querySelectorAll('details')];
          assert.ok(folds.length >= 10, `只扫到 ${folds.length} 个 details`);
          const empty: string[] = [];
          for (const f of folds) {
            const el = f as unknown as HTMLElement;
            const sel = el.id
              ? `#${el.id}`
              : el.dataset.group
                ? `details.settings-fold[data-group="${el.dataset.group}"]`
                : el.dataset.tone
                  ? `details.fold[data-tone="${el.dataset.tone}"]`
                  : '';
            assert.ok(sel, `认不出的 details：${el.outerHTML.slice(0, 80)}`);
            const live = ctx.query<HTMLElement>(sel);
            // 整块隐藏的折叠不是「用户看得到的空展开」：结论条「更多」只溢出一颗动作时直接平铺、菜单收起
            //（r8 NEW-ui-flow-03），留在 DOM 里的空菜单带 .hidden，不算
            if (live.classList.contains('hidden')) continue;
            const filled = [...live.children].some(
              (c) =>
                c.tagName !== 'SUMMARY' &&
                ((c.textContent ?? '').trim() !== '' ||
                  !!c.querySelector('input, select, textarea, button')),
            );
            const hollowRows = [...live.querySelectorAll('.counter-tone-rows')].some(
              (r) => r.childElementCount === 0,
            );
            if (!filled || hollowRows) empty.push(sel);
          }
          assert.deepEqual(empty, [], '这些折叠展开是空的：');
        },
      );

      await t.test(
        'IR-E-22：开关只剩一套结构（.switch > input + .switch-knob），.track 那套已删',
        () => {
          const switches = [...ctx.document.querySelectorAll('.switch')];
          assert.ok(switches.length > 10, `只找到 ${switches.length} 个开关`);
          for (const sw of switches) {
            assert.ok(
              sw.querySelector(':scope > .switch-knob'),
              `开关缺 .switch-knob：${sw.outerHTML}`,
            );
            assert.equal(sw.querySelector('.track'), null, `开关仍用 .track：${sw.outerHTML}`);
          }
          assert.ok(ctx.document.querySelector('#set-ui-mode + .switch-knob'));
          assert.doesNotMatch(read('src/renderer/styles/components-main.css'), /\.switch \.track/);
        },
      );

      await t.test(
        'IR-E-22 + IR2-G-03：模式补丁一份包装，切专家一键打开全部模块 / 计数器且叠待确认层（刚改的一格不被冲掉）；计数器表不在 app.ts',
        async () => {
          const normal = uiModeCounterModes('normal', () => 'auto');
          h.show(baseState({ settings: { uiMode: 'normal', counterModes: normal } }));
          // 普通模式下改一格（平铺布局里计数器组收起，控件仍在）：宿主还没回流
          const fatigue = ctx.query<HTMLElement>(
            'select[data-counter-id="fatigue"][data-counter-side="mine"]',
          ) as unknown as HTMLElement & { value: string };
          fatigue.value = 'never';
          dispatch(ctx, fatigue as unknown as HTMLElement, 'change');
          const box = h.el('#set-ui-mode') as unknown as HTMLElement & { checked: boolean };
          box.checked = true;
          dispatch(ctx, box as unknown as HTMLElement, 'change');
          await flush();
          const patch = h.lastPatchWith('uiMode')!;
          assert.equal(patch.uiMode, 'expert');
          // IR2-G-03（用户裁决：恢复一键开启）：专家补丁把 12 个 show* 全部打开（持续物 / 入场顺序 /
          // 发现助手 / 计数器也在内），不是只写 uiMode
          for (const [key, on] of Object.entries(uiModeShowPatch('expert')))
            assert.equal(patch[key], on, `切专家没有一键打开 ${key}`);
          for (const key of ['showEffects', 'showPlayOrder', 'showDiscover', 'showCounters'])
            assert.equal(patch[key], true, `切专家没有一键打开 ${key}`);
          const modes = patch.counterModes as AppSettings['counterModes'];
          assert.equal(
            modes.fatigue.mine,
            'never',
            '设置页模式补丁没叠待确认层，刚改的一格被冲成 always',
          );
          assert.equal(modes.played.mine, 'always', '专家补丁没把 auto 抬成 always');
          // 被改写键的旧值进「恢复上次设置」的 mode 快照（接受覆盖，但能退回）
          const slot = JSON.parse(String(patch.prevSettingsSnapshot)) as {
            mode?: Record<string, unknown>;
          };
          assert.equal(slot.mode?.uiMode, 'normal');
          assert.equal(slot.mode?.showEffects, false, '快照没存切换前的模块开关');
          assert.ok(slot.mode && 'counterModes' in slot.mode, '快照没存切换前的计数器表');
          const app = read('src/renderer/src/app.ts');
          assert.doesNotMatch(
            app,
            /uiModeCounterModes\(|uiModeShowPatch\(/,
            'app.ts 仍自己包模式补丁',
          );
          assert.doesNotMatch(app, /pendingCounterModes|function visSelect/, '计数器表仍在 app.ts');
          const settings = read('src/renderer/src/appSettings.ts');
          assert.equal(settings.match(/uiModeCounterModes\(/g)?.length, 1, '模式补丁包装不止一份');
          assert.equal(
            settings.match(/\.\.\.uiModeShowPatch\(mode\)/g)?.length,
            1,
            '模式补丁包装不止一份',
          );
          h.show(
            expertState({
              counterModes: { ...expertCounters(), fatigue: { mine: 'never', opp: 'always' } },
            }),
          );
        },
      );

      await t.test(
        '拍板 IR-E-17：普通模式「简洁」保留战棋面板与对手手牌标记，说明如实列出关掉的项',
        async () => {
          h.show(baseState({ settings: { uiMode: 'normal' } }));
          const seg = h.el('#set-detail-level');
          const click = async (level: string): Promise<Record<string, unknown>> => {
            (seg.querySelector(`[data-value="${level}"]`) as unknown as HTMLElement).click();
            await flush();
            return h.lastPatchWith('showGrave')!;
          };
          const lite = await click('lite');
          // 两档都显示：墓地、战棋面板、对手手牌标记（ROADMAP U2 / U10）
          for (const key of ['showGrave', 'showBgPanel', 'showOppHandMarkers'])
            assert.equal(lite[key], true, `简洁档关掉了 ${key}`);
          // 简洁档关掉的：对手面板 / 奥秘 / 回合计时 / 牌库推算 + 专家才有的四项
          for (const key of [
            'showOpponentPanel',
            'showSecrets',
            'showTimer',
            'showOppDeckGuess',
            'showEffects',
            'showPlayOrder',
            'showDiscover',
            'showCounters',
          ])
            assert.equal(lite[key], false, `简洁档没关 ${key}`);
          assert.ok(!('showSession' in lite), '档位不碰 showSession（它也管状态页今日会话）');
          // 标准档 = 普通模式补丁（defaultSettings 与 uiModeShowPatch(normal) 一致的既有约束）
          const standard = await click('standard');
          const normalPatch = uiModeShowPatch('normal') as Record<string, boolean>;
          const defaults = defaultSettings() as unknown as Record<string, unknown>;
          for (const key of Object.keys(normalPatch)) {
            assert.equal(standard[key], normalPatch[key], `标准档 ${key} 与普通模式补丁不一致`);
            assert.equal(defaults[key], normalPatch[key], `出厂 ${key} 与普通模式补丁不一致`);
          }
          assert.equal(
            Object.keys(standard).length,
            UI_MODE_SHOW_KEYS.length - 1,
            '档位应写满 show* 去掉 showSession',
          );
          // 说明：逐项列出简洁档比标准档少的模块，并写明两档都显示的三项
          const off = Object.keys(standard).filter(
            (k) => standard[k] === true && lite[k] === false,
          );
          assert.deepEqual(off.sort(), [
            'showOppDeckGuess',
            'showOpponentPanel',
            'showSecrets',
            'showTimer',
          ]);
          const hint = (
            seg.closest('.setting-row')?.querySelector('.hnt')?.textContent ?? ''
          ).trim();
          assert.equal(hint, ZH['settings.overlayDensityHint']);
          const ZH_WORDS: Record<string, string> = {
            showOpponentPanel: '对手面板',
            showSecrets: '奥秘',
            showTimer: '回合计时',
            showOppDeckGuess: '牌库推算',
          };
          const EN_WORDS: Record<string, string> = {
            showOpponentPanel: 'opponent panel',
            showSecrets: 'secrets',
            showTimer: 'turn timer',
            showOppDeckGuess: 'deck guess',
          };
          for (const key of off) {
            assert.ok(hint.includes(ZH_WORDS[key]!), `说明没写简洁档关掉的「${ZH_WORDS[key]}」`);
            assert.ok(
              EN['settings.overlayDensityHint']!.includes(EN_WORDS[key]!),
              `英文说明没写 ${EN_WORDS[key]}`,
            );
          }
          for (const word of ['墓地', '战棋面板', '手牌标记']) assert.ok(hint.includes(word), word);
          for (const word of ['graveyard', 'Battlegrounds panel', 'hand markers'])
            assert.ok(EN['settings.overlayDensityHint']!.includes(word), word);
          h.show(expertState());
        },
      );

      await t.test('IR-G1c-08：多依赖行取 AND —— 悬浮层关着时回合音量不能再用键盘改', () => {
        const vol = () =>
          h.el('#set-turn-volume') as unknown as HTMLElement & { disabled: boolean };
        h.show(expertState({ overlayEnabled: false, turnSound: true }));
        assert.equal(vol().disabled, true, '悬浮层关着、提示音开着时回合音量仍可改');
        assert.ok(vol().closest('.setting-row')?.classList.contains('off'));
        h.show(expertState({ overlayEnabled: true, turnSound: false }));
        assert.equal(vol().disabled, true);
        h.show(expertState({ overlayEnabled: true, turnSound: true }));
        assert.equal(vol().disabled, false);
        assert.equal(vol().closest('.setting-row')?.classList.contains('off'), false);
      });

      await t.test(
        'IR-H-09：浅色基底让位时「纯色」取色器回显实际生效底色，hex 旁标注跟随基底',
        () => {
          const input = () =>
            h.el('#set-skin-bg-color') as unknown as HTMLElement & { value: string };
          const effective = presetBgColor('slate', 'light');
          h.show(
            expertState({
              skinPreset: 'slate',
              skinBase: 'light',
              skinBgMode: 'color',
              skinBgColor: '#151517',
            }),
          );
          assert.equal(
            input().value.toLowerCase(),
            effective.toLowerCase(),
            '取色器仍回显 #151517',
          );
          assert.notEqual(input().value.toLowerCase(), '#151517');
          assert.equal(
            h.text('#skin-bg-hex'),
            fill(ZH['skin.bgFollowsBase']!, { color: effective }),
          );
          // 用户自己挑的底色（不让位）照旧回显存盘值
          h.show(expertState({ skinBase: 'dark', skinBgMode: 'color', skinBgColor: '#151517' }));
          assert.equal(input().value.toLowerCase(), '#151517');
          assert.equal(h.text('#skin-bg-hex'), '#151517');
        },
      );

      await t.test('IR-E-18：取色预览期间的 state 推送不把旧皮肤写回（对局中不闪）', () => {
        h.show(expertState());
        const root = ctx.document.documentElement as unknown as HTMLElement;
        const accent = (): string => root.style.getPropertyValue('--hm-accent');
        const before = accent();
        const picker = h.el('#set-skin-accent') as unknown as HTMLElement & { value: string };
        picker.value = '#30b0c7';
        dispatch(ctx, picker as unknown as HTMLElement, 'input');
        const previewed = accent();
        assert.notEqual(previewed, before, '前提：预览真的改了强调色');
        // 对局中每秒好几帧：设置没变的推送不该把预览写回旧色
        h.show(expertState({}, h.bridge.state.seq + 1));
        h.show({
          ...expertState(),
          hs: { ...h.bridge.state.hs, processRunning: false },
        } as AppState);
        assert.equal(accent(), previewed, 'render 循环把旧皮肤写回，预览闪回');
        // 落盘回流（设置变成预览值）：不重算也不跳色
        h.show(expertState({ skinAccent: '#30b0c7' }));
        assert.equal(accent(), previewed);
        h.show(expertState());
      });

      await t.test(
        'IR-E-14：开启主播模式写入失败 → 回滚并 toast 说明，不再只是开关自己弹回去',
        async () => {
          h.bridge.reply('setSetting', (patch) =>
            Promise.resolve(
              (patch as Record<string, unknown>).streamerMode === true
                ? { ok: false, error: 'write' }
                : { ok: true, error: null },
            ),
          );
          const box = h.el('#set-streamer-mode') as unknown as HTMLElement & { checked: boolean };
          box.checked = true;
          dispatch(ctx, box as unknown as HTMLElement, 'change');
          await flush();
          assert.equal(box.checked, false, '失败后开关应回滚');
          assert.ok(
            h.lastToast().includes(ZH['settings.streamerMode.enableFailed']!),
            `没有失败提示：${h.lastToast()}`,
          );
          h.bridge.reply('setSetting', () => Promise.resolve({ ok: true, error: null }));
        },
      );

      await t.test(
        'IR-E-14 / IR-E-15：皮肤导入导出 IPC 被拒不落致命横幅，失败文案按动作 / 原因码',
        async () => {
          const banner = () => h.el('#fatal-banner');
          h.bridge.reply('skinImport', () => Promise.reject(new Error('host panicked')));
          h.el('#btn-skin-import').click();
          await flush();
          assert.ok(banner().classList.contains('hidden'), '导入被拒落到了致命横幅');
          assert.ok(h.lastToast().includes(ZH['skin.err.import']!), h.lastToast());
          // 宿主说文件本身不对：不是「设置保存失败」
          h.bridge.reply('skinImport', () => Promise.resolve({ ok: false, error: 'baddata' }));
          h.el('#btn-skin-import').click();
          await flush();
          assert.ok(h.lastToast().includes(ZH['skin.err.importBadData']!), h.lastToast());
          assert.ok(!h.lastToast().includes(ZH['settings.saveFailed']!), h.lastToast());
          h.bridge.reply('skinExport', () => Promise.reject(new Error('host panicked')));
          h.el('#btn-skin-export').click();
          await flush();
          assert.ok(banner().classList.contains('hidden'), '导出被拒落到了致命横幅');
          assert.ok(h.lastToast().includes(ZH['skin.err.export']!), h.lastToast());
          h.bridge.reply('skinPickImage', () => Promise.reject(new Error('host panicked')));
          h.el('#btn-skin-bg-pick').click();
          await flush();
          assert.ok(banner().classList.contains('hidden'), '选图被拒落到了致命横幅');
        },
      );

      await t.test(
        'R10-X1：宿主皮肤闸不收的文件照修前（6fd4357b）处理——编辑框填入、逐条列 skin.issue.* 原因、不落盘、不弹 toast',
        async () => {
          const ta = () => h.el('#set-skin-json') as unknown as HTMLElement & { value: string };
          const advancedWrites = (): number =>
            h.bridge
              .argsOf('setSetting')
              .filter((a) => a[0] && 'skinAdvancedJson' in (a[0] as Record<string, unknown>))
              .length;
          /** 已有的 toast 打上标记，只看本次点击新弹的（toast 栈会留着前面子用例的几条） */
          const markToasts = (): void => {
            for (const el of Array.from(ctx.document.querySelectorAll('#toast-host .toast'))) {
              (el as unknown as HTMLElement).dataset.seen = '1';
            }
          };
          const freshToasts = (): string[] =>
            Array.from(ctx.document.querySelectorAll('#toast-host .toast'))
              .filter((el) => !(el as unknown as HTMLElement).dataset.seen)
              .map((el) => (el.textContent ?? '').trim());
          const errNotes = (): string[] =>
            Array.from(ctx.document.querySelectorAll('#skin-warn-host .note.err')).map((el) =>
              (el.textContent ?? '').trim(),
            );

          // ① 形状对、语义不对：宿主原文照回 + issues。修前宿主不验语义、渲染层照样填入并本地校验列原因；
          //    w3-host-skin 之后一度改成笼统的「不是合法的皮肤 JSON」toast、编辑框不动（验收退回 R10-X1）
          const bad = '{"surface":{"baseColor":"url(http://evil/x.png)"}}';
          const badColor = fill(ZH['skin.issue.badColor']!, { path: 'surface.baseColor' });
          h.bridge.reply('skinImport', () =>
            Promise.resolve({
              ok: true,
              error: null,
              json: bad,
              issues: [{ code: 'badColor', params: { path: 'surface.baseColor' } }],
            }),
          );
          markToasts();
          const writesBefore = advancedWrites();
          h.el('#btn-skin-import').click();
          await flush();
          assert.equal(ta().value, bad, '编辑框应照修前填入文件原文');
          assert.equal(advancedWrites(), writesBefore, '不合格的高级层不落盘');
          assert.ok(h.el('#skin-msg').classList.contains('err'), h.el('#skin-msg').className);
          assert.ok(h.text('#skin-msg').includes(badColor), h.text('#skin-msg'));
          const notes = errNotes();
          assert.equal(notes.length, 1, `逐条列原因：${notes.join(' | ')}`);
          assert.ok(notes[0]!.includes(badColor), notes[0]);
          const fresh = freshToasts();
          assert.ok(
            !fresh.some((s) => s.includes(ZH['skin.err.importBadData']!)),
            `语义不合格不再弹笼统的「不是合法的皮肤 JSON」：${fresh.join(' | ')}`,
          );
          assert.ok(
            !fresh.some((s) => s.includes(ZH['toast.imported']!)),
            `不合格不弹「已导入」：${fresh.join(' | ')}`,
          );

          // ② 两侧引擎漂移（本地放行、宿主不收）：以宿主为准——不落盘，列宿主给的原因
          h.bridge.reply('skinImport', () =>
            Promise.resolve({
              ok: true,
              error: null,
              json: '{}',
              issues: [{ code: 'maskOpaque' }],
            }),
          );
          markToasts();
          const writesBefore2 = advancedWrites();
          h.el('#btn-skin-import').click();
          await flush();
          assert.equal(ta().value, '{}');
          assert.equal(advancedWrites(), writesBefore2, '宿主不收的不落盘（落了也会被宿主闸摘掉）');
          assert.ok(h.el('#skin-msg').classList.contains('err'), h.el('#skin-msg').className);
          assert.ok(
            h.text('#skin-msg').includes(ZH['skin.issue.maskOpaque']!),
            h.text('#skin-msg'),
          );
          assert.ok(
            errNotes().some((s) => s.includes(ZH['skin.issue.maskOpaque']!)),
            errNotes().join(' | '),
          );
          assert.ok(!freshToasts().some((s) => s.includes(ZH['toast.imported']!)));

          // ③ 宿主收下（不带 issues）：照修前本地校验通过即落盘并弹「已导入」
          const good = '{"schemaVersion":1,"name":"夜"}';
          h.bridge.reply('skinImport', () =>
            Promise.resolve({ ok: true, error: null, json: good }),
          );
          markToasts();
          h.el('#btn-skin-import').click();
          await flush();
          assert.equal(
            h.lastPatchWith('skinAdvancedJson')?.skinAdvancedJson,
            good,
            '合格的照修前落盘',
          );
          // 真机上宿主落盘后回推一帧（state 回声），编辑框按回声里的值回填；假桥不自动回声，这里照推一帧
          h.show({
            ...h.bridge.state,
            settings: { ...h.bridge.state.settings, skinAdvancedJson: good },
          });
          assert.equal(ta().value, good);
          assert.ok(
            freshToasts().some((s) => s.includes(ZH['toast.imported']!)),
            freshToasts().join(' | '),
          );

          // ④ 形状不对（扩展名 / 超长 / 不是 JSON / 非对象）仍是宿主 baddata → 原来的笼统 toast，编辑框不动
          h.bridge.reply('skinImport', () => Promise.resolve({ ok: false, error: 'baddata' }));
          markToasts();
          h.el('#btn-skin-import').click();
          await flush();
          assert.equal(ta().value, good, 'baddata 不碰编辑框');
          assert.ok(
            freshToasts().some((s) => s.includes(ZH['skin.err.importBadData']!)),
            freshToasts().join(' | '),
          );
          h.bridge.reply('skinImport', () => Promise.resolve({ ok: false, error: 'cancel' }));
        },
      );

      await t.test(
        'P3-2：多键 set-setting 里 skinAdvancedJson 被宿主皮肤闸摘掉 → 列出原因、这一键记失败、不再提示「已保存」',
        async () => {
          const toastsNow = (): string[] =>
            Array.from(ctx.document.querySelectorAll('#toast-host .toast')).map((el) =>
              (el.textContent ?? '').trim(),
            );
          for (const el of Array.from(ctx.document.querySelectorAll('#toast-host .toast'))) {
            (el as unknown as HTMLElement).dataset.seen = '1';
          }
          const freshToasts = (): string[] =>
            Array.from(ctx.document.querySelectorAll('#toast-host .toast'))
              .filter((el) => !(el as unknown as HTMLElement).dataset.seen)
              .map((el) => (el.textContent ?? '').trim());
          // 皮肤画廊「恢复上一个」：快照里的高级层是旧版本留下的、过不了宿主闸（其余键照写）
          const bad = '{"schemaVersion":2}';
          h.show(
            expertState({
              prevSettingsSnapshot: JSON.stringify({
                __v: 2,
                skin: { skinAccent: '#112233', skinAdvancedJson: bad },
              }),
            }),
          );
          h.bridge.reply('setSetting', (patch) =>
            Promise.resolve(
              'skinAdvancedJson' in (patch as Record<string, unknown>)
                ? {
                    ok: true,
                    error: null,
                    skinIssues: [{ code: 'schemaVersionTooNew', params: { v: 2, max: 1 } }],
                  }
                : { ok: true, error: null },
            ),
          );
          h.el('#skin-presets .skin-card[data-role="restore"]').click();
          await flush();
          assert.equal(
            h.lastPatchWith('skinAdvancedJson')?.skinAdvancedJson,
            bad,
            '前提：恢复补丁带着高级层',
          );
          const reason = fill(ZH['skin.issue.schemaVersionTooNew']!, { v: 2, max: 1 });
          assert.ok(h.el('#skin-msg').classList.contains('err'), h.el('#skin-msg').className);
          assert.ok(h.text('#skin-msg').includes(reason), h.text('#skin-msg'));
          assert.ok(
            Array.from(ctx.document.querySelectorAll('#skin-warn-host .note.err')).some((el) =>
              (el.textContent ?? '').includes(reason),
            ),
            '逐条列原因（.note.err）',
          );
          const fresh = freshToasts();
          assert.ok(
            fresh.some((s) => s.includes(ZH['toast.settingFailed']!)),
            `被摘的那一键按失败提示：${fresh.join(' | ')} / 全部：${toastsNow().join(' | ')}`,
          );
          assert.ok(
            !fresh.some((s) => s.includes(ZH['toast.saved']!)),
            `高级层没写成不该提示「已保存」：${fresh.join(' | ')}`,
          );
          h.bridge.reply('setSetting', () => Promise.resolve({ ok: true, error: null }));
          h.show(expertState());
        },
      );

      await t.test(
        'IR-E-15：导入卡组时引擎未就绪（unavailable）不再说成「无法识别卡组码」',
        async () => {
          h.bridge.reply('importDeck', () => Promise.resolve({ ok: false, error: 'unavailable' }));
          const ta = h.el('#deck-import') as unknown as HTMLElement & { value: string };
          ta.value = 'AAECAR8AAAA=';
          h.render();
          h.el('#btn-import').click();
          await flush();
          assert.ok(h.lastToast().includes(ZH['deck.import.unavailable']!), h.lastToast());
          assert.ok(!h.lastToast().includes(ZH['deck.import.err']!), h.lastToast());
        },
      );
    } finally {
      etProto.addEventListener = origAdd;
    }
  });
});
