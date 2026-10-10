/**
 * 设置页 schema→UI 生成（docs/12 §3「CSS 与设置页的体量问题」）。
 *
 * index.html 里原有 1049 行手写设置 HTML（59 个 `.setting-row` / 57 个 `data-setting`），
 * 形态信息现在在 shared/settingsMeta.SETTING_ROWS，由 renderer/src/settingsRows.ts 生成。
 * 这里锁住生成结果与旧手写 HTML 的**契约面**：行结构、控件形态、既有 id 一个不少、
 * 宿主之外的手写行不被碰、重复生成幂等。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement, HTMLInputElement, HTMLLabelElement, HTMLSelectElement } from 'happy-dom';
import { Event } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import { SETTING_ROWS, type SettingRowMeta } from '../shared/settingsMeta';

type Doc = DomContext['document'];

const REPO = path.resolve(__dirname, '../..');

interface RowsModule {
  fillAllSettingRows(root?: unknown): void;
  fillSettingRows(group: string, host: HTMLElement): boolean;
  buildSettingRow(meta: SettingRowMeta): HTMLElement;
  ROWS_HOST_ATTR: string;
}

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

/** 文案缺失时 t() 回显键名，断言只看结构不看措辞 */
const I18N = new Proxy({} as Record<string, string>, { get: (_t, k: string) => k });

async function loadRows(): Promise<RowsModule> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({ i18n: I18N, lang: 'zh-CN' }));
  return importRenderer<RowsModule>('settingsRows.js');
}

const rowOf = (doc: Doc, id: string): HTMLElement =>
  doc.getElementById(id)!.closest('.setting-row') as unknown as HTMLElement;

test('生成后，SETTING_ROWS 里的每个 id / data-setting 都在文档里且各出现一次', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { fillAllSettingRows } = await loadRows();
    fillAllSettingRows();

    assert.ok(SETTING_ROWS.length >= 50, `只有 ${SETTING_ROWS.length} 行元数据，扫描不作数`);
    for (const meta of SETTING_ROWS) {
      const node = doc.getElementById(meta.id);
      assert.ok(node, `生成后仍缺 #${meta.id}`);
      assert.ok(node.closest('.setting-row'), `#${meta.id} 不在 .setting-row 里`);
      // 底图行写 skinBgImage，但值走文件对话框 IPC，没有可绑的输入控件
      if (meta.key && meta.control.kind !== 'image') {
        const hits = doc.querySelectorAll(`[data-setting="${meta.key}"]`);
        assert.equal(hits.length, 1, `data-setting="${meta.key}" 出现 ${hits.length} 次`);
      }
    }
    // 普通模式搬行 / 深链靠的就是这些 id，随手抽查几个跨组的
    for (const id of ['set-lang', 'set-overlay', 'set-hotkey', 'set-skin-base', 'set-obs-password'])
      assert.ok(doc.getElementById(id), `缺 #${id}`);
  });
});

test('行骨架与旧手写 HTML 同形：lbl / hnt / ctl / save-dot 各就各位', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { fillAllSettingRows } = await loadRows();
    fillAllSettingRows();

    const row = rowOf(doc, 'set-extra-windows');
    assert.equal(row.tagName, 'LABEL', '开关行是 <label>，点标签即切换');
    assert.ok(row.classList.contains('row'));
    assert.ok(row.classList.contains('dep'), '依赖灰显类要留着');
    assert.ok(row.classList.contains('dep-overlay'));
    assert.deepEqual(
      [...row.children].map((c) => (c as HTMLElement).className),
      ['lbl', 'hnt', 'ctl', 'save-dot'],
      '子节点顺序变了会打乱设置行栅格',
    );
    assert.equal((row.querySelector('.lbl') as HTMLElement).dataset.i18n, 'settings.extraWindows');
    assert.equal(
      (row.querySelector('.hnt') as HTMLElement).dataset.i18n,
      'settings.extraWindowsHint',
    );
    // 开关：.switch > input[type=checkbox] + .switch-knob
    const sw = row.querySelector('.ctl > .switch') as HTMLElement;
    assert.ok(sw);
    assert.equal((sw.children[0] as HTMLInputElement).type, 'checkbox');
    assert.equal((sw.children[1] as HTMLElement).className, 'switch-knob');
  });
});

test('各控件形态：range 带 min/max/step 与 -v 回显槽，select 选项带 data-i18n，number 带默认值', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { fillAllSettingRows } = await loadRows();
    fillAllSettingRows();

    const range = doc.getElementById('set-opacity') as unknown as HTMLInputElement;
    assert.equal(range.type, 'range');
    assert.deepEqual([range.min, range.max, range.step], ['0.4', '1', '0.02']);
    assert.ok(doc.getElementById('set-opacity-v'), 'range 少了 #<id>-v 百分比回显槽');
    assert.equal((doc.getElementById('set-opacity-v') as HTMLElement).className, 'val');

    const sel = doc.getElementById('set-skin-bg-fit') as unknown as HTMLSelectElement;
    assert.equal(sel.tagName, 'SELECT');
    assert.deepEqual(
      [...sel.options].map((o) => [o.value, (o as unknown as HTMLElement).dataset.i18n]),
      [
        ['cover', 'skin.fitCover'],
        ['contain', 'skin.fitContain'],
        ['tile', 'skin.fitTile'],
      ],
    );

    const port = doc.getElementById('set-http-overlay-port') as unknown as HTMLInputElement;
    assert.equal(port.type, 'number');
    assert.deepEqual([port.min, port.max], ['1024', '65535']);
    assert.equal((port as unknown as HTMLElement).dataset.settingDefault, '9666');

    // 语言不是 AppSettings 补丁键：不得挂 data-setting，否则会被声明式绑定顺手写进 set-setting
    const lang = doc.getElementById('set-lang') as unknown as HTMLElement;
    assert.equal(lang.dataset.setting, undefined);
    assert.deepEqual(
      [...(lang as unknown as HTMLSelectElement).options].map((o) => o.value),
      ['zh-CN', 'en-US'],
    );
  });
});

