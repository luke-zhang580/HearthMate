import { execFileSync } from 'node:child_process';
/**
 * 生产构建自检（npm run build 末步）。
 * - 清单：package.json / lockfile 的一致性；版本号三方一致（EN-11：package.json == Cargo 工作区
 *   == tauri.conf，见 scripts/check-versions.mjs，发版工作流另加 tag）；
 * - 结构（E-03）：两棵产物树与源码树一一对应（源文件数 == 产物数，无缺失无僵尸）；
 * - 可解析性：dist/shared 与 dist/renderer/js（均为 ESM，说明符必须原样存在）的相对 import
 *   全部能落到文件；
 * - HTML 引用的脚本存在且为 type=module；
 * - 随包资源（EN-01）：tauri.conf.json 的 bundle.resources 覆盖 data/ 与 locales/ 的全部文件；
 * - 许可与声明（E1-12）：LICENSE / NOTICE / THIRD-PARTY-NOTICES.txt 随包，且第三方声明与
 *   Cargo.lock 同步（依赖变了没重新生成即红）、不含 SPDX 模板占位（IR-G3-04）。这里不调 cargo
 *   （ci.yml 的 TS 作业没有 Rust 工具链），「只改特性、锁不变」那一层由 rust.yml 的
 *   `node scripts/gen-third-party-notices.mjs --check` 按 Windows 依赖闭包核对（IR-G3-05）。
 * - 主窗（r13 w3-switch；r15 删 TS 主窗）：tauri.conf.json 主窗 url 只能是 WASM 主窗 `index.html`（写回 r13 的
 *   回退值 `renderer/index.html` 直接红）；hm-ui 主窗页源码 CSP 只比 TS 悬浮层页多 script-src 的
 *   `'wasm-unsafe-eval'`，装配后（`tauriCsp`）与 tauri.conf.json 的 csp 逐字相同；核 hm-ui 产物（`crates/hm-ui/dist`，
 *   先 `npm run build:ui`）：引导脚本 / 胶水 JS / wasm（文件头 `\0asm`）/ 预载在位、无内联脚本、CSP 与源码一致、
 *   样式表 / 图标 / 内置纹理 `assets/skins/texture-1.jpg` 在位。TS 树（dist/renderer）只剩悬浮层：不得再有
 *   TS 主窗页与主窗专用样式表（`components-main.css` / `main.css` 只随 hm-ui 产物进包）。
 * - 悬浮层试用页（r14-ovl-trial）：hm-ui 悬浮层页源码 `crates/hm-ui/overlay.html` 的 CSP 与主窗页源码逐字相同（装配后
 *   因此同样等于 tauri.conf.json 的 csp）；核 `crates/hm-ui/dist/overlay.html`：引导脚本带
 *   `data-entry="overlay"`、指向悬浮层包 `hm-ui-overlay.js` / `hm-ui-overlay_bg.wasm`（文件头 `\0asm`）、无内联脚本、
 *   悬浮层三张样式表 / 图标 / 内置纹理在位——stage 把它与悬浮层包一起装进 `dist/tauri` 根。
 *
 * 2026-09-22：Electron 主进程归档到 archive/electron-ts 后，打包面（E-02）与打包布局（E-14）
 * 两节随 electron-builder 配置一并删除——Tauri 的出包与装卸验证在 .github/workflows/rust.yml
 * 的 package 作业（cargo tauri build，msi + nsis；r15 从 windows 测试作业拆出）。
 */
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { readVersionSources, versionMismatches } from './check-versions.mjs';
import { noticesProblems, THIRD_PARTY_NOTICES } from './gen-third-party-notices.mjs';
import { forbiddenBundlePaths } from './lib/bundleGuard.mjs';
import {
  HM_UI_DIST,
  HM_UI_INDEX_SRC,
  HM_UI_OVERLAY_SRC,
  MAIN_PAGE,
  OVERLAY_PAGE_WASM,
  assertMainPage,
  cspAddToken,
  cspOf,
  distRelOf,
  hmUiEntryRefs,
  hmUiPageProblems,
  mainWindowUrl,
} from './lib/mainWindow.mjs';
import { tauriCsp } from './stage-tauri-frontend.mjs';
import {
  BUILD_TREES,
  expectedProducts,
  resolveRelativeImport,
  importSpecifiers,
} from './lib/buildTree.mjs';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const readJson = (relativePath) =>
  JSON.parse(readFileSync(path.join(projectRoot, relativePath), 'utf8'));
