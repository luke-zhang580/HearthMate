/**
 * r14-ovl-trial：WASM 悬浮层的试用开关（隐藏设置键 `overlayEngine`，缺省 `ts`）。
 *
 * - 开关关闭时悬浮层 / 面板页不变：宿主 `OVERLAY_PAGE` 仍是 `renderer/overlay.html`，出厂值与两份设置夹具都是 `ts`，
 *   选页函数只在取值恰好是 `wasm` 时才换页（宿主原生单测 `windows::tests::overlay_engine_*` 另锁行为）；
 * - 开关打开时载 hm-ui 悬浮层页 `overlay.html`（frontendDist 根，与 TS 页不同名）；
 * - stage 把悬浮层页与悬浮层包装进 `dist/tauri` 根、过 stageHtml 后 CSP 与 `tauri.conf.json` 逐字相同、引用与必需文件在位；
 * - 隐藏键只走设置登记面（SETTING_SCHEMA / 值域 / 隐藏登记），TS 设置页不露出；
 * - 真机验收计划 §3.11 节首是可执行步骤。
 *
 * 只用临时目录与仓库里的源文件，不跑 trunk / 浏览器 / cargo。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';
import { CONTRACT_VECTORS } from '../shared/contract/vectors.js';
import type { SettingRowSchema } from '../shared/contract/index.js';

/**
 * 设置页行表：r15 起唯一来源是宿主 `settings_ui_schema().rows`（TS `settingsMeta.SETTING_ROWS` 随主窗删除），
 * 经 ts_contract 生成的对拍向量读（宿主改行表不 bless 即红）。
 */
const SETTING_ROWS = (CONTRACT_VECTORS as unknown as { settingsUiRows: SettingRowSchema[] })
  .settingsUiRows;

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string) => fs.readFileSync(path.join(ROOT, rel), 'utf8');
const loadScript = <T>(rel: string): Promise<T> =>
  import(pathToFileURL(path.join(ROOT, rel)).href) as Promise<T>;

interface PageSpec {
  page: string;
  label: string;
  js: RegExp;
  wasm: RegExp;
  entry: string | null;
  required: readonly (readonly [string, string])[];
}
interface MainWindowLib {
  OVERLAY_PAGE: string;
  OVERLAY_PAGE_WASM: string;
  HM_UI_OVERLAY_SRC: string;
  HM_UI_INDEX_SRC: string;
  HM_UI_PAGES: { main: PageSpec; overlay: PageSpec };
  HM_UI_SKIP: readonly { re: RegExp; why: string }[];
  hmUiStagePlan(paths: string[]): { keep: string[]; skip: { rel: string; why: string }[] };
  cspOf(html: string): string | null;
  hmUiEntryRefs(html: string): { boot: { entry: string | null } | null };
  hmUiPageProblems(input: {
    html: string;
    exists: (rel: string) => boolean;
    expectCsp?: string;
    entry?: string;
  }): string[];
}
interface StageLib {
  tauriCsp(csp: string): string;
  stageHtml(html: string): string;
  stageHmUi(
    distDir: string,
    nextRoot: string,
    opts?: { expectCsp?: string },
  ): { staged: number; skipped: number };
  publishStage(nextRoot: string, stageRoot: string): void;
}
const lib = () => loadScript<MainWindowLib>('scripts/lib/mainWindow.mjs');
const stage = () => loadScript<StageLib>('scripts/stage-tauri-frontend.mjs');

const HOST_CSP = (
  JSON.parse(read('crates/hm-app/tauri.conf.json')) as { app: { security: { csp: string } } }
).app.security.csp;
const OVERLAY_SRC = read('crates/hm-ui/overlay.html');
const MAIN_JS = 'hm-ui-341cfd74561944d8.js';
const MAIN_WASM = 'hm-ui-341cfd74561944d8_bg.wasm';
const UI_CSP = /http-equiv="Content-Security-Policy"\s+content="([^"]+)"/.exec(
  read('crates/hm-ui/index.html'),
)?.[1];
assert.ok(UI_CSP, 'crates/hm-ui/index.html 缺 CSP meta');
/** trunk `--release` 的主窗页形状（属性去引号）。 */
const MAIN_HTML =
  `<!doctype html><html lang=zh-CN><meta charset=utf-8><meta content="${UI_CSP}" http-equiv=Content-Security-Policy>` +
  `<script data-hm-boot data-js=/${MAIN_JS} data-wasm=/${MAIN_WASM} src=/boot.js type=module></script>` +
  `</head><body></body></html>`;