test('专用控件：分段带 role=radiogroup、密钥带眼睛、热键只读带清除、取色带色点与复位', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { fillAllSettingRows } = await loadRows();
    fillAllSettingRows();

    const seg = doc.getElementById('set-skin-base') as unknown as HTMLElement;
    assert.equal(seg.getAttribute('role'), 'radiogroup');
    assert.deepEqual(
      [...seg.children].map((c) => (c as HTMLElement).dataset.value),
      ['dark', 'light', 'auto'],
    );

    const secret = doc.getElementById('set-obs-password') as unknown as HTMLInputElement;
    assert.equal(secret.type, 'password');
    const eye = doc.getElementById('btn-obs-password-eye') as unknown as HTMLElement;
    assert.ok(eye, '密钥行少了显示 / 隐藏按钮');
    assert.equal(eye.dataset.i18nAria, 'a11y.toggleSecret', 'aria 要跟着语言走（U2）');

    const hotkey = doc.getElementById('set-hotkey') as unknown as HTMLInputElement;
    assert.equal(hotkey.readOnly, true, '热键框必须只读：手打的字符串不是合法 accelerator');
    assert.ok(doc.getElementById('btn-hotkey-clear'));

    // 强调色：6 个预设点 + 「恢复默认」都在 .color-dots 里；背景色行没有预设点，「恢复默认」直接挂 .ctl
    const accentRow = rowOf(doc, 'set-skin-accent');
    assert.equal(accentRow.querySelectorAll('.color-dots > .color-dot').length, 6);
    assert.ok(accentRow.querySelector('.color-dots > #btn-skin-accent-reset'));
    const bgRow = rowOf(doc, 'set-skin-bg-color');
    assert.equal(bgRow.querySelectorAll('.color-dots').length, 0);
    assert.ok(bgRow.querySelector('.ctl > #btn-skin-bg-color-reset'));
    // IR2-E-05：「恢复默认」是 24×24 的图标按钮（.btn.icon.sm），带复位图标与 tooltip，
    // 不再是 8×8、拿出厂色当底色的无字圆点（深色卡面上 ≈1.1:1、浅色基底下画黑点却复位成浅色）
    for (const [id, key] of [
      ['btn-skin-accent-reset', 'a11y.resetAccent'],
      ['btn-skin-bg-color-reset', 'a11y.resetBgColor'],
    ] as const) {
      const reset = doc.getElementById(id) as unknown as HTMLElement;
      assert.ok(
        reset.classList.contains('btn') && reset.classList.contains('icon'),
        `${id} 不是图标按钮`,
      );
      assert.ok(reset.classList.contains('sm'), `${id} 应为 24×24（.btn.icon.sm）`);
      assert.ok(!reset.classList.contains('color-dot'), `${id} 又成了色点`);
      assert.equal(reset.querySelector('svg use')?.getAttribute('href'), '#i-reset');
      assert.equal(reset.dataset.i18nTip, key, `${id} 缺 tooltip`);
      assert.ok(reset.getAttribute('data-tip'), `${id} 的 tooltip 没落地`);
      assert.equal(reset.dataset.i18nAria, key);
      assert.equal(reset.style.background, '', `${id} 不该再拿出厂色当底色`);
    }
    assert.ok(bgRow.querySelector('.ctl > #skin-bg-hex'), '背景色行少了十六进制回显槽');
  });
});

test('夹带节点跟着行一起生成：模块组两条小标题 + 卡组面板说明、奥秘助手说明挂在开关行上、主播组三条提示', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { fillAllSettingRows } = await loadRows();
    fillAllSettingRows();

    const titles = [...doc.querySelectorAll('[data-setting-rows="modules"] .section-title')];
    assert.deepEqual(
      titles.map((el) => (el as unknown as HTMLElement).dataset.i18n),
      ['settings.modules.deckPanel', 'settings.modules.oppBg'],
    );
    // 小标题必须落在它该领起的那一行前面
    assert.equal(
      (titles[1] as unknown as HTMLElement).nextElementSibling,
      rowOf(doc, 'set-show-secrets'),
    );

    // IR2-E-20：常驻的一次性迁移提示「不透明度 / 缩放 / 字号已移到外观组」已删；
    // 奥秘助手说明挂在「显示奥秘助手」行上，「点卡牌看大图」挪到「卡组面板」小标题下
    assert.equal(doc.querySelector('[data-setting-rows="overlay"] p.note'), null);
    assert.equal(
      rowOf(doc, 'set-show-secrets').querySelector('.hnt')?.getAttribute('data-i18n'),
      'settings.hint4',
    );
    const deckTip = (titles[0] as unknown as HTMLElement).nextElementSibling as HTMLElement | null;
    assert.equal(deckTip?.getAttribute('data-i18n'), 'settings.hint3');
    assert.equal(doc.querySelectorAll('[data-i18n="settings.hint3"]').length, 1);
    assert.equal(doc.querySelectorAll('[data-i18n="settings.hint4"]').length, 1);
    assert.equal(
      rowOf(doc, 'set-skin-bg-blur').querySelector('.hnt'),
      null,
      '「模糊仅作用于底图」应已删',
    );

    const hints = [...doc.querySelectorAll('[data-setting-rows="streamer"] p.hnt.hint')];
    assert.deepEqual(
      hints.map((el) => (el as unknown as HTMLElement).dataset.i18n),
      ['settings.streamerModeHint1', 'settings.streamerModeHint2', 'settings.streamerModeHint3'],
    );
  });
});

test('生成器只管自己的宿主：宿主之外的手写行原样不动，重复调用幂等', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { fillAllSettingRows, fillSettingRows } = await loadRows();
    // 别的工作包把行写在宿主之外——生成器不得碰它
    const host = doc.querySelector('[data-setting-rows="system"]')!;
    const foreign = doc.createElement('label');
    foreign.className = 'setting-row row';
    foreign.id = 'set-foreign-row';
    foreign.innerHTML = '<span class="lbl">别包的行</span>';
    host.parentElement!.append(foreign);

    fillAllSettingRows();
    const generated = host.children.length;
    assert.ok(generated > 0, '宿主没被填上');
    assert.ok(doc.getElementById('set-foreign-row'), '手写行被生成器吃掉了');

    // 幂等：再填一次既不重复也不清空（renderSettings 每次都会调到）
    assert.equal(fillSettingRows('system', host as unknown as HTMLElement), false);
    fillAllSettingRows();
    assert.equal(host.children.length, generated);
    assert.equal(doc.querySelectorAll('[data-setting="autoDetectDeck"]').length, 1);
  });
});