const walk = (dir, acc = []) => {
  if (!existsSync(dir)) return acc;
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) walk(full, acc);
    else acc.push(full);
  }
  return acc;
};
const rel = (abs) => path.relative(projectRoot, abs).replaceAll('\\', '/');

/* ---------- 清单一致性 ---------- */
const pkg = readJson('package.json');
const lock = readJson('package-lock.json');
const rootLock = lock.packages?.[''];

assert.equal(lock.version, pkg.version, 'package-lock 顶层版本必须与 package.json 一致');
assert.equal(rootLock?.version, pkg.version, 'package-lock 根包版本必须与 package.json 一致');
// TD-04：运行时是 Tauri 的 WebView + Rust 宿主，node_modules 不进安装包，生产依赖应为零。
// reference-data 只剩 bgTribes 测试拿它的 Race 枚举交叉核对，属于开发依赖。
assert.deepEqual(
  Object.keys(pkg.dependencies ?? {}),
  [],
  'package.json 不应再有生产依赖（node_modules 不进 Tauri 安装包）',
);
assert.deepEqual(
  Object.keys(rootLock?.dependencies ?? {}),
  [],
  'package-lock 根包不应再有生产依赖',
);
assert.ok(
  pkg.devDependencies?.['@firestone-hs/reference-data'],
  'reference-data 应在 devDependencies（bgTribes 测试的交叉核对源）',
);
assert.equal(
  rootLock?.devDependencies?.['@firestone-hs/reference-data'],
  pkg.devDependencies?.['@firestone-hs/reference-data'],
  'reference-data 必须是同步到 lockfile 的直接开发依赖',
);
assert.equal(rootLock?.engines?.node, pkg.engines?.node, 'Node engines 必须同步到 lockfile');
// EN-11：三处版本号（安装包 / 启动日志 / 更新检查各读一处）必须一致
assert.deepEqual(versionMismatches(readVersionSources(projectRoot)), [], '版本号三方不一致');

/* ---------- 内置卡库快照（D1）：文件在位且没有悄悄撑大安装包 ---------- */
const CARDS_SNAPSHOT_MAX_BYTES = 3 * 1024 * 1024;
for (const locale of ['zhCN', 'enUS']) {
  const snapshot = path.join(projectRoot, 'data', `cards-snapshot-${locale}.json.gz`);
  assert.ok(
    existsSync(snapshot),
    `缺内置卡库快照 data/cards-snapshot-${locale}.json.gz（生成器已随 src/main 归档，` +
      `Rust 侧的读写口径在 hm-data::cards::snapshot）`,
  );
  const bytes = statSync(snapshot).size;
  assert.ok(
    bytes > 0 && bytes <= CARDS_SNAPSHOT_MAX_BYTES,
    `内置卡库快照 ${locale} 体积 ${bytes} 字节超出 ${CARDS_SNAPSHOT_MAX_BYTES}`,
  );
}

/* ---------- Windows 安装器形状（E1-11 / F2-17） ---------- */
// E1-11（D-17）：WebView2 引导程序随包（embedBootstrapper，约 +1.8 MB），不再依赖安装时在线下载引导器；
// 安装包体积上限在 CI 出包后由 scripts/check-installer-size.mjs 断言（本步在出包之前跑，量不到体积）。
// F2-17：卸载勾「删除应用程序数据」时补删 %APPDATA%\HearthMate（Tauri 模板只删 identifier 目录）。
{
  const win = readJson('crates/hm-app/tauri.conf.json').bundle?.windows ?? {};
  assert.equal(
    win.webviewInstallMode?.type,
    'embedBootstrapper',
    'tauri.conf.json 的 bundle.windows.webviewInstallMode 必须是 embedBootstrapper（D-17）',
  );
  const hooks = win.nsis?.installerHooks;
  assert.ok(hooks, 'tauri.conf.json 缺 bundle.windows.nsis.installerHooks（F2-17 卸载删数据）');
  const hooksPath = path.join(projectRoot, 'crates/hm-app', hooks);
  assert.ok(existsSync(hooksPath), `installerHooks 指向的文件不存在: ${hooks}`);
  assert.match(
    readFileSync(hooksPath, 'utf8'),
    /NSIS_HOOK_POSTUNINSTALL[\s\S]*\$DeleteAppDataCheckboxState[\s\S]*RmDir \/r "\$APPDATA\\HearthMate"/,
    'installerHooks 必须在勾选删除数据时删 $APPDATA\\HearthMate',
  );
}