/** 一棵假的 hm-ui dist：主窗页 + 悬浮层页（仓库真源码，trunk copy-file 原样拷）+ 两个包 + 样式 / 图标 / 纹理。 */
function fakeDist(dir: string, overrides: Record<string, string | null> = {}) {
  const files: Record<string, string | null> = {
    'index.html': MAIN_HTML,
    'overlay.html': OVERLAY_SRC,
    'boot.js': '// boot',
    [MAIN_JS]: 'export { initSync, __wbg_init as default };',
    [MAIN_WASM]: '\0asm',
    'hm-ui-overlay.js': 'export { initSync, __wbg_init as default };',
    'hm-ui-overlay_bg.wasm': '\0asm',
    'styles/tokens.css': ':root{}',
    'styles/components-main.css': '.a{}',
    'styles/main.css': 'body{}',
    'styles/components-overlay.css': '.b{}',
    'styles/overlay.css': 'body{}',
    'icons.svg': '<svg></svg>',
    'assets/skins/texture-1.jpg': 'jpg',
    'fixtures/overlay-replay.ndjson': '{}',
    ...overrides,
  };
  for (const [rel, body] of Object.entries(files)) {
    if (body === null) continue;
    fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
    fs.writeFileSync(path.join(dir, rel), body);
  }
}

