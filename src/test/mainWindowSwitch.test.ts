/**
 * r13 w3-switch：主窗切到 WASM（hm-ui）的接线锁；r15 删掉 TS 主窗后去掉了一行回退。
 *
 * - `crates/hm-app/tauri.conf.json` 主窗的 `url`（`scripts/lib/mainWindow.mjs`）只能是 `index.html`（WASM）：写回 r13 的
 *   回退值 `renderer/index.html` 在构建期即抛（TS 主窗已删，回退需 revert 删除提交），构建脚本、装配、自检、
 *   cascade-smoke 都经它核对；
 * - `scripts/build-ui.mjs` 的 trunk 参数 / 环境；
 * - hm-ui 产物的装配口径（排除样例 / 字典、主窗页过 stageHtml、CSP 与宿主逐字相同、必需文件在位；r14-ovl-trial 起悬浮层页
 *   与悬浮层包随包，试用开关的锁在 overlayEngineTrial.test.ts）；
 * - 主窗页入口解析兼容 trunk `--release` 去掉引号的写法。
 *
 * 只用临时目录与字符串夹具，不跑 trunk / 浏览器。CSP 三份同源的锁在 tauriBridge.test.ts 的 D1-19，CI 作业的锁在
 * ciWorkflows.test.ts。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string) => fs.readFileSync(path.join(ROOT, rel), 'utf8');
const loadScript = <T>(rel: string): Promise<T> =>
  import(pathToFileURL(path.join(ROOT, rel)).href) as Promise<T>;

interface EntryRefs {
  scripts: {
    src: string | null;
    type: string | null;
    boot: boolean;
    js: string | null;
    wasm: string | null;
    entry: string | null;
    inline: boolean;
  }[];
  boot: {
    src: string | null;
    js: string | null;
    wasm: string | null;
    entry: string | null;
  } | null;
  bootCount: number;
  preloads: (string | null)[];
  csp: string | null;
}
interface MainWindowLib {
  MAIN_PAGE: string;
  REMOVED_TS_MAIN_PAGE: string;
  OVERLAY_PAGE: string;
  HM_UI_REQUIRED: readonly (readonly [string, string])[];
  mainWindowUrl(conf: unknown): string;
  assertMainPage(url: string): string;
  mainPage(root: string): string;
  hmUiStagePlan(paths: string[]): { keep: string[]; skip: { rel: string; why: string }[] };
  tagAttr(tag: string, name: string): string | null;
  cspOf(html: string): string | null;
  cspAddToken(csp: string, directive: string, token: string): string;
  distRelOf(ref: string | null): string | null;
  hmUiEntryRefs(html: string): EntryRefs;
  hmUiPageProblems(input: {
    html: string;
    exists: (rel: string) => boolean;
    expectCsp?: string;
    entry?: 'main' | 'overlay';
  }): string[];
}
interface BuildUiLib {
  parseArgs(
    argv: string[],
    env: Record<string, string | undefined>,
  ): { dev: boolean; locked: boolean };
  trunkArgs(opts?: { dev?: boolean; locked?: boolean }): string[];
  trunkEnv(env: Record<string, string | undefined>): Record<string, string | undefined>;
}
interface StageLib {
  tauriCsp(csp: string): string;
  stageHmUi(
    distDir: string,
    nextRoot: string,
    opts?: { expectCsp?: string },
  ): { staged: number; skipped: number };
}
const lib = () => loadScript<MainWindowLib>('scripts/lib/mainWindow.mjs');

/** hm-ui 主窗页源码 CSP（与 crates/hm-ui/index.html 同一串）。 */
const UI_CSP = (() => {
  const csp = /http-equiv="Content-Security-Policy"\s+content="([^"]+)"/.exec(
    read('crates/hm-ui/index.html'),
  )?.[1];
  assert.ok(csp, 'crates/hm-ui/index.html 缺 CSP meta');
  return csp;
})();