/* ---------- 随包资源（EN-01）：tauri.conf 的 bundle.resources 必须覆盖运行期要读的全部文件 ---------- */
// hm-app 在 release 构建里只认 resource 目录（CARGO_MANIFEST_DIR 回落仅限 debug），
// 漏打一项 = 安装版离线首启就缺那份数据。这里按「运行期相对路径」逐文件核对：
//   · data/ 与 locales/ 下的每个文件都要被某条 resources 映射到**同名**的包内路径；
//   · 另点名 hm-data / hm-app 按文件名去读的几项，文件被误删时报错更可读。
const TAURI_CONF_DIR = 'crates/hm-app';
const tauriConf = readJson(`${TAURI_CONF_DIR}/tauri.conf.json`);
const resources = tauriConf.bundle?.resources;
assert.ok(
  resources && typeof resources === 'object' && !Array.isArray(resources),
  'tauri.conf.json 的 bundle.resources 必须是 { 源路径: 包内路径 } 映射',
);
const resourceMap = Object.entries(resources).map(([src, dest]) => {
  const srcRel = path.posix.normalize(path.posix.join(TAURI_CONF_DIR, src.replaceAll('\\', '/')));
  assert.ok(existsSync(path.join(projectRoot, srcRel)), `bundle.resources 的源不存在: ${src}`);
  return { srcRel, dest: String(dest).replace(/\/+$/, '') };
});
// 禁止进包（IR2-H-16）：映射的源 / 包内路径、以及目录型资源下的每个文件，都不得是测试夹具、
// 测试文件、测试目录或 sourcemap——体积闸只看总量，fixtures/ 误进 resources 时仍在上限以内
{
  const candidates = [];
  for (const { srcRel, dest } of resourceMap) {
    candidates.push(srcRel, dest);
    const abs = path.join(projectRoot, srcRel);
    if (statSync(abs).isDirectory()) candidates.push(...walk(abs).map(rel));
  }
  const forbidden = forbiddenBundlePaths(candidates);
  assert.deepEqual(
    forbidden,
    [],
    `bundle.resources 混进了不该进安装包的文件:\n  ${forbidden.join('\n  ')}`,
  );
}
/** 仓库相对路径 → 打进包里的相对路径（未覆盖返回 null）。 */
const bundledPathOf = (repoRel) => {
  for (const { srcRel, dest } of resourceMap) {
    if (repoRel === srcRel) return dest;
    if (repoRel.startsWith(`${srcRel}/`)) return `${dest}/${repoRel.slice(srcRel.length + 1)}`;
  }
  return null;
};
const RUNTIME_RESOURCES = [
  'data/cards-snapshot-zhCN.json.gz',
  'data/cards-snapshot-enUS.json.gz',
  'data/archetypes.json',
  'data/related-cards.json',
  'data/meta-stats.json',
  'data/firestone-pack.json',
  'data/rules/secrets.json',
  'data/rules/genPool.json',
  'data/rules/deckAffect.json',
  'data/rules/deckModel.json',
  'data/rules/specialCounters.json',
  'data/rules/oracles.json',
  'data/rules/poolRules.json',
  'locales/zh-CN.json',
  'locales/en-US.json',
];
/**
 * 纳入核对的是**版本库跟踪的**数据文件：本机被 .gitignore 的草稿（如 `data/archetypes.draft.json`）
 * 不随包发布，也不该让 build 变红。拿不到 git（源码包构建）时退回整目录扫描。
 */