function withTmp(name: string, run: (root: string) => void) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), name));
  try {
    run(root);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

test('r14-ovl-trial：开关关闭时页面不变——宿主出货页仍是 renderer/overlay.html，出厂与两份设置夹具都是 ts', async () => {
  const { OVERLAY_PAGE, OVERLAY_PAGE_WASM } = await lib();
  assert.equal(OVERLAY_PAGE, 'renderer/overlay.html');
  assert.equal(OVERLAY_PAGE_WASM, 'overlay.html');
  const windows = read('crates/hm-app/src/windows.rs');
  // 宿主两个常量与脚本侧同值；选页函数只认 "wasm"，其余一律出货页
  assert.match(windows, /pub const OVERLAY_PAGE: &str = "renderer\/overlay\.html";/);
  assert.match(windows, /pub const OVERLAY_PAGE_WASM: &str = "overlay\.html";/);
  assert.match(windows, /const OVERLAY_ENGINE_KEY: &str = "overlayEngine";/);
  assert.match(
    windows,
    /if engine\.and_then\(Value::as_str\) != Some\("wasm"\) \{\s*return OverlayPageChoice::Ts;/,
  );
  assert.match(windows, /Self::Ts \| Self::WasmMissing => OVERLAY_PAGE,/);
  // 出厂值：契约 Default、TS 冻结出厂夹具、契约往返饱和样本
  assert.match(read('crates/hm-contract/src/types.rs'), /overlay_engine: OverlayEngine::Ts,/);
  const tsDefaults = JSON.parse(read('crates/hm-app/tests/fixtures/ts-default-settings.json')) as {
    overlayEngine?: string;
  };
  assert.equal(tsDefaults.overlayEngine, 'ts');
  const sample = JSON.parse(read('crates/hm-core/tests/fixtures/appstate.sample.json')) as {
    settings: { overlayEngine?: string };
  };
  assert.equal(sample.settings.overlayEngine, 'ts');
  // tauri.conf.json 仍只声明主窗；悬浮层 / 面板是运行期建的窗
  const conf = JSON.parse(read('crates/hm-app/tauri.conf.json')) as {
    app: { windows: { label: string }[] };
  };
  assert.deepEqual(
    conf.app.windows.map((w) => w.label),
    ['main'],
  );
});

test('r14-ovl-trial：隐藏键只走设置登记面（SETTING_SCHEMA 末尾追加、值域 ts / wasm、隐藏登记），TS 设置页不露出', () => {
  const settings = read('crates/hm-domain/src/settings_rules.rs');
  const schema = /pub const SETTING_SCHEMA: &\[\(&str, SettingKind\)\] = &\[([\s\S]*?)\n\];/.exec(
    settings,
  )?.[1];
  assert.ok(schema, '没解析出 SETTING_SCHEMA');
  const keys = [...schema.matchAll(/\("(\w+)", SettingKind::(\w+)\)/g)].map((m) => [m[1], m[2]]);
  assert.ok(keys.length > 100, `只解析出 ${keys.length} 个设置键`);
  // 表只许在尾部追加：overlayEngine（r14）之后只能是之后按序追加的键（r15b 外审 UI2 加隐藏键 mainWinBounds）
  const at = keys.findIndex(([k]) => k === 'overlayEngine');
  assert.deepEqual(keys[at], ['overlayEngine', 'Enum']);
  assert.deepEqual(
    keys.slice(at + 1).map(([k]) => k),
    ['mainWinBounds'],
    '新键只许追加在表尾（追加了就把它补进这里）',
  );
  assert.match(settings, /"overlayEngine" => &\["ts", "wasm"\],/);
  const uiSchema = read('crates/hm-app/src/settings/ui_schema.rs');
  assert.match(uiSchema, /\("overlayEngine", HiddenReason::ConfigFileOnly\),/);
  assert.doesNotMatch(
    uiSchema,
    /key: Some\("overlayEngine"\)/,
    'overlayEngine 不该有设置行（只能改配置文件）',
  );
  assert.equal(
    SETTING_ROWS.some((row) => row.key === 'overlayEngine'),
    false,
    '设置页（宿主 settings_ui_schema 行表）不该有 overlayEngine 行',
  );
  // 悬浮层 / 面板角色的可写白名单不含它（WASM 悬浮层不能自己翻开关）
  const writable = /const OVERLAY_INPANEL_KEYS: \[&str; \d+\] = \[([\s\S]*?)\];/.exec(
    settings,
  )?.[1];
  assert.ok(writable);
  assert.doesNotMatch(writable, /overlayEngine/);
});

test('r14-ovl-trial：开关打开时载 hm-ui 悬浮层页——全屏层与面板都经 overlay_page_for 选页，面板照旧拼 ?panel=', () => {
  const windows = read('crates/hm-app/src/windows.rs');
  const body = (head: string) => {
    const rest = windows.split(head)[1];
    assert.ok(rest, `找不到 ${head}`);
    return rest.split('\n}\n')[0]!;
  };
  const overlay = body('pub fn create_overlay_window(');
  assert.match(overlay, /overlay_page_for\(app, OVERLAY_LABEL, engine\.as_ref\(\)\)/);
  assert.match(overlay, /WebviewUrl::App\(page\.into\(\)\)/);
  const panel = body('pub fn create_extra_panel_window(');
  assert.match(panel, /overlay_page_for\(app, panel\.label\(\), engine\.as_ref\(\)\)/);
  assert.ok(panel.includes('WebviewUrl::App(format!("{page}?{}", panel.search()).into())'));
  // 要 WASM 时：包里有 hm-ui 悬浮层页才换页（逐键查资源表，不用会回落根 index.html 的 AssetResolver::get）
  assert.match(windows, /Self::Wasm => OVERLAY_PAGE_WASM,/);
  const packaged = body('fn wasm_overlay_packaged(');
  assert.match(packaged, /resolver\.iter\(\)/);
  assert.doesNotMatch(packaged, /resolver\.get\(/);
});

test('r14-ovl-trial：装配——悬浮层页与悬浮层包随包，过 stageHtml 后 CSP 与宿主逐字相同，不碰 TS 的 renderer/overlay.html', async () => {
  const { hmUiStagePlan, HM_UI_SKIP, cspOf, hmUiEntryRefs } = await lib();
  const { stageHmUi } = await stage();
  const plan = hmUiStagePlan(['overlay.html', 'hm-ui-overlay.js', 'hm-ui-overlay_bg.wasm']);
  assert.deepEqual(plan.keep, ['overlay.html', 'hm-ui-overlay.js', 'hm-ui-overlay_bg.wasm']);
  assert.ok(!HM_UI_SKIP.some((r) => /overlay/.test(r.re.source)), '排除表里不该再有悬浮层规则');
  withTmp('hm-ovl-trial-', (root) => {
    const dist = path.join(root, 'dist');
    const next = path.join(root, 'next');
    fakeDist(dist);
    fs.mkdirSync(path.join(next, 'renderer'), { recursive: true });
    fs.writeFileSync(path.join(next, 'renderer', 'overlay.html'), 'ts-overlay');
    const got = stageHmUi(dist, next, { expectCsp: HOST_CSP });
    assert.equal(got.skipped, 1, '只排除 fixtures/');
    for (const rel of ['overlay.html', 'hm-ui-overlay.js', 'hm-ui-overlay_bg.wasm', 'index.html'])
      assert.ok(fs.existsSync(path.join(next, rel)), `${rel} 没装进来`);
    assert.equal(fs.existsSync(path.join(next, 'fixtures')), false);
    assert.equal(
      fs.readFileSync(path.join(next, 'renderer', 'overlay.html'), 'utf8'),
      'ts-overlay',
      'TS 悬浮层页被覆盖了',
    );
    const staged = fs.readFileSync(path.join(next, 'overlay.html'), 'utf8');
    assert.equal(cspOf(staged), HOST_CSP, '装配后的悬浮层页 CSP 不是宿主那份');
    assert.match(staged, /script-src 'self' 'wasm-unsafe-eval' tauri:/);
    assert.match(staged, /connect-src 'self' ipc: http:\/\/ipc\.localhost/);
    assert.equal(hmUiEntryRefs(staged).boot?.entry, 'overlay');
    // 只改了 CSP 那条 meta，其余逐字是源码
    assert.equal(staged.replace(HOST_CSP, ''), OVERLAY_SRC.replace(cspOf(OVERLAY_SRC)!, ''));

    // 缺悬浮层页 / 缺悬浮层样式 / 悬浮层页 CSP 走样：构建期红
    const cases: [Record<string, string | null>, RegExp][] = [
      [{ 'overlay.html': null }, /缺悬浮层页/],
      [
        { 'styles/components-overlay.css': null },
        /悬浮层装配自检失败[\s\S]*components-overlay\.css/,
      ],
      [{ 'hm-ui-overlay_bg.wasm': null }, /data-wasm 指向的 hm-ui-overlay_bg\.wasm 不存在/],
      [
        // 只换 meta 里那一处（节首注释里也写着 'wasm-unsafe-eval'）
        {
          'overlay.html': OVERLAY_SRC.replace(
            "script-src 'self' 'wasm-unsafe-eval'",
            "script-src 'self' 'unsafe-eval'",
          ),
        },
        /悬浮层页 CSP 与期望不一致/,
      ],
    ];
    cases.forEach(([overrides, re], i) => {
      const d = path.join(root, `dist-${i}`);
      fakeDist(d, overrides);
      assert.throws(() => stageHmUi(d, path.join(root, `next-${i}`), { expectCsp: HOST_CSP }), re);
    });
  });
});

test('r14-ovl-trial：发布——根 overlay.html 随入口最后发布；切回 TS 主窗（不装 hm-ui）时 live 里的悬浮层试用页被清', async () => {
  const { publishStage } = await stage();
  withTmp('hm-ovl-publish-', (root) => {
    const next = path.join(root, 'next');
    const live = path.join(root, 'live');
    fs.mkdirSync(path.join(next, 'renderer'), { recursive: true });
    fs.writeFileSync(path.join(next, 'renderer', 'overlay.html'), 'ts-overlay');
    fs.writeFileSync(path.join(next, 'overlay.html'), 'wasm-overlay');
    fs.writeFileSync(path.join(next, 'hm-ui-overlay.js'), 'glue');
    publishStage(next, live);
    assert.equal(fs.readFileSync(path.join(live, 'overlay.html'), 'utf8'), 'wasm-overlay');
    assert.equal(
      fs.readFileSync(path.join(live, 'renderer', 'overlay.html'), 'utf8'),
      'ts-overlay',
    );
    const tsOnly = path.join(root, 'next-ts');
    fs.mkdirSync(path.join(tsOnly, 'renderer'), { recursive: true });
    fs.writeFileSync(path.join(tsOnly, 'renderer', 'overlay.html'), 'ts-overlay');
    publishStage(tsOnly, live);
    assert.equal(fs.existsSync(path.join(live, 'overlay.html')), false);
    assert.equal(fs.existsSync(path.join(live, 'hm-ui-overlay.js')), false);
  });
  assert.match(
    read('scripts/stage-tauri-frontend.mjs'),
    // r15：TS 主窗页 renderer/index.html 已删，入口只剩 TS 悬浮层页 + hm-ui 两页
    /const HOST_FILES = \[\s*'renderer\/overlay\.html',\s*MAIN_PAGE,\s*OVERLAY_PAGE_WASM,?\s*\];/,
  );
});

test('r14-ovl-trial：CSP 一致——hm-ui 悬浮层页源码 CSP 与主窗页逐字相同，装配后等于宿主 CSP；入口页口径各管各的包', async () => {
  const { tauriCsp } = await stage();
  const { cspOf, hmUiPageProblems, HM_UI_PAGES, HM_UI_OVERLAY_SRC, HM_UI_INDEX_SRC } = await lib();
  assert.equal(HM_UI_OVERLAY_SRC, 'crates/hm-ui/overlay.html');
  const overlayCsp = cspOf(read(HM_UI_OVERLAY_SRC));
  assert.equal(overlayCsp, cspOf(read(HM_UI_INDEX_SRC)), '悬浮层页与主窗页源码 CSP 不同');
  assert.equal(tauriCsp(overlayCsp!), HOST_CSP);
  for (const directive of HOST_CSP.split(';')) {
    const [name, ...tokens] = directive.trim().split(/\s+/);
    assert.ok(!tokens.includes("'unsafe-eval'") && !tokens.includes("'unsafe-inline'"), name);
    assert.equal(tokens.includes("'wasm-unsafe-eval'"), name === 'script-src', name);
  }
  // TS 悬浮层页 meta 不带 'wasm-unsafe-eval'：放宽只落在 hm-ui 页上（页面 meta 与响应头取交集）
  assert.doesNotMatch(cspOf(read('src/renderer/overlay.html')) ?? '', /wasm-unsafe-eval/);

  assert.equal(HM_UI_PAGES.overlay.page, 'overlay.html');
  assert.equal(HM_UI_PAGES.overlay.entry, 'overlay');
  assert.deepEqual(
    HM_UI_PAGES.overlay.required.map(([rel]) => rel),
    [
      'styles/tokens.css',
      'styles/components-overlay.css',
      'styles/overlay.css',
      'icons.svg',
      'assets/skins/texture-1.jpg',
    ],
  );
  const all = () => true;
  assert.deepEqual(
    hmUiPageProblems({ html: OVERLAY_SRC, exists: all, expectCsp: overlayCsp!, entry: 'overlay' }),
    [],
  );
  const problems = (html: string, entry: string) =>
    hmUiPageProblems({ html, exists: all, entry }).join('\n');
  assert.match(
    problems(OVERLAY_SRC.replace(/\s+data-entry="overlay"/, ''), 'overlay'),
    /悬浮层页引导脚本的 data-entry 应为 overlay（实得 （不带））/,
  );
  assert.match(
    problems(
      OVERLAY_SRC.replace('data-js="/hm-ui-overlay.js"', `data-js="/${MAIN_JS}"`),
      'overlay',
    ),
    /data-js「\/hm-ui-341cfd74561944d8\.js」不是悬浮层包产物/,
  );
  assert.match(
    problems(MAIN_HTML.replace('data-hm-boot ', 'data-hm-boot data-entry=overlay '), 'main'),
    /主窗页引导脚本的 data-entry 应为 （不带）（实得 overlay）/,
  );
  assert.throws(() => problems(MAIN_HTML, 'status'), /只认 main \/ overlay/);
});

test('r14-ovl-trial：verify-production-build 核悬浮层页（源码 CSP 同源、产物自检、wasm 文件头）；体积门禁说明已同步', () => {
  const verify = read('scripts/verify-production-build.mjs');
  assert.match(verify, /cspOf\(read\(HM_UI_OVERLAY_SRC\)\),\s*uiCsp,/);
  assert.match(verify, /entry: 'overlay',/);
  assert.match(verify, /overlayRefs\.boot\.wasm/);
  const budget = JSON.parse(read('crates/hm-ui/size-budget.json')) as {
    packages: { overlay: { companions: { file: string; why: string }[] } };
  };
  for (const c of budget.packages.overlay.companions)
    assert.match(c.why, /r14 起.*随包/, `${c.file} 的说明没写随包`);
  assert.match(read('scripts/check-installer-size.mjs'), /r14-ovl-trial：[\s\S]*\+0\.4～0\.5 MB/);
});

test('r14-ovl-trial：真机验收计划 §3.11 节首是可执行的切换步骤（不再是「待编排者补」）', () => {
  const doc = read('docs/Windows真机验收计划-2026-09-22.md');
  const at = doc.indexOf('### 3.11 ');
  assert.ok(at > 0, '找不到 §3.11');
  const head = doc.slice(at, doc.indexOf('| #   |', at));
  assert.doesNotMatch(head, /待编排者补/);
  for (const must of [
    '"overlayEngine": "wasm"',
    '%APPDATA%\\HearthMate\\settings.json',
    '托盘图标 → 退出',
    '[windows] overlay 载 WASM 悬浮层（overlayEngine=wasm → overlay.html）',
    '回落 TS 悬浮层',
  ])
    assert.ok(head.includes(must), `§3.11 节首缺「${must}」`);
  // 文档里的日志原文与宿主源码一致
  const windows = read('crates/hm-app/src/windows.rs');
  assert.ok(
    windows.includes(
      '"[windows] {label} 载 WASM 悬浮层（overlayEngine=wasm → {OVERLAY_PAGE_WASM}）"',
    ),
  );
  assert.ok(windows.includes('{label} 回落 TS 悬浮层 {OVERLAY_PAGE}'));
});