const JS = 'hm-ui-341cfd74561944d8.js';
const WASM = 'hm-ui-341cfd74561944d8_bg.wasm';
/** trunk `--release` 的真实产物形状（int/r12 构建的 dist/index.html，属性值去了引号；hash 照抄、SRI 截短）。 */
const MINIFIED = (csp: string) =>
  `<!doctype html><html lang=zh-CN><meta charset=utf-8><meta content="${csp}" http-equiv=Content-Security-Policy>` +
  `<title>HearthMate</title><link href=data:, rel=icon>` +
  `<script data-hm-boot data-js=/${JS} data-wasm=/${WASM} src=/boot.js type=module></script>` +
  `<link crossorigin href=/${JS} integrity=sha384-omjAWOwc rel=modulepreload>` +
  `<link as=fetch crossorigin href=/${WASM} integrity=sha384-e4IoTJYV rel=preload type=application/wasm>` +
  `</head><body></body></html>`;
/** 同一页的源码式写法（属性带引号，trunk debug 档不压缩时的形状）。 */
const QUOTED = (csp: string) =>
  `<!doctype html><html lang="zh-CN"><head><meta http-equiv="Content-Security-Policy" content="${csp}" />` +
  `<script type="module" src="/boot.js" data-hm-boot data-js="/${JS}" data-wasm="/${WASM}"></script>` +
  `<link crossorigin href="/${JS}" rel="modulepreload"></head><body></body></html>`;

/** 一棵假的 hm-ui dist（含不该进包的样例 / 字典 / trunk 残留；悬浮层页取仓库里的真源码——trunk copy-file 原样拷贝）。 */
function fakeDist(dir: string, html: string, omit: string[] = []) {
  const files: Record<string, string> = {
    'index.html': html,
    'boot.js': '// boot',
    [JS]: 'export { initSync, __wbg_init as default };',
    [WASM]: '\0asm',
    'styles/tokens.css': ':root{}',
    'styles/components-main.css': '.a{}',
    'styles/main.css': 'body{}',
    'styles/components-overlay.css': '.b{}',
    'styles/overlay.css': 'body{}',
    'icons.svg': '<svg></svg>',
    'assets/skins/texture-1.jpg': 'jpg',
    'overlay.html': read('crates/hm-ui/overlay.html'),
    'hm-ui-overlay.js': '// overlay',
    'hm-ui-overlay_bg.wasm': '\0asm',
    'fixtures/deck-frame.json': '{}',
    'samples/appstate.sample.json': '{}',
    'locales/zh-CN.json': '{}',
    '.stage/leftover.js': '',
  };
  for (const [rel, body] of Object.entries(files)) {
    if (omit.includes(rel)) continue;
    fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
    fs.writeFileSync(path.join(dir, rel), body);
  }
}

test('w3-switch ④ / r15：主窗页只认 index.html（WASM），r13 的回退值 renderer/index.html 与其余取值直接抛', async () => {
  const { mainWindowUrl, assertMainPage, MAIN_PAGE, REMOVED_TS_MAIN_PAGE, OVERLAY_PAGE } =
    await lib();
  assert.equal(MAIN_PAGE, 'index.html');
  assert.equal(REMOVED_TS_MAIN_PAGE, 'renderer/index.html');
  assert.equal(OVERLAY_PAGE, 'renderer/overlay.html');
  const conf = (url?: string) => ({
    app: {
      windows: [
        { label: 'other', url: 'x.html' },
        { label: 'main', ...(url ? { url } : {}) },
      ],
    },
  });
  assert.equal(mainWindowUrl(conf('renderer/index.html')), 'renderer/index.html');
  assert.equal(mainWindowUrl(conf()), 'index.html', 'Tauri 缺省 url 是 index.html');
  assert.throws(() => mainWindowUrl({ app: { windows: [{ label: 'x' }] } }), /label="main"/);
  assert.throws(() => mainWindowUrl({}), /app\.windows/);
  assert.equal(assertMainPage('index.html'), 'index.html');
  assert.equal(assertMainPage('/index.html?x=1'), 'index.html');
  // TS 主窗 r15 已删：写回一行回退要报得出「回退需 revert」，而不是装配出一个主窗页不存在的 frontendDist
  assert.throws(() => assertMainPage('renderer/index.html'), /r15 已删除的 TS 主窗页[\s\S]*revert/);
  assert.throws(() => assertMainPage('renderer/overlay.html'), /不是 WASM 主窗/);
  assert.throws(() => assertMainPage('wasm/index.html'), /不是 WASM 主窗/);
});