test('未知控件不会让整组停摆：宿主里已有内容时直接返回，缺宿主时静默跳过', async () => {
  await withDom('<div id="nowhere"></div>', async ({ document: doc }) => {
    const { fillAllSettingRows, fillSettingRows } = await loadRows();
    // 文档里一个宿主都没有：不抛
    fillAllSettingRows();
    const host = doc.getElementById('nowhere') as unknown as HTMLElement;
    assert.equal(fillSettingRows('data', host), true);
    assert.equal(
      host.querySelectorAll('.setting-row').length,
      SETTING_ROWS.filter((r) => r.group === 'data').length,
    );
    assert.equal(fillSettingRows('data', host), false, '已有内容即视为已生成');
  });
});

/* ───────────── 端到端：真 appSettings 跑在生成出来的行上 ───────────── */

interface AppSettingsModule {
  initAppSettings(host: Record<string, unknown>): void;
  bindSettingsEvents(): void;
  bindPrivacyEvents(): void;
  renderSettings(): void;
  revealSettingAnchor(anchorId: string): boolean;
}

/**
 * 一份「每个 SETTING_ROWS 键都有值」的设置对象。
 * 按元数据反推比手抄一份更稳：assertDataSettingsKnown 要求每个 data-setting 都能在
 * settings 里找到同名键，手抄漏一个就是一条与本用例无关的失败。
 */
function fakeSettings(patch: Record<string, unknown> = {}): Record<string, unknown> {
  const s: Record<string, unknown> = {
    lang: 'zh-CN',
    uiMode: 'expert',
    skinPreset: 'slate',
    counterModes: {},
    // index.html 里仍手写的那一个 data-setting（高级层 JSON 在折叠里，不是一行设置行）
    skinAdvancedJson: '{}',
  };
  for (const row of SETTING_ROWS) {
    if (!row.key) continue;
    const c = row.control;
    s[row.key] =
      c.kind === 'switch'
        ? true
        : c.kind === 'range' || c.kind === 'number'
          ? c.min
          : c.kind === 'select' || c.kind === 'seg'
            ? c.options[0]!.value
            : '';
  }
  return { ...s, ...patch };
}

async function bootSettings(
  doc: Doc,
  settings: Record<string, unknown>,
  httpUrl: string | null = null,
): Promise<AppSettingsModule> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  const state = {
    i18n: I18N,
    get lang(): string {
      return String(settings.lang ?? 'zh-CN');
    },
    settings,
    hs: { updateSourceConfigured: true, httpOverlayReady: true },
    game: {},
    cloud: {},
  };
  ctx.initSharedState(() => state);
  const mod = await importRenderer<AppSettingsModule>('appSettings.js');
  mod.initAppSettings({
    $: (sel: string) => doc.querySelector(sel),
    api: {
      setSetting: () => Promise.resolve({ ok: true }),
      setLang: () => Promise.resolve({ ok: true }),
      getMatchSummary: () => new Promise(() => {}),
    },
    scheduleRender: () => {},
    getHttpOverlayUrl: () => httpUrl,
    setHttpOverlayUrl: () => {},
    clearHttpOverlayUrlKey: () => {},
    maskedHttpOverlayUrl: (u: string) => u,
    syncCounterModesUi: () => {},
    replaceState: () => {},
  });
  return mod;
}

test('端到端：bindSettingsEvents 自己把行生成出来，assertDataSettingsKnown 不再对着空文档空跑', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await bootSettings(doc, fakeSettings());
    // 绑定发生在第一次 renderSettings 之前：行必须由 bindSettingsEvents 自己铺出来
    assert.equal(doc.querySelectorAll('[data-setting]').length, 1, '生成前只有手写的高级层 JSON');
    mod.bindSettingsEvents();
    assert.ok(
      doc.querySelectorAll('[data-setting]').length > 40,
      '绑定阶段没把设置行生成出来，后面全是 null',
    );
  });
});

test('端到端：renderSettings 把 state 铺进生成的控件（开关 / 滑杆 / 下拉 / 分段）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await bootSettings(
      doc,
      fakeSettings({ overlayEnabled: false, overlayOpacity: 0.6, skinBase: 'light' }),
    );
    mod.bindSettingsEvents();
    mod.renderSettings();

    assert.equal((doc.getElementById('set-overlay') as unknown as HTMLInputElement).checked, false);
    assert.equal(
      (doc.getElementById('set-showopp') as unknown as HTMLInputElement).checked,
      true,
      '另一个开关照常回显',
    );
    assert.equal((doc.getElementById('set-opacity') as unknown as HTMLInputElement).value, '0.6');
    assert.equal(
      (doc.getElementById('set-opacity-v') as unknown as HTMLElement).textContent,
      '60%',
      'range 的百分比回显槽要跟着走',
    );
    assert.equal(
      (doc.getElementById('set-skin-bg-fit') as unknown as HTMLSelectElement).value,
      'cover',
    );
    assert.equal((doc.getElementById('set-lang') as unknown as HTMLSelectElement).value, 'zh-CN');
    // 分段：选中项写 aria-checked + .on
    const seg = doc.getElementById('set-skin-base') as unknown as HTMLElement;
    const light = seg.querySelector('[data-value="light"]') as HTMLElement;
    assert.equal(light.getAttribute('aria-checked'), 'true');
    assert.ok(light.classList.contains('on'));
  });
});

test('端到端：深链能定位到生成出来的行（revealSettingAnchor）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await bootSettings(doc, fakeSettings());
    mod.bindSettingsEvents();
    mod.renderSettings();
    assert.equal(mod.revealSettingAnchor('set-obs-password'), true, '深链找不到生成的行');
    assert.equal(mod.revealSettingAnchor('set-memory-reader'), true);
    assert.equal(mod.revealSettingAnchor('set-not-a-real-anchor'), false);
  });
});