const trackedUnder = (dir) => {
  try {
    const out = execFileSync('git', ['ls-files', '-z', '--', dir], {
      cwd: projectRoot,
      encoding: 'utf8',
    });
    return out.split('\0').filter(Boolean);
  } catch {
    return walk(path.join(projectRoot, dir)).map(rel);
  }
};
const resourceFiles = new Set([
  ...RUNTIME_RESOURCES,
  ...trackedUnder('data'),
  ...trackedUnder('locales'),
]);
for (const repoRel of resourceFiles) {
  assert.ok(existsSync(path.join(projectRoot, repoRel)), `运行期资源缺失: ${repoRel}`);
  const bundled = bundledPathOf(repoRel);
  assert.ok(bundled, `${repoRel} 没有进 tauri.conf.json 的 bundle.resources（安装版会缺这份数据）`);
  assert.equal(
    bundled,
    repoRel,
    `${repoRel} 在包内的路径必须与仓库相对路径一致（实为 ${bundled}）`,
  );
}

/* ---------- 许可与声明（E1-12）：随包、放在资源根目录、第三方声明与 Cargo.lock 同步 ---------- */
// 安装包以二进制形式分发约 300 个 crate，MIT / BSD / Apache-2.0 / MPL-2.0 都要求随二进制附上
// 许可证与版权声明；NOTICE 写明卡牌数据与 Firestone 数据的版权归属与授权状态（D-11）。
for (const file of ['LICENSE', 'NOTICE', THIRD_PARTY_NOTICES]) {
  assert.ok(
    existsSync(path.join(projectRoot, file)),
    `缺 ${file}（安装包必须附许可与声明，E1-12）`,
  );
  assert.equal(
    bundledPathOf(file),
    file,
    `${file} 必须经 tauri.conf.json 的 bundle.resources 打进安装包资源根目录（关于页从这里读）`,
  );
}
{
  const problems = noticesProblems({
    notices: readFileSync(path.join(projectRoot, THIRD_PARTY_NOTICES), 'utf8'),
    cargoLock: readFileSync(path.join(projectRoot, 'Cargo.lock'), 'utf8'),
  });
  assert.deepEqual(problems, [], problems.join('\n'));
}

/* ---------- 结构：源码树 ↔ 产物树（E-03） ---------- */
for (const tree of BUILD_TREES) {
  const srcRoot = path.join(projectRoot, tree.src);
  const outRoot = path.join(projectRoot, tree.out);
  const sources = walk(srcRoot)
    .map((f) => path.relative(srcRoot, f).replaceAll('\\', '/'))
    .filter((f) => f.endsWith('.ts'));
  const expected = new Set(expectedProducts(tree, sources));
  const actual = new Set(
    walk(outRoot)
      .map((f) => path.relative(outRoot, f).replaceAll('\\', '/'))
      .filter((f) => f.endsWith('.js')),
  );
  const missing = [...expected].filter((f) => !actual.has(f));
  const zombies = [...actual].filter((f) => !expected.has(f));
  assert.equal(missing.length, 0, `${tree.out} 缺少源文件对应的产物: ${missing.join(', ')}`);
  assert.equal(
    zombies.length,
    0,
    `${tree.out} 存在无源文件的僵尸产物（测试 / 已删模块残留）: ${zombies.join(', ')}`,
  );
  assert.equal(
    expected.size,
    actual.size,
    `${tree.out} 产物数 ${actual.size} != 源文件数 ${expected.size}`,
  );
}

/* ---------- 关键入口（结构断言之外的显式点名，便于失败可读） ---------- */
// r15：TS 树只剩悬浮层 / 独立面板窗；主窗是 hm-ui（产物在 crates/hm-ui/dist，见文末主窗一节）
for (const [relativePath, description] of [
  ['dist/renderer/overlay.html', 'overlay HTML'],
  // 入口只做取桥 + 启动（D1-14）；编排逻辑在 overlay.js，由入口 import
  ['dist/renderer/js/overlay.entry.js', 'overlay 入口脚本（overlay.html 引用）'],
  ['dist/renderer/js/overlay.js', 'overlay 脚本'],
  ['dist/renderer/styles/tokens.css', '设计令牌（overlay.html 先引它，缺了整套界面退回无样式）'],
  [
    'dist/renderer/styles/components-overlay.css',
    '悬浮层组件层（overlay.html 在 overlay.css 之前引）',
  ],
  ['dist/renderer/styles/overlay.css', 'overlay 样式'],
  ['dist/shared/package.json', '共享目录 ESM 标记'],
]) {
  assert.ok(existsSync(path.join(projectRoot, relativePath)), `生产构建缺少${description}`);
}
// 反证：TS 主窗页与主窗专用样式表不得回到 TS 树（r15 删除；主窗样式表只随 hm-ui 产物进包，见 copy-assets.mjs）
for (const relativePath of [
  'dist/renderer/index.html',
  'dist/renderer/styles/components-main.css',
  'dist/renderer/styles/main.css',
]) {
  assert.equal(
    existsSync(path.join(projectRoot, relativePath)),
    false,
    `${relativePath} 不该再出现在 TS 树里（TS 主窗 r15 已删）`,
  );
}
assert.equal(
  existsSync(path.join(projectRoot, 'dist', 'main')),
  false,
  '生产构建不得再生成 dist/main（Electron 主进程已归档到 archive/electron-ts）',
);