test('w3-switch ②④ / r15：tauri.conf.json 只有主窗一扇窗、label 仍是 main，url 是 WASM 主窗页；悬浮层页仍是 TS', async () => {
  const { mainWindowUrl, assertMainPage, mainPage } = await lib();
  const conf = JSON.parse(read('crates/hm-app/tauri.conf.json')) as {
    app: { windows: { label: string; url?: string }[] };
  };
  assert.equal(conf.app.windows.length, 1);
  assert.equal(conf.app.windows[0]!.label, 'main');
  assert.equal(assertMainPage(mainWindowUrl(conf)), 'index.html');
  assert.equal(mainPage(ROOT), 'index.html');
  assert.match(
    read('crates/hm-app/src/windows.rs'),
    /pub const OVERLAY_PAGE: &str = "renderer\/overlay\.html";/,
  );
  // build.rs 编译期核的主窗入口与构建脚本同一页
  const buildRs = read('crates/hm-app/build.rs');
  assert.match(buildRs, /const MAIN_ENTRY: &str = "index\.html";/);
  assert.match(buildRs, /dist\.join\(MAIN_ENTRY\)/);
  assert.doesNotMatch(
    buildRs,
    /dist\.join\("renderer\/index\.html"\)/,
    'build.rs 又写死了 TS 主窗',
  );
  // 文档写明 TS 主窗已删、回退需 revert（不再是改一行）
  const doc = read('docs/rust/main-window-switch.md');
  assert.match(doc, /回退需 revert/);
  assert.doesNotMatch(doc, /回退只改这一行/);
});

test('w3-switch ①：build:ui 的 trunk 参数 / 环境（release 缺省、--dev、CI 自动 --locked、HM_UI_TARGET_DIR）', async () => {
  const { parseArgs, trunkArgs, trunkEnv } = await loadScript<BuildUiLib>('scripts/build-ui.mjs');
  assert.deepEqual(trunkArgs(), ['--skip-version-check', 'build', '--release']);
  assert.deepEqual(trunkArgs({ dev: true }), ['--skip-version-check', 'build']);
  assert.deepEqual(trunkArgs({ locked: true }), [
    '--skip-version-check',
    'build',
    '--release',
    '--locked',
  ]);
  assert.deepEqual(parseArgs(['--dev'], {}), { dev: true, locked: false });
  // r15：主窗只有 WASM 一种，`--force`（主窗是 TS 时照跑）随之去掉
  assert.deepEqual(parseArgs(['--locked'], {}), { dev: false, locked: true });
  assert.equal(parseArgs([], { CI: 'true' }).locked, true);
  for (const off of ['', '0', 'false', 'FALSE'])
    assert.equal(parseArgs([], { CI: off }).locked, false, off);
  assert.equal(
    trunkEnv({ HM_UI_TARGET_DIR: '/data/x', CARGO_TARGET_DIR: '/y' }).CARGO_TARGET_DIR,
    '/data/x',
  );
  assert.equal(trunkEnv({ CARGO_TARGET_DIR: '/y' }).CARGO_TARGET_DIR, '/y');
  assert.equal(trunkEnv({}).CARGO_TARGET_DIR, undefined);
  const pkg = JSON.parse(read('package.json')) as { scripts: Record<string, string> };
  assert.equal(pkg.scripts['build:ui'], 'node scripts/build-ui.mjs');
});