test('端到端：普通模式把平铺行搬进平铺容器，切回专家原位还原（两档裁决不变）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const settings = fakeSettings({ uiMode: 'normal' });
    const mod = await bootSettings(doc, settings);
    mod.bindSettingsEvents();
    mod.renderSettings();

    const flat = doc.getElementById('settings-normal');
    assert.ok(flat, '普通模式平铺容器没建出来');
    const moved = [...flat.querySelectorAll('.setting-row')];
    assert.ok(moved.length >= 10, `普通模式只搬了 ${moved.length} 行`);
    // set-clickthrough：普通模式也得能解锁（F2-02，此前锁上之后只剩托盘能解）
    for (const id of [
      'set-lang',
      'set-overlay',
      'set-clickthrough',
      'set-opacity',
      'set-hotkey',
      'set-skin-base',
      // 内存读取：D-19 放行进普通模式（F2-07 / F2-19：此前普通模式找不到关闭入口）
      'set-memory-reader',
    ]) {
      assert.ok(flat.querySelector(`#${id}`), `普通模式的平铺行里少了 #${id}（生成的行搬不过去）`);
    }
    // 内存读取的说明不得再是 C# 侧车时代的「需 .NET 编译 sidecar」，且要说清它管什么
    //（本文件的字典按键名回显：先确认行上挂的是那把键，再核对两份 locale 的正文）
    const memHintKey = (
      flat.querySelector('#set-memory-reader')?.closest('.setting-row') as
        HTMLElement | null | undefined
    )?.querySelector<HTMLElement>('.hnt')?.dataset.i18n;
    assert.equal(memHintKey, 'settings.memoryReaderHint');
    for (const lang of ['zh-CN', 'en-US']) {
      const dict = JSON.parse(
        fs.readFileSync(path.join(__dirname, `../../locales/${lang}.json`), 'utf8'),
      ) as Record<string, string>;
      const memHint = dict['settings.memoryReaderHint'] ?? '';
      assert.doesNotMatch(memHint, /\.NET|编译|sidecar/i, `${lang} 说明仍是侧车时代的：${memHint}`);
      assert.match(memHint, /竞技场|Arena/, `${lang} 说明没讲它用于什么：${memHint}`);
    }

    // 切回专家：行回到各自折叠组，平铺容器清空
    settings.uiMode = 'expert';
    mod.renderSettings();
    // 「显示内容」那一行是普通模式专属、由 appSettings 现场建的，本来就没有专家模式原位；
    // 其余行必须按锚点回到各自折叠组。
    assert.deepEqual(
      [...flat.querySelectorAll('.setting-row')].map((r) => (r as unknown as HTMLElement).id),
      ['set-detail-level'].map(() => ''),
      '除「显示内容」外还有行滞留在平铺容器里',
    );
    assert.ok(flat.querySelector('#set-detail-level'), '「显示内容」行不该被搬走');
    assert.ok(
      doc.querySelector('[data-setting-rows="overlay"] #set-overlay'),
      '#set-overlay 没回到悬浮层组的宿主里',
    );
    assert.ok(
      doc.querySelector('[data-setting-rows="system"] #set-lang'),
      '#set-lang 没回到系统组的宿主里',
    );
  });
});

/* ───────────── 声明式绑定的写回路径（docs/12 §5.2 Q3：把正则锁换成行为断言） ───────────── */

test('bindDataSettings：开关 / 下拉 / 数字 / 文本各按自己的类型写回；热键框不挂通用 change', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const writes: Record<string, unknown>[] = [];
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    const settings = fakeSettings();
    ctx.initSharedState(() => ({
      i18n: I18N,
      lang: 'zh-CN',
      settings,
      hs: { updateSourceConfigured: true },
      game: {},
      cloud: {},
    }));
    const mod = await importRenderer<AppSettingsModule>('appSettings.js');
    mod.initAppSettings({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        setSetting: (patch: Record<string, unknown>) => {
          writes.push(patch);
          return Promise.resolve({ ok: true });
        },
        setLang: () => Promise.resolve({ ok: true }),
        getMatchSummary: () => new Promise(() => {}),
      },
      scheduleRender: () => {},
      getHttpOverlayUrl: () => null,
      setHttpOverlayUrl: () => {},
      clearHttpOverlayUrlKey: () => {},
      maskedHttpOverlayUrl: (u: string) => u,
      syncCounterModesUi: () => {},
      replaceState: () => {},
    });
    mod.bindSettingsEvents();

    const fire = (id: string, type = 'change'): void => {
      doc.getElementById(id)!.dispatchEvent(new Event(type, { bubbles: true }));
    };

    const box = doc.getElementById('set-showopp') as unknown as HTMLInputElement;
    box.checked = false;
    fire('set-showopp');
    assert.deepEqual(writes.at(-1), { showOpponentPanel: false }, '开关写的是 checked');

    const sel = doc.getElementById('set-skin-bg-fit') as unknown as HTMLSelectElement;
    sel.value = 'tile';
    fire('set-skin-bg-fit');
    assert.deepEqual(writes.at(-1), { skinBgFit: 'tile' });

    const port = doc.getElementById('set-http-overlay-port') as unknown as HTMLInputElement;
    port.value = '4455';
    fire('set-http-overlay-port');
    assert.deepEqual(writes.at(-1), { httpOverlayPort: 4455 }, '数字框写的是数，不是字符串');
    // 清空 → 回落到 data-setting-default，而不是写 NaN
    port.value = '';
    fire('set-http-overlay-port');
    assert.deepEqual(writes.at(-1), { httpOverlayPort: 9666 });

    const text = doc.getElementById('set-obs-url') as unknown as HTMLInputElement;
    text.value = '  ws://host:1  ';
    fire('set-obs-url');
    assert.deepEqual(writes.at(-1), { obsUrl: 'ws://host:1' }, '文本框写回前要 trim');

    // 热键框只读：通用 change 不得挂上去（值只能由捕获逻辑写）
    const before = writes.length;
    const hotkey = doc.getElementById('set-hotkey') as unknown as HTMLInputElement;
    hotkey.value = '乱输的';
    fire('set-hotkey');
    assert.equal(writes.length, before, '只读热键框不该被通用 change 写回');
  });
});

test('IR-E2-01：滑杆已填段按 (value-min)/(max-min) 写 --fill，min/中值/max 三点都不是缺省 50%', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    // overlayOpacity 的 min/max 是 0.4/1（settingsMeta.ts），min 值就该是 0%，不是缺省 50%
    const settings = fakeSettings({ overlayOpacity: 0.4 });
    const mod = await bootSettings(doc, settings);
    mod.bindSettingsEvents();
    mod.renderSettings();

    const range = doc.getElementById('set-opacity') as unknown as HTMLInputElement;
    assert.equal(range.style.getPropertyValue('--fill'), '0%', 'min 值应写 0%');

    // 中值 0.7 = min + (max-min)/2
    settings.overlayOpacity = 0.7;
    mod.renderSettings();
    assert.equal(range.style.getPropertyValue('--fill'), '50%', '中值应写 50%');

    settings.overlayOpacity = 1;
    mod.renderSettings();
    assert.equal(range.style.getPropertyValue('--fill'), '100%', 'max 值应写 100%');

    // 拖动中（input 事件，尚未 change 落盘）也要实时更新，不必等 commit
    range.value = '0.4';
    range.dispatchEvent(new Event('input', { bubbles: true }));
    assert.equal(range.style.getPropertyValue('--fill'), '0%', 'input 事件应实时更新 --fill');
  });
});