/* ---------- 相对 import 可解析性（两棵树） ---------- */
const missingImports = [];
for (const tree of BUILD_TREES) {
  const outRoot = path.join(projectRoot, tree.out);
  for (const file of walk(outRoot).filter((f) => f.endsWith('.js'))) {
    const src = readFileSync(file, 'utf8');
    for (const spec of importSpecifiers(src)) {
      const resolved = resolveRelativeImport(path.dirname(file), spec, existsSync, {
        esm: tree.esm,
      });
      if (!resolved) {
        missingImports.push(
          `${rel(file)} -> ${spec}${tree.esm ? '（ESM 树：说明符必须带扩展名、原样存在）' : ''}`,
        );
      }
    }
  }
}
assert.equal(missingImports.length, 0, `产物相对 import 无法解析: ${missingImports.join(', ')}`);

/* ---------- HTML 脚本引用 ---------- */
// 宿主 HTML 恰好引用它自己的入口（D1-14：引成 overlay.js 会只加载工厂、不启动，整窗空白）；r15 起 TS 宿主只剩 overlay.html
const HTML_ENTRY = {
  'dist/renderer/overlay.html': './js/overlay.entry.js',
};
for (const [htmlRel, entry] of Object.entries(HTML_ENTRY)) {
  const htmlPath = path.join(projectRoot, htmlRel);
  const html = readFileSync(htmlPath, 'utf8');
  const srcs = [];
  for (const tag of html.matchAll(/<script\b[^>]*>/gi)) {
    const src = /(?:^|\s)src=["']([^"']+)["']/i.exec(tag[0])?.[1];
    if (!src) continue;
    srcs.push(src);
    const resolved = path.normalize(path.join(path.dirname(htmlPath), src));
    assert.ok(existsSync(resolved), `${htmlRel} 引用的脚本不存在: ${src}`);
    assert.match(tag[0], /type=["']module["']/i, `${htmlRel} 的 ${src} 必须是 type=module`);
  }
  assert.deepEqual(
    srcs,
    [entry],
    `${htmlRel} 必须且只能引用入口 ${entry}（实为 ${srcs.join(', ')}）`,
  );
}

/* ---------- 主窗（r13 w3-switch；r15 删 TS 主窗）：主窗页取值、三份 CSP 同源、核 hm-ui 产物 ---------- */
// 主窗页 = tauri.conf.json 主窗 url（scripts/lib/mainWindow.mjs）；不是 WASM 主窗页（含 r13 的回退值）直接抛
assertMainPage(mainWindowUrl(tauriConf));
{
  const read = (relativePath) => readFileSync(path.join(projectRoot, relativePath), 'utf8');
  // TS 页的源码 CSP 基线：r15 起只剩悬浮层页 overlay.html（与原 TS 主窗页同一份 meta）
  const tsCsp = cspOf(read('src/renderer/overlay.html'));
  const uiCsp = cspOf(read(HM_UI_INDEX_SRC));
  assert.ok(tsCsp && uiCsp, `src/renderer/overlay.html 与 ${HM_UI_INDEX_SRC} 都要有 CSP meta`);
  // 页面 meta 与宿主响应头取交集：hm-ui 页只许比 TS 页多 WebAssembly 编译这一项，其余一律不放宽
  assert.equal(
    uiCsp,
    cspAddToken(tsCsp, 'script-src', "'wasm-unsafe-eval'"),
    `${HM_UI_INDEX_SRC} 的 CSP 只能比 TS 页多 script-src 的 'wasm-unsafe-eval'`,
  );
  assert.equal(
    tauriConf.app?.security?.csp,
    tauriCsp(uiCsp),
    'tauri.conf.json 的 app.security.csp 必须等于 hm-ui 主窗页 CSP 装配后（stageHtml）的样子',
  );
  // r14-ovl-trial：悬浮层试用页与主窗页同一份 CSP（装配后因此也与宿主逐字相同）
  assert.equal(
    cspOf(read(HM_UI_OVERLAY_SRC)),
    uiCsp,
    `${HM_UI_OVERLAY_SRC} 的 CSP 必须与 ${HM_UI_INDEX_SRC} 逐字相同`,
  );
  const dist = path.join(projectRoot, HM_UI_DIST);
  const index = path.join(dist, MAIN_PAGE);
  assert.ok(
    existsSync(index),
    `主窗是 WASM（tauri.conf.json 主窗 url = ${MAIN_PAGE}），缺 ${HM_UI_DIST}/${MAIN_PAGE}——` +
      '先跑 npm run build:ui',
  );
  const html = readFileSync(index, 'utf8');
  const problems = hmUiPageProblems({
    html,
    exists: (relativePath) => existsSync(path.join(dist, relativePath)),
    expectCsp: uiCsp,
  });
  assert.deepEqual(problems, [], `hm-ui 产物自检（${HM_UI_DIST}）:\n  ${problems.join('\n  ')}`);
  // 文件头是 wasm（不是 404 页 / 空文件）；胶水 JS 是 wasm-bindgen 的 ESM（有缺省导出的 init）
  const refs = hmUiEntryRefs(html);
  const wasm = readFileSync(path.join(dist, distRelOf(refs.boot.wasm)));
  assert.deepEqual(
    [...wasm.subarray(0, 4)],
    [0x00, 0x61, 0x73, 0x6d],
    `${refs.boot.wasm} 不是 WebAssembly 模块（文件头应为 \\0asm）`,
  );
  assert.match(
    readFileSync(path.join(dist, distRelOf(refs.boot.js)), 'utf8'),
    /\bexport\s*\{[^}]*\bas default\b/,
    `${refs.boot.js} 不像 wasm-bindgen（--target web）的胶水 JS（缺缺省导出的 init）`,
  );
  // r14-ovl-trial：悬浮层试用页（stage 装到 dist/tauri 根，overlayEngine = "wasm" 时悬浮层 / 面板窗载它）
  const overlayPage = path.join(dist, OVERLAY_PAGE_WASM);
  assert.ok(
    existsSync(overlayPage),
    `缺 ${HM_UI_DIST}/${OVERLAY_PAGE_WASM}（hm-ui 悬浮层页，index.html 的 copy-file 拷进 dist）——先跑 npm run build:ui`,
  );
  const overlayHtml = readFileSync(overlayPage, 'utf8');
  const overlayProblems = hmUiPageProblems({
    html: overlayHtml,
    exists: (relativePath) => existsSync(path.join(dist, relativePath)),
    expectCsp: uiCsp,
    entry: 'overlay',
  });
  assert.deepEqual(
    overlayProblems,
    [],
    `hm-ui 悬浮层页自检（${HM_UI_DIST}/${OVERLAY_PAGE_WASM}）:\n  ${overlayProblems.join('\n  ')}`,
  );
  const overlayRefs = hmUiEntryRefs(overlayHtml);
  const overlayWasm = readFileSync(path.join(dist, distRelOf(overlayRefs.boot.wasm)));
  assert.deepEqual(
    [...overlayWasm.subarray(0, 4)],
    [0x00, 0x61, 0x73, 0x6d],
    `${overlayRefs.boot.wasm} 不是 WebAssembly 模块（文件头应为 \\0asm）`,
  );
  assert.match(
    readFileSync(path.join(dist, distRelOf(overlayRefs.boot.js)), 'utf8'),
    /\bexport\s*\{[^}]*\bas default\b/,
    `${overlayRefs.boot.js} 不像 wasm-bindgen（--target web）的胶水 JS（缺缺省导出的 init）`,
  );
}

console.log('production build manifest verified（主窗 WASM）');