test('w3-switch ①③：hm-ui 产物排除样例 / 字典 / 隐藏残留，其余进包（parity P1-③；r14 起悬浮层页与悬浮层包随包）', async () => {
  const { hmUiStagePlan } = await lib();
  const plan = hmUiStagePlan([
    'index.html',
    'boot.js',
    JS,
    WASM,
    'styles\\main.css',
    'icons.svg',
    'assets/skins/texture-1.jpg',
    'overlay.html',
    'hm-ui-overlay.js',
    'hm-ui-overlay_bg.wasm',
    'fixtures/deck-frame.json',
    'samples/appstate.sample.json',
    'locales/en-US.json',
    '.stage/x.js',
    'snippets/hm-ui-1/inline0.js',
  ]);
  assert.deepEqual(plan.keep, [
    'index.html',
    'boot.js',
    JS,
    WASM,
    'styles/main.css',
    'icons.svg',
    'assets/skins/texture-1.jpg',
    'overlay.html',
    'hm-ui-overlay.js',
    'hm-ui-overlay_bg.wasm',
    'snippets/hm-ui-1/inline0.js',
  ]);
  assert.deepEqual(
    plan.skip.map((s) => s.rel),
    [
      'fixtures/deck-frame.json',
      'samples/appstate.sample.json',
      'locales/en-US.json',
      '.stage/x.js',
    ],
  );
});

test('w3-switch ⑤：主窗页入口解析兼容 trunk 去掉引号的写法；问题清单逐项报', async () => {
  const { tagAttr, hmUiEntryRefs, hmUiPageProblems, distRelOf, cspAddToken, HM_UI_REQUIRED } =
    await lib();
  assert.equal(tagAttr('<script data-hm-boot src=/boot.js type=module>', 'src'), '/boot.js');
  assert.equal(tagAttr('<script data-hm-boot src=/boot.js type=module>', 'data-hm-boot'), '');
  assert.equal(tagAttr('<script data-src="x" type="module">', 'src'), null);
  assert.equal(tagAttr("<link rel='preload' href='/a.wasm'>", 'href'), '/a.wasm');
  assert.equal(distRelOf('/hm-ui.js'), 'hm-ui.js');
  assert.equal(distRelOf('./styles/main.css?v=1'), 'styles/main.css');
  assert.equal(distRelOf('data:,'), null);
  assert.equal(distRelOf('https://x/y.js'), null);
  assert.equal(
    cspAddToken("default-src 'self'; script-src 'self'", 'script-src', "'wasm-unsafe-eval'"),
    "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'",
  );
  assert.equal(cspAddToken("script-src 'self' 'x'", 'script-src', "'x'"), "script-src 'self' 'x'");
  assert.throws(() => cspAddToken("default-src 'self'", 'script-src', "'x'"), /script-src/);

  for (const html of [MINIFIED(UI_CSP), QUOTED(UI_CSP)]) {
    const refs = hmUiEntryRefs(html);
    assert.equal(refs.bootCount, 1);
    assert.deepEqual(
      [refs.boot?.src, refs.boot?.js, refs.boot?.wasm],
      ['/boot.js', `/${JS}`, `/${WASM}`],
    );
    assert.equal(refs.csp, UI_CSP);
    assert.ok(refs.preloads.includes(`/${JS}`));
    assert.ok(refs.scripts.every((s) => !s.inline && s.type === 'module'));
  }
  // trunk dev 档保留注释：注释里出现字面 <script …> 不能被当成脚本（CI `build:ui -- --dev` 之后的 verify / stage）
  {
    const commented = `<!-- 说明：trunk 默认注入内联 <script type="module">，这里改成外链 -->\n${MINIFIED(UI_CSP)}`;
    const refs = hmUiEntryRefs(commented);
    assert.equal(refs.bootCount, 1);
    assert.ok(refs.scripts.every((s) => !s.inline));
    assert.equal(refs.csp, UI_CSP);
  }
  // 运行期必需文件里有皮肤内置纹理（parity P1-①）
  assert.ok(HM_UI_REQUIRED.some(([rel]) => rel === 'assets/skins/texture-1.jpg'));

  const all = new Set(['boot.js', JS, WASM, ...HM_UI_REQUIRED.map(([rel]) => rel)]);
  const html = MINIFIED(UI_CSP);
  assert.deepEqual(hmUiPageProblems({ html, exists: (r) => all.has(r), expectCsp: UI_CSP }), []);
  const without = (rel: string) => (r: string) => r !== rel && all.has(r);
  assert.match(
    hmUiPageProblems({ html, exists: without(WASM) }).join('\n'),
    /data-wasm 指向的 hm-ui-341cfd74561944d8_bg\.wasm 不存在/,
  );
  assert.match(
    hmUiPageProblems({ html, exists: without('assets/skins/texture-1.jpg') }).join('\n'),
    /assets\/skins\/texture-1\.jpg/,
  );
  assert.match(
    hmUiPageProblems({ html, exists: (r) => all.has(r), expectCsp: 'default-src x' }).join('\n'),
    /CSP 与期望不一致/,
  );
  assert.match(
    hmUiPageProblems({
      html: html.replace('</head>', '<script>alert(1)</script></head>'),
      exists: (r) => all.has(r),
    }).join('\n'),
    /内联脚本/,
  );
  assert.match(
    hmUiPageProblems({
      html: html.replace(`data-js=/${JS}`, 'data-js=/hm-ui-overlay.js'),
      exists: () => true,
    }).join('\n'),
    /data-js「\/hm-ui-overlay\.js」不是主窗包产物/,
  );
  assert.match(
    hmUiPageProblems({
      html: html.replace(/<script[\s\S]*?<\/script>/, ''),
      exists: () => true,
    }).join('\n'),
    /data-hm-boot 引导脚本（实得 0）/,
  );
});