test('applyDataSettingsFromState：从 state 铺值，但不覆盖正在编辑的输入框与在途写入', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const settings = fakeSettings({ obsUrl: 'ws://from-state:4455', showOpponentPanel: true });
    const mod = await bootSettings(doc, settings);
    mod.bindSettingsEvents();
    mod.renderSettings();
    const text = doc.getElementById('set-obs-url') as unknown as HTMLInputElement;
    assert.equal(text.value, 'ws://from-state:4455');

    // 焦点在输入框里时，后到的 state 不许把用户打了一半的内容顶掉
    text.value = '用户打到一半';
    (text as unknown as { focus(): void }).focus();
    settings.obsUrl = 'ws://later:4455';
    mod.renderSettings();
    assert.equal(text.value, '用户打到一半', '编辑中的输入框被 state 覆盖了');

    // 移开焦点后照常跟随
    (doc.getElementById('set-showopp') as unknown as { focus(): void }).focus();
    settings.obsUrl = 'ws://after-blur:4455';
    mod.renderSettings();
    assert.equal(text.value, 'ws://after-blur:4455');
  });
});

test('bindPrivacyEvents 单独调用也能自己把行生成出来（主播模式开关不走声明式绑定）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await bootSettings(doc, fakeSettings());
    // 故意不先调 bindSettingsEvents：隐私开关是 fail-close 的手工段，不能因为顺序就拿到 null
    mod.bindPrivacyEvents();
    assert.ok(doc.getElementById('set-streamer-mode'), '主播模式开关没被生成出来');
  });
});

test('renderSettings：HTTP overlay 关闭时即使残留 URL，复制/轮换按钮仍按依赖禁用', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const settings = fakeSettings({ httpOverlayEnabled: false });
    const mod = await bootSettings(doc, settings, 'http://127.0.0.1:9666/?token=old');
    mod.bindSettingsEvents();
    mod.renderSettings();
    const copy = doc.getElementById('btn-http-overlay-copy') as unknown as HTMLInputElement;
    const rotate = doc.getElementById('btn-http-overlay-rotate') as unknown as HTMLInputElement;
    assert.equal(copy.disabled, true, '依赖规则之后的 URL 回写又把复制按钮放开了');
    assert.equal(rotate.disabled, true, '依赖规则之后的 URL 回写又把轮换按钮放开了');

    settings.httpOverlayEnabled = true;
    mod.renderSettings();
    assert.equal(copy.disabled, false);
    assert.equal(rotate.disabled, false);
  });
});

test('设置搜索：切语言覆盖 label 后，按当前语言原文重建高亮', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc, window }) => {
    const settings = fakeSettings();
    const mod = await bootSettings(doc, settings);
    mod.bindSettingsEvents();
    mod.renderSettings();

    const search = doc.getElementById('settings-search') as unknown as HTMLInputElement;
    search.value = 'overlay';
    search.dispatchEvent(new window.Event('input', { bubbles: true }));
    const label = rowOf(doc, 'set-overlay').querySelector('.lbl') as HTMLElement;
    assert.ok(label.querySelector('mark'), '初始搜索没有高亮');

    // 模拟 app.ts 的 applyI18nAttrs：textContent 覆盖 mark，但 data-hl-text 仍是旧语种。
    label.textContent = 'Overlay enabled';
    settings.lang = 'en-US';
    mod.renderSettings();
    assert.equal(label.dataset.hlText, 'Overlay enabled');
    assert.equal(label.querySelector('mark')?.textContent, 'Overlay');
    assert.equal(label.textContent, 'Overlay enabled', '切语言后又写回了旧语种原文');
  });
});

test('IR-E2-10：设置分组导航的避让量按页头是否真的 sticky 定——sticky 时 72px，≤640 页头改 relative 后只留 16px', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await bootSettings(doc, fakeSettings());
    mod.bindSettingsEvents();
    mod.renderSettings();
    const fold = doc.querySelector(
      '.settings-fold[data-group="system"]',
    ) as unknown as HTMLElement & { scrollIntoView(options?: unknown): void };
    let scrolled = false;
    fold.scrollIntoView = () => {
      scrolled = true;
    };
    const head = doc.querySelector('#tab-settings .page-head') as unknown as HTMLElement;

    // happy-dom 不跑层叠：手动摆出「页头仍 sticky」（≥640 宽的常态）
    head.style.position = 'sticky';
    (doc.querySelector('.settings-nav [data-group="system"]') as unknown as HTMLElement).click();
    assert.equal(scrolled, true);
    assert.equal(fold.style.scrollMarginTop, '72px', '页头 sticky 时应避让 56+16=72px');

    // 摆出「页头已改 position:relative」（≤640 宽，§2.3）：不该再避让 72px，
    // 否则深链目标会停在视口下方 72px，露出上一段的尾巴（IR-E2-10）
    head.style.position = 'relative';
    (doc.querySelector('.settings-nav [data-group="system"]') as unknown as HTMLElement).click();
    assert.equal(fold.style.scrollMarginTop, '16px', '页头不再 sticky 时只该留 16px 呼吸位');
  });
});

test('演示模式开关（D5）：落在数据组、挂 metaDemoMode、文案与说明齐备', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { fillAllSettingRows } = await loadRows();
    fillAllSettingRows();

    const box = doc.getElementById('set-meta-demo-mode') as unknown as HTMLInputElement;
    assert.ok(box, '设置页缺「演示模式」开关——内置示例 meta 将没有任何入口可开');
    assert.equal(box.type, 'checkbox');
    assert.equal(box.dataset.setting, 'metaDemoMode');
    assert.equal(
      (box.closest('[data-setting-rows]') as unknown as HTMLElement).dataset.settingRows,
      'data',
      '演示模式说的是数据口径，应当留在数据组',
    );
    // 文案与说明都要有（示例 meta 是合成占位数，必须写清楚才不会被当成真数据）
    const row = rowOf(doc, 'set-meta-demo-mode');
    assert.ok(row.textContent.includes('settings.metaDemoMode'));
    assert.ok(row.textContent.includes('settings.metaDemoMode.tip'));
  });
});