test('w3-switch ①③：stageHmUi 把 hm-ui 产物装到根、过 stageHtml、CSP 与宿主逐字相同，不碰 TS 的 renderer/（r14 起含悬浮层试用页）', async () => {
  const { tauriCsp, stageHmUi } = await loadScript<StageLib>('scripts/stage-tauri-frontend.mjs');
  const hostCsp = (
    JSON.parse(read('crates/hm-app/tauri.conf.json')) as { app: { security: { csp: string } } }
  ).app.security.csp;
  assert.equal(
    tauriCsp(UI_CSP),
    hostCsp,
    'hm-ui 源码 CSP 装配后应与 tauri.conf.json 逐字相同（parity P1-②）',
  );
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stage-ui-'));
  try {
    const dist = path.join(root, 'dist');
    const next = path.join(root, 'next');
    fakeDist(dist, MINIFIED(UI_CSP));
    fs.mkdirSync(path.join(next, 'renderer'), { recursive: true });
    fs.writeFileSync(path.join(next, 'renderer', 'overlay.html'), 'ts-overlay');
    const got = stageHmUi(dist, next, { expectCsp: hostCsp });
    assert.equal(got.staged, 14);
    assert.equal(got.skipped, 4);
    for (const rel of [
      'boot.js',
      JS,
      WASM,
      'styles/main.css',
      'icons.svg',
      'assets/skins/texture-1.jpg',
      'overlay.html',
      'hm-ui-overlay.js',
      'hm-ui-overlay_bg.wasm',
    ])
      assert.ok(fs.existsSync(path.join(next, rel)), `${rel} 没装进来`);
    for (const rel of ['fixtures', 'samples', 'locales', '.stage'])
      assert.equal(fs.existsSync(path.join(next, rel)), false, `${rel} 不该进包`);
    assert.equal(
      fs.readFileSync(path.join(next, 'renderer', 'overlay.html'), 'utf8'),
      'ts-overlay',
    );
    const staged = fs.readFileSync(path.join(next, 'index.html'), 'utf8');
    assert.ok(staged.includes(`content="${hostCsp}"`), '装配后的主窗页 CSP 不是宿主那份');
    assert.match(staged, /connect-src 'self' ipc: http:\/\/ipc\.localhost/);
    assert.match(staged, /http:\/\/card-art\.localhost/);

    // 期望的 CSP 对不上 / 缺内置纹理 / 没有产物：都在构建期红
    const again = path.join(root, 'next2');
    assert.throws(() => stageHmUi(dist, again, { expectCsp: UI_CSP }), /CSP 与期望不一致/);
    const dist2 = path.join(root, 'dist2');
    fakeDist(dist2, MINIFIED(UI_CSP), ['assets/skins/texture-1.jpg']);
    assert.throws(() => stageHmUi(dist2, path.join(root, 'next3')), /texture-1\.jpg/);
    assert.throws(
      () => stageHmUi(path.join(root, 'missing'), path.join(root, 'next4')),
      /npm run build:ui/,
    );
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('w3-switch ⑦ / r15：cascade-smoke 开 tauri.conf.json 的主窗（只有 WASM 一种），不再有 --main ts 对照', async () => {
  const lib7 = (await lib()) as unknown as Record<string, unknown>;
  assert.equal(
    lib7.smokeMainBuild,
    undefined,
    'mainWindow.mjs 又长出了切 TS 主窗的 smokeMainBuild',
  );
  const harness = read('scripts/cascade-smoke/harness.mjs');
  assert.match(harness, /export const MAIN_PAGE = mainPage\(/);
  assert.match(harness, /opts\.page === 'overlay' \? OVERLAY_PAGE : MAIN_PAGE/);
  assert.doesNotMatch(harness, /smokeMainBuild|MAIN_PAGES/);
  assert.doesNotMatch(harness, /\/renderer\/\$\{html\}/, 'harness 又写死了 renderer/ 下的主窗');
  const server = read('scripts/cascade-smoke/server.mjs');
  assert.match(server, /'\.wasm': 'application\/wasm'/);
  assert.match(server, /index = MAIN_PAGE/);
});

test('w3-switch ⑤：verify-production-build 接了 hm-ui 产物自检与三份 CSP 同源；hm-ui 页拷内置纹理（parity P1-①）', () => {
  const verify = read('scripts/verify-production-build.mjs');
  assert.match(verify, /hmUiPageProblems\(\{/);
  assert.match(verify, /cspAddToken\(tsCsp, 'script-src', "'wasm-unsafe-eval'"\)/);
  assert.match(verify, /tauriCsp\(uiCsp\)/);
  // r15：TS 页的 CSP 基线改取悬浮层页；hm-ui 产物恒核（不再按主窗是不是 WASM 分支）；TS 树不得再有 TS 主窗页
  assert.match(verify, /const tsCsp = cspOf\(read\('src\/renderer\/overlay\.html'\)\)/);
  assert.doesNotMatch(verify, /mainBuild ===|MAIN_PAGES/);
  assert.match(verify, /'dist\/renderer\/index\.html',/);
  const copy = read('scripts/copy-assets.mjs');
  assert.doesNotMatch(copy, /from\('index\.html'\)/, 'copy-assets 又拷了 TS 主窗页');
  assert.match(
    copy,
    /MAIN_ONLY_STYLES = Object\.freeze\(\['components-main\.css', 'main\.css'\]\)/,
  );
  // copy-dir 紧跟在 styles 那条之后（w3-parity-fix 只动 icon 下方与 <body>，两包不撞行）
  const index = read('crates/hm-ui/index.html');
  const styles = index.indexOf(
    '<link data-trunk rel="copy-dir" href="../../src/renderer/styles" />',
  );
  const assets = index.indexOf(
    '<link data-trunk rel="copy-dir" href="../../src/renderer/assets" />',
  );
  assert.ok(styles > 0 && assets > styles, 'hm-ui index.html 缺 assets 的 copy-dir');
  assert.doesNotMatch(
    index.slice(styles, assets),
    /<link data-trunk rel="copy-(dir|file)"[^>]*\/>[\s\S]*<link data-trunk/,
  );
  assert.ok(fs.existsSync(path.join(ROOT, 'src/renderer/assets/skins/texture-1.jpg')));
  // Trunk.toml 的 public_url 与「装配在 frontendDist 根」一致
  assert.match(read('crates/hm-ui/Trunk.toml'), /^public_url = "\/"$/m);
});