test('D2-01：外观「基底」点浅色时，出厂深色背景色连同基底一起写，取色器回显跟着换', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const writes: Record<string, unknown>[] = [];
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    const settings = fakeSettings({
      skinBase: 'dark',
      skinBgMode: 'color',
      skinBgColor: '#151517',
      skinPreset: 'slate',
    });
    ctx.initSharedState(() => ({
      i18n: I18N,
      lang: 'zh-CN',
      settings,
      hs: { updateSourceConfigured: true },
      game: {},
      cloud: {},
    }));
    const mod = await importRenderer<AppSettingsModule>('appSettings.js');
    mod.initAppSettings({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        setSetting: (patch: Record<string, unknown>) => {
          writes.push(patch);
          return Promise.resolve({ ok: true });
        },
        setLang: () => Promise.resolve({ ok: true }),
        getMatchSummary: () => new Promise(() => {}),
      },
      scheduleRender: () => {},
      getHttpOverlayUrl: () => null,
      setHttpOverlayUrl: () => {},
      clearHttpOverlayUrlKey: () => {},
      maskedHttpOverlayUrl: (u: string) => u,
      syncCounterModesUi: () => {},
      replaceState: () => {},
    });
    mod.bindSettingsEvents();
    const light = doc.querySelector(
      '#set-skin-base [data-value="light"]',
    ) as unknown as HTMLElement;
    assert.ok(light, '找不到「基底 · 浅色」分段项');
    light.click();
    assert.deepEqual(
      writes.at(-1),
      { skinBase: 'light', skinBgColor: '#f2f2f5' },
      '只写 skinBase 时背景色还是出厂深色——侧栏浅底浅字 1.05:1（09-15 原症状）',
    );
    const input = doc.getElementById('set-skin-bg-color') as unknown as HTMLInputElement;
    assert.equal(input.value, '#f2f2f5', '取色器要回显新底色');
    assert.equal(doc.getElementById('skin-bg-hex')!.textContent, '#f2f2f5');
  });
});

test('D1-03：「复位悬浮层布局」补丁覆盖全部 overlayPos* / overlaySize* 键，值等于出厂值', async () => {
  // 对照面是 Rust 设置 schema（新位置键只登记在那边也要红）与出厂设置夹具
  const rust = fs.readFileSync(path.join(REPO, 'crates/hm-domain/src/settings_rules.rs'), 'utf8');
  const layoutKeys = [...rust.matchAll(/\("(overlay(?:Pos|Size)[A-Za-z]+)", SettingKind::/g)].map(
    (m) => m[1]!,
  );
  assert.ok(layoutKeys.length >= 10, `只从 settings_rules.rs 解析出 ${layoutKeys.length} 个布局键`);
  const defaults = JSON.parse(
    fs.readFileSync(
      path.join(REPO, 'crates/hm-app/tests/fixtures/ts-default-settings.json'),
      'utf8',
    ),
  ) as Record<string, unknown>;

  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const writes: Record<string, unknown>[] = [];
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({
      i18n: I18N,
      lang: 'zh-CN',
      settings: fakeSettings(),
      hs: { updateSourceConfigured: true },
      game: {},
      cloud: {},
    }));
    const mod = await importRenderer<AppSettingsModule>('appSettings.js');
    mod.initAppSettings({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        setSetting: (patch: Record<string, unknown>) => {
          writes.push(patch);
          return Promise.resolve({ ok: true });
        },
        setLang: () => Promise.resolve({ ok: true }),
        getMatchSummary: () => new Promise(() => {}),
      },
      scheduleRender: () => {},
      getHttpOverlayUrl: () => null,
      setHttpOverlayUrl: () => {},
      clearHttpOverlayUrlKey: () => {},
      maskedHttpOverlayUrl: (u: string) => u,
      syncCounterModesUi: () => {},
      replaceState: () => {},
    });
    mod.bindSettingsEvents();
    (doc.getElementById('btn-reset-overlay') as unknown as HTMLElement).click();
    await new Promise((r) => setTimeout(r, 0));
    (doc.getElementById('hm-modal-confirm') as unknown as HTMLElement).click();
    await new Promise((r) => setTimeout(r, 10));
    const patch = writes.find((w) => 'overlayPosDeck' in w);
    assert.ok(patch, '点确认后没有发出复位补丁');
    const missing = layoutKeys.filter((k) => !(k in patch));
    assert.deepEqual(
      missing,
      [],
      '这些布局键复位不到（对手手牌标记层误拖后只能手改 settings.json）',
    );
    for (const k of layoutKeys) assert.deepEqual(patch[k], defaults[k], `${k} 应复位为出厂值`);
  });
});

test('IR-G1c-06：SETTING_ROWS 的 min/max 与选项值域，与 Rust SETTING_NUM_RANGES / 枚举 / 白名单逐键对拍', () => {
  // 此前 settingsMeta.ts 的头注释指向已归档的 settingsSchema.test（IR-G1c-06），
  // 两侧的范围 / 值域改一边忘一边没有任何测试能拦住。这里按 rendererSettingsRows.test.ts
  // 已有的「TS 读 Rust 源码文本」惯例（见上面 D1-03 用例），对 SETTING_ROWS 里
  // range/number/select/seg 这几类控件与 Rust 的三张表逐键对拍。
  const rust = fs.readFileSync(path.join(REPO, 'crates/hm-domain/src/settings_rules.rs'), 'utf8');

  const numRangesBody =
    /SETTING_NUM_RANGES: &\[[^\]]*\] = &\[([\s\S]*?)\n\];/.exec(rust)?.[1] ?? '';
  const numRanges = new Map<string, { min: number; max: number }>();
  for (const m of numRangesBody.matchAll(
    /\("(\w+)",\s*([\d.]+),\s*([\d.]+),\s*(?:true|false)\)/g,
  )) {
    numRanges.set(m[1]!, { min: Number(m[2]), max: Number(m[3]) });
  }
  assert.ok(
    numRanges.size >= 5,
    `只从 settings_rules.rs 解析出 ${numRanges.size} 条 SETTING_NUM_RANGES`,
  );

  /** `fn <name>` 的函数体里 `"key" => &[...]` 这类 match 分支，取出 key → 值列表。 */
  function parseMatchArms(fnName: string): Map<string, string[]> {
    const body = new RegExp(`fn ${fnName}\\b[\\s\\S]*?\\{([\\s\\S]*?)\\n\\}`).exec(rust)?.[1] ?? '';
    const out = new Map<string, string[]>();
    for (const m of body.matchAll(/"([\w-]+)"\s*=>\s*&\[([\s\S]*?)\]/g)) {
      out.set(
        m[1]!,
        [...m[2]!.matchAll(/"([\w-]+)"/g)].map((v) => v[1]!),
      );
    }
    return out;
  }
  const enumValues = parseMatchArms('setting_enum_values');
  const whitelist = parseMatchArms('str_whitelist');
  assert.ok(enumValues.size >= 5, `只从 settings_rules.rs 解析出 ${enumValues.size} 条 enum 值域`);
  assert.ok(whitelist.size >= 3, `只从 settings_rules.rs 解析出 ${whitelist.size} 条白名单`);

  // 不是每个 Rust 侧的键都在设置页有一行控件（如 uiMode / onboardingStep 与云统计切片键
  // 是内部状态，不是用户可改的设置行），所以只对拍两边都有的键；扫描面本身另外断言非空，
  // 防止改动把交集悄悄清零。
  let numChecked = 0;
  let enumChecked = 0;
  for (const row of SETTING_ROWS) {
    if (!row.key) continue;
    const c = row.control;
    if ((c.kind === 'range' || c.kind === 'number') && numRanges.has(row.key)) {
      const expect = numRanges.get(row.key)!;
      assert.equal(c.min, expect.min, `${row.key} 的 min 与 Rust SETTING_NUM_RANGES 不一致`);
      assert.equal(c.max, expect.max, `${row.key} 的 max 与 Rust SETTING_NUM_RANGES 不一致`);
      numChecked++;
    }
    if (c.kind === 'select' || c.kind === 'seg') {
      const expect = enumValues.get(row.key) ?? whitelist.get(row.key);
      if (!expect) continue;
      const actual = c.options.map((o) => o.value);
      assert.deepEqual(
        [...actual].sort(),
        [...expect].sort(),
        `${row.key} 的选项值域与 Rust 不一致：TS=[${actual.join(',')}] Rust=[${expect.join(',')}]`,
      );
      enumChecked++;
    }
  }
  assert.ok(numChecked >= 5, `实际对拍到的数值范围键只有 ${numChecked} 个，扫描面可能坏了`);
  assert.ok(enumChecked >= 5, `实际对拍到的枚举值域键只有 ${enumChecked} 个，扫描面可能坏了`);
});

test('D1-06：每个 [data-setting] 原生控件都有可访问名（label 祖先 / aria-label / aria-labelledby / label[for]）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { fillAllSettingRows } = await loadRows();
    fillAllSettingRows();
    const controls = [
      ...doc.querySelectorAll('input[data-setting], select[data-setting], textarea[data-setting]'),
    ] as unknown as HTMLElement[];
    assert.ok(controls.length >= 40, `只扫到 ${controls.length} 个控件，扫描不作数`);
    const nameOf = (c: HTMLElement): string => {
      const aria = c.getAttribute('aria-label');
      if (aria?.trim()) return aria;
      const by = c.getAttribute('aria-labelledby');
      if (by) {
        // 静态 HTML 里 data-i18n 节点的文案由 applyI18n 在运行期填：有键即算有名
        const text = by
          .split(/\s+/)
          .map((id) => {
            const target = doc.getElementById(id) as unknown as HTMLElement | null;
            return target?.textContent || (target?.dataset.i18n ? `[${target.dataset.i18n}]` : '');
          })
          .join(' ')
          .trim();
        if (text) return text;
      }
      // 祖先 label 只在它的被标注控件就是本控件时才给名：隐式关联取 label 里第一个可标注元素
      //（button 也算），ⓘ 排在控件前时 label.control 是 ⓘ，祖先 label 再有字也给不到本控件
      //（R9-X5：此前这里只查 closest('label')，7 行开关 / 输入框 / 下拉失名没拦住）
      const label = c.closest('label') as unknown as HTMLLabelElement | null;
      if (label && label.control === c) {
        if (label.textContent.trim()) return label.textContent;
        // labelId 行的文案由 renderSettings 按 tOr 填（没有固定键）：有带 id 的 .lbl 即算有名
        if (label.querySelector('.lbl[id]')) return 'labelId';
      }
      if (c.id && doc.querySelector(`label[for="${c.id}"]`)) return 'label[for]';
      return '';
    };
    const nameless = controls
      .filter((c) => !nameOf(c).trim())
      .map((c) => `${c.tagName.toLowerCase()}#${c.id}（${c.dataset.setting}）`);
    assert.deepEqual(nameless, [], '这些控件读屏只报「滑块 55」「组合框」');
  });
});

/**
 * 行里第一个原生控件（ⓘ / 眼睛 / 清除 / 浏览这些按钮不算）的 id。
 * 用例只拿字符串和布尔值做断言：DOM 节点进 node:assert 时失败信息会被 inspect 整棵展开，内存吃爆。
 */
const nativeIdOf = (row: HTMLElement): string =>
  row.querySelector('.ctl input, .ctl select, .ctl textarea')?.id ?? '';

test('R9-X5：每个 label.setting-row 的 label.control 都是本行的原生控件，不是「更多说明 ⓘ」等按钮', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { fillAllSettingRows } = await loadRows();
    fillAllSettingRows();

    const rows = [...doc.querySelectorAll('label.setting-row')] as unknown as HTMLLabelElement[];
    assert.ok(rows.length >= 40, `只扫到 ${rows.length} 个 label 行，扫描不作数`);
    // 退回时实测 7 行带 ⓘ（dep-overlay 1 / dep-obs 2 / dep-twitch 1 / 普通 3）；一行不剩这条用例就白跑了
    const withMore = rows.filter((r) => r.querySelector('.hnt-more') !== null).length;
    assert.ok(withMore >= 7, `只有 ${withMore} 个 label 行带 ⓘ，扫描不作数`);

    const bad: string[] = [];
    for (const row of rows) {
      const where = nativeIdOf(row) || row.querySelector('.lbl')?.getAttribute('data-i18n') || '?';
      const control = row.control;
      const tag = control ? control.tagName : 'null';
      if (!/^(INPUT|SELECT|TEXTAREA)$/.test(tag)) {
        bad.push(`${where}: label.control = ${tag}.${control?.getAttribute('class') ?? ''}`);
        continue;
      }
      // 关联必须是显式 for、且落在本行之内：隐式关联取决于子节点顺序，往控件前塞个按钮就被抢走
      if (row.htmlFor !== control!.id) bad.push(`${where}: for="${row.htmlFor}" ≠ 控件 id`);
      if (!row.contains(control!)) bad.push(`${where}: for 指到了别的行`);
    }
    assert.deepEqual(bad, [], '这些 label 行点文字激活的不是原生控件，控件也因此失去可访问名');

    // 手写行：专家模式开关在 div 行里、ⓘ 不在 label.switch 内，不会被抢；但 label.switch 里没有字，
    // 可访问名靠 aria-labelledby 指回本行 .lbl
    const by = doc.getElementById('set-ui-mode')?.getAttribute('aria-labelledby') ?? '';
    const target = by ? doc.getElementById(by) : null;
    assert.equal(
      target?.getAttribute('data-i18n') ?? '',
      'settings.uiMode',
      '专家模式开关没有可访问名',
    );
    assert.equal(
      target?.closest('[data-ui-mode-row]') != null,
      true,
      '专家模式开关的 aria-labelledby 指到了别的行',
    );
  });
});

test('R9-X5：点「更多说明 ⓘ」不经 label 转发去切换开关 / 激活控件；点行文字仍转发到原生控件', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { fillAllSettingRows } = await loadRows();
    fillAllSettingRows();

    const rows = (
      [...doc.querySelectorAll('label.setting-row')] as unknown as HTMLLabelElement[]
    ).filter((r) => r.querySelector('.hnt-more') !== null);
    assert.ok(rows.length >= 7, `只有 ${rows.length} 个 label 行带 ⓘ，扫描不作数`);

    let switches = 0;
    const bad: string[] = [];
    for (const row of rows) {
      const id = nativeIdOf(row);
      const control = (id ? doc.getElementById(id) : null) as unknown as HTMLInputElement | null;
      const more = row.querySelector('.hnt-more') as unknown as HTMLElement;
      const lbl = row.querySelector('.lbl') as unknown as HTMLElement;
      if (!control) {
        bad.push(`${lbl.dataset.i18n ?? '?'}: 行里没有原生控件`);
        continue;
      }
      // 计 label 转发到控件上的点击（开关另看 checked；文本框 / 下拉只能看有没有被转发）
      let hits = 0;
      control.addEventListener('click', () => {
        hits += 1;
      });
      const isBox = control.type === 'checkbox';
      if (isBox) switches += 1;
      const before = control.checked === true;

      more.click();
      if (hits !== 0) bad.push(`#${id}: 点 ⓘ 被 label 转发到了控件（${hits} 次）`);
      if (isBox && (control.checked === true) !== before) bad.push(`#${id}: 点 ⓘ 切换了开关`);

      // 正向对照：点行文字照常转发——修前 label.control 是 ⓘ，这里转发不到控件
      hits = 0;
      lbl.click();
      if (hits !== 1) bad.push(`#${id}: 点行文字转发到控件 ${hits} 次（应为 1）`);
      if (isBox && (control.checked === true) === before) bad.push(`#${id}: 点行文字没有切换开关`);
    }
    assert.ok(switches >= 4, `带 ⓘ 的开关行只有 ${switches} 个，开关切换没真正验到`);
    assert.deepEqual(bad, []);
  });
});

test('D1-09：英文界面下外观组的回退原因行与高级层校验消息是英文（按 skin.issue.* 翻译）', async () => {
  const en = JSON.parse(fs.readFileSync(path.join(REPO, 'locales/en-US.json'), 'utf8')) as Record<
    string,
    string
  >;
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    // 炭金预设的强调色落在琥珀区 → 守卫把 warn 改橙，产出一条回退原因
    const settings = fakeSettings({
      lang: 'en-US',
      skinPreset: 'charcoal-gold',
      skinBase: 'dark',
      skinBgMode: 'color',
      skinBgColor: '#1a1614',
      skinAccent: '#e0a13a',
      skinClassScheme: 'frame',
      skinSemanticScheme: 'default',
      skinAdvancedJson: '{}',
      skinBgMask: 0.55,
      skinBgBlur: 6,
      overlayOpacity: 0.86,
    });
    ctx.initSharedState(() => ({
      i18n: en,
      lang: 'en-US',
      settings,
      hs: { updateSourceConfigured: true },
      game: {},
      cloud: {},
    }));
    const mod = await importRenderer<AppSettingsModule>('appSettings.js', { fresh: true });
    mod.initAppSettings({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        setSetting: () => Promise.resolve({ ok: true }),
        setLang: () => Promise.resolve({ ok: true }),
        getMatchSummary: () => new Promise(() => {}),
      },
      scheduleRender: () => {},
      getHttpOverlayUrl: () => null,
      setHttpOverlayUrl: () => {},
      clearHttpOverlayUrlKey: () => {},
      maskedHttpOverlayUrl: (u: string) => u,
      syncCounterModesUi: () => {},
      replaceState: () => {},
    });
    mod.bindSettingsEvents();
    mod.renderSettings();
    const notes = [...doc.querySelectorAll('#skin-warn-host .note')].map(
      (n) => (n as unknown as HTMLElement).textContent,
    );
    assert.ok(notes.length >= 1, '炭金预设应产出至少一条回退原因');
    for (const text of notes) assert.doesNotMatch(text, /[一-鿿]/, `英文界面出现中文：${text}`);
    assert.ok(
      notes.some((n) => /amber/i.test(n)),
      notes.join(' | '),
    );

    const ta = doc.getElementById('set-skin-json') as unknown as HTMLInputElement;
    ta.value = '{bad';
    (doc.getElementById('btn-skin-validate') as unknown as HTMLElement).click();
    const msg = doc.getElementById('skin-msg')?.textContent ?? '';
    assert.match(msg, /^JSON parse error: /, msg);
  });
});
