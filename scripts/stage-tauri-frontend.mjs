/**
 * Tauri 前端资产装配（`tauri.conf.json` 的 beforeDev/beforeBuild 末步）。
 *
 * 为什么需要这一步：`npm run build` 产出三棵树，渲染层与共享层是**并列**的两棵——
 *   dist/renderer/js/overlay.js   import '../../shared/i18n.js'
 *   dist/shared/i18n.js
 * 即 `dist/renderer/js/../../shared/x.js` = `dist/shared/x.js`，落在 `dist/renderer` **之外**。
 * Electron 用 `file://` 加载，父目录随便跨；Tauri 的资产协议只服务 `frontendDist` 这一棵子树，
 * 于是 `frontendDist: ../../dist/renderer` 时每个 `../../shared/*.js` 都 404（阶段 0 汇报的已知问题）。
 *
 * 做法：把两棵树并进 `dist/tauri/{renderer,shared}`，相对关系 `js/../../shared` 原样成立，
 * 且整棵 `dist/tauri` 都在 frontendDist 内。悬浮层 / 独立面板窗的 URL 随之是 `renderer/overlay.html`。
 *
 * 顺带做两件只有在这里才做得了的事：
 *   ① 给宿主 HTML 的 CSP 加上 Tauri 专属来源（见 TAURI_CSP_ADDITIONS）——源码里的 CSP
 *      保持 Electron 的最小面，不让 `ipc:` / `*.localhost` 这些 Tauri 才需要的来源
 *      白白扩大 Electron 侧的攻击面；
 *   ② 校验装配后每个相对 import 都能在 `dist/tauri` 内落到文件——这正是本脚本要防的那类
 *      404，静默漏拷会在运行期变成一屏空白，必须在构建期红。
 *
 * r13 w3-switch：主窗切到 WASM（hm-ui）后，tauri.conf.json 主窗 url = `index.html` 时再把 hm-ui 的 trunk 产物
 * （`crates/hm-ui/dist`，先跑 `npm run build:ui`）装配到 `dist/tauri` **根**（`Trunk.toml` 的 `public_url = "/"`），
 * 与 TS 的 `renderer/`、`shared/` 并存：
 *   - 悬浮层 / 独立面板出货仍是 TS（`renderer/overlay.html`）；hm-ui 产物里的 `fixtures/` / `samples/` / `locales/`
 *     按 `HM_UI_SKIP` 排除（parity P1-③）；
 *   - r14-ovl-trial：hm-ui 悬浮层页 `overlay.html` 与悬浮层包 `hm-ui-overlay.js` / `hm-ui-overlay_bg.wasm` 随包装到根
 *     （与 TS 的 `renderer/overlay.html` 不同名），隐藏设置键 `overlayEngine = "wasm"` 时悬浮层 / 面板窗载它；
 *   - hm-ui 两个入口页（主窗页、悬浮层页）都过 {@link stageHtml}（源码 meta 已带 `'wasm-unsafe-eval'`），装配后的 CSP
 *     必须与 tauri.conf.json 的 `app.security.csp` **逐字相同**，否则构建红（页面 meta 与宿主响应头取交集，parity P1-②）；
 *   - 两页的引导脚本 / 胶水 JS / wasm / 预载与运行期必需文件（样式表、图标、内置纹理）逐个核对在位。
 *
 * r15：TS 主窗（`renderer/index.html`、`app*.ts` 等）删除，TS 树只剩悬浮层 / 独立面板窗；主窗 url 必须是 WASM 主窗
 * （`assertMainPage`），hm-ui 产物恒装配，不再有「主窗是 TS 时不装配」的分支。
 */
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { forbiddenBundlePaths } from './lib/bundleGuard.mjs';
import {
  HM_UI_DIST,
  MAIN_PAGE,
  OVERLAY_PAGE,
  OVERLAY_PAGE_WASM,
  REMOVED_TS_MAIN_PAGE,
  assertMainPage,
  hmUiPageProblems,
  hmUiStagePlan,
  mainWindowUrl,
  readTauriConf,
} from './lib/mainWindow.mjs';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));

/** 装配根（相对仓库根）；`.gitignore` 的 `dist/` 已覆盖。 */
export const STAGE_DIR = 'dist/tauri';

/**
 * Tauri 下必须追加的 CSP 来源，按指令分组。
 *
 * 依据（tauri 2.11.5 源码，比文档更硬）：
 * - **connect-src**：前端每次 `invoke()` 都是一次
 *   `fetch(convertFileSrc(cmd, 'ipc'))`（`scripts/ipc-protocol.js:37`），
 *   而 `convertFileSrc` 在 Windows / Android 产出 `http://ipc.localhost/<cmd>`、
 *   其余平台产出 `ipc://localhost/<cmd>`（`scripts/core.js:13-20`）。
 *   CSP 拦下这条 fetch 时 Tauri 会退化到 postMessage 通道（同文件 61-67 行的 catch），
 *   功能不断但每次调用都先失败一次并打 console.warn——所以要显式放行。
 * - **default/script/style/img-src**：页面本身由 `tauri` 协议提供
 *   （`src/manager/webview.rs:337` 注册；`src/manager/mod.rs:338-342` 说明 URL 形态是
 *   `tauri://localhost`，Windows / Android 降级为 `http://tauri.localhost`）。
 *   同源资源本应被 `'self'` 覆盖，但自定义 scheme 的 `'self'` 在各 webview 上历史行为不一，
 *   显式列出成本为零。
 * - **img-src `card-art:` / `asset:`**：卡图自定义协议（W1-shell 的
 *   `register_uri_scheme_protocol("card-art")`）与皮肤底图的 `convertFileSrc`（资产协议）。
 *   `card-art:` 源码里已有，这里补的是它在 Windows 上的 `.localhost` 形态。
 *
 * `https://` 变体一并放行：`WebviewWindowBuilder::use_https_scheme(true)` 会把上述
 * `http://*.localhost` 整体切成 `https://*.localhost`（`src/webview/mod.rs:1093`），
 * 现在默认关着，但放行它不额外暴露任何东西（仍是同一批本地协议）。
 */
export const TAURI_CSP_ADDITIONS = {
  'default-src': ['tauri:', 'http://tauri.localhost', 'https://tauri.localhost'],
  'script-src': ['tauri:', 'http://tauri.localhost', 'https://tauri.localhost'],
  'style-src': ['tauri:', 'http://tauri.localhost', 'https://tauri.localhost'],
  'img-src': [
    'tauri:',
    'http://tauri.localhost',
    'https://tauri.localhost',
    'http://card-art.localhost',
    'https://card-art.localhost',
    'asset:',
    'http://asset.localhost',
    'https://asset.localhost',
  ],
  'connect-src': [
    'ipc:',
    'http://ipc.localhost',
    'https://ipc.localhost',
    'tauri:',
    'http://tauri.localhost',
    'https://tauri.localhost',
  ],
};

/** `"a 'self'; b x"` → `[['a', ["'self'"]], ['b', ['x']]]`（保序，供原样回写）。 */
function parseCsp(csp) {
  return csp
    .split(';')
    .map((part) => part.trim())
    .filter(Boolean)
    .map((part) => {
      const [name, ...tokens] = part.split(/\s+/);
      return [name, tokens];
    });
}

/**
 * 给 CSP 追加 Tauri 来源（纯函数，tauriBridge.test 直接锁它）。
 *
 * `connect-src` 在源码 CSP 里没有显式声明（回落到 `default-src`），追加前先用 `default-src`
 * 的 token 做种子——否则新增一条只含 `ipc:` 的 `connect-src` 会**收紧**其它连接。
 */
export function tauriCsp(csp) {
  const directives = parseCsp(csp);
  const byName = new Map(directives);
  if (!byName.has('connect-src') && byName.has('default-src')) {
    const seeded = [...byName.get('default-src')];
    directives.push(['connect-src', seeded]);
    byName.set('connect-src', seeded);
  }
  for (const [name, additions] of Object.entries(TAURI_CSP_ADDITIONS)) {
    const tokens = byName.get(name);
    if (!tokens) continue;
    for (const token of additions) if (!tokens.includes(token)) tokens.push(token);
  }
  return directives.map(([name, tokens]) => [name, ...tokens].join(' ')).join('; ');
}

/** 把 HTML 里那条 `<meta http-equiv="Content-Security-Policy" content="…">` 换成 Tauri 版。 */
export function stageHtml(html) {
  let replaced = 0;
  const out = html.replace(/(content=")([^"]*default-src[^"]*)(")/, (_m, a, csp, b) => {
    replaced += 1;
    return `${a}${tauriCsp(csp)}${b}`;
  });
  if (replaced !== 1) throw new Error(`HTML 里应有且只有一条 CSP meta，实得 ${replaced} 条`);
  return out;
}

const walk = (dir, acc = []) => {
  if (!existsSync(dir)) return acc;
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) walk(full, acc);
    else acc.push(full);
  }
  return acc;
};

/**
 * 共享层只拷运行时要用的 ESM 产物；声明件与增量构建缓存不进前端资产。
 * `contract/vectors.js` 是 Rust 生成的对拍期望值、只有测试读，不随安装包发布；装配后由 bundleGuard 规则断言（见 forbidden 检查）。
 */
const SHARED_SKIP = ['.d.ts', '.tsbuildinfo', '.map', 'contract/vectors.js'];
/**
 * 入口 HTML：最后覆盖（见 {@link publishStage}）；`renderer/overlay.html` 是 TS 悬浮层页，根 `index.html` 是 WASM 主窗页、
 * 根 `overlay.html` 是 WASM 悬浮层试用页（r15 删 TS 主窗后两页恒有）。
 */
const HOST_FILES = ['renderer/overlay.html', MAIN_PAGE, OVERLAY_PAGE_WASM];

/**
 * 把已完整自检的临时树发布到 live stage。
 *
 * 不先删除 live 目录：开发版 WebView 正从这里取资源，先删再拷会制造数秒 404/白屏。
 * 运行时代码先覆盖、入口 HTML 最后覆盖，最后才清理新树里不存在的旧文件。
 */
export function publishStage(nextRoot, stageRoot) {
  mkdirSync(stageRoot, { recursive: true });
  cpSync(nextRoot, stageRoot, {
    recursive: true,
    force: true,
    filter: (src) => {
      const rel = path.relative(nextRoot, src).replaceAll('\\', '/');
      return !HOST_FILES.includes(rel);
    },
  });

  const expected = new Set(walk(nextRoot).map((file) => path.relative(nextRoot, file)));
  for (const file of walk(stageRoot)) {
    if (!expected.has(path.relative(stageRoot, file))) rmSync(file, { force: true });
  }
  for (const rel of HOST_FILES) {
    const from = path.join(nextRoot, rel);
    if (existsSync(from)) copyFileSync(from, path.join(stageRoot, rel));
  }
}

/**
 * 把 hm-ui 产物装配进旁路树根（{@link main} 恒调，r15 起主窗只有 WASM；单测直接调）。
 *
 * 按 `HM_UI_SKIP` 排除不进包的路径，其余原样拷贝；主窗页与悬浮层页（r14 试用，`OVERLAY_PAGE_WASM`）各过
 * {@link stageHtml} 后整体自检（`hmUiPageProblems`，悬浮层页按 `entry: 'overlay'` 口径）。
 * `expectCsp` 给了就要求装配后两页的 CSP 都与它逐字相同（生产路径传 tauri.conf.json 的 csp）。
 * 返回 `{ staged, skipped }`（文件数）。
 */
export function stageHmUi(distDir, nextRoot, { expectCsp } = {}) {
  if (!existsSync(path.join(distDir, MAIN_PAGE))) {
    throw new Error(
      `缺少 ${path.join(distDir, MAIN_PAGE)}——主窗是 WASM（tauri.conf.json 主窗 url = ` +
        `${MAIN_PAGE}），先跑 npm run build:ui`,
    );
  }
  const plan = hmUiStagePlan(walk(distDir).map((f) => path.relative(distDir, f)));
  const clash = plan.keep.filter((rel) => /^(renderer|shared)(\/|$)/.test(rel));
  if (clash.length) {
    throw new Error(`hm-ui 产物与 TS 树同名（会互相覆盖）:\n  ${clash.join('\n  ')}`);
  }
  for (const rel of plan.keep) {
    const to = path.join(nextRoot, rel);
    mkdirSync(path.dirname(to), { recursive: true });
    copyFileSync(path.join(distDir, rel), to);
  }
  const exists = (rel) => existsSync(path.join(nextRoot, rel));
  const index = path.join(nextRoot, MAIN_PAGE);
  const html = stageHtml(readFileSync(index, 'utf8'));
  writeFileSync(index, html, 'utf8');
  const problems = hmUiPageProblems({ html, exists, expectCsp });
  if (problems.length) {
    throw new Error(`hm-ui 主窗装配自检失败（${MAIN_PAGE}）:\n  ${problems.join('\n  ')}`);
  }
  // r14-ovl-trial：悬浮层试用页与主窗页同一做法（过 stageHtml、CSP 与宿主逐字相同、引用与必需文件在位）
  const overlay = path.join(nextRoot, OVERLAY_PAGE_WASM);
  if (!existsSync(overlay)) {
    throw new Error(
      `hm-ui 产物缺悬浮层页 ${path.join(distDir, OVERLAY_PAGE_WASM)}（overlayEngine = "wasm" 时悬浮层窗口载它）` +
        '——重跑 npm run build:ui',
    );
  }
  const overlayHtml = stageHtml(readFileSync(overlay, 'utf8'));
  writeFileSync(overlay, overlayHtml, 'utf8');
  const overlayProblems = hmUiPageProblems({
    html: overlayHtml,
    exists,
    expectCsp,
    entry: 'overlay',
  });
  if (overlayProblems.length) {
    throw new Error(
      `hm-ui 悬浮层装配自检失败（${OVERLAY_PAGE_WASM}）:\n  ${overlayProblems.join('\n  ')}`,
    );
  }
  return { staged: plan.keep.length, skipped: plan.skip.length };
}

/** 目录树里最新的修改时间（毫秒）；目录不存在为 0。 */
function newestMtime(dir) {
  let newest = 0;
  for (const file of walk(dir)) newest = Math.max(newest, statSync(file).mtimeMs);
  return newest;
}

/**
 * hm-ui 源比产物新时告警（不拦）：改了 hm-ui / 契约 / 共用样式却没重跑 `npm run build:ui`，装配进去的是旧主窗。
 * trunk 每次构建最后才写主窗页，它的修改时间即「上次构建」。
 */
function warnIfHmUiStale(distDir) {
  const built = existsSync(path.join(distDir, MAIN_PAGE))
    ? statSync(path.join(distDir, MAIN_PAGE)).mtimeMs
    : 0;
  const sources = [
    'crates/hm-ui/src',
    'crates/hm-ui/index.html',
    'crates/hm-ui/overlay.html',
    'crates/hm-ui/boot.js',
    'crates/hm-ui/Trunk.toml',
    'crates/hm-ui/Cargo.toml',
    'crates/hm-contract/src',
    'src/renderer/styles',
    'src/renderer/assets',
    'src/renderer/icons.svg',
  ];
  const stale = sources.filter((rel) => {
    const abs = path.join(projectRoot, rel);
    if (!existsSync(abs)) return false;
    const t = statSync(abs).isDirectory() ? newestMtime(abs) : statSync(abs).mtimeMs;
    return t > built;
  });
  if (stale.length) {
    console.warn(
      `[stage] ${HM_UI_DIST} 比这些源旧：${stale.join('、')}——装配进去的是上次构建的主窗，` +
        '要最新的先跑 npm run build:ui',
    );
  }
}

function main() {
  // 主窗页（tauri.conf.json 主窗 url）必须是 WASM 主窗：r15 起 TS 主窗已删，写回 renderer/index.html 直接抛
  const conf = readTauriConf(projectRoot);
  assertMainPage(mainWindowUrl(conf));
  const stageRoot = path.join(projectRoot, STAGE_DIR);
  const nextRoot = path.join(projectRoot, 'dist', `.tauri-next-${process.pid}`);
  const rendererSrc = path.join(projectRoot, 'dist', 'renderer');
  const sharedSrc = path.join(projectRoot, 'dist', 'shared');
  for (const [label, dir] of [
    ['dist/renderer', rendererSrc],
    ['dist/shared', sharedSrc],
  ]) {
    if (!existsSync(dir)) throw new Error(`缺少 ${label}——先跑 npm run build`);
  }

  // 先在旁路目录装配并完整自检；live stage 在发布前始终保持可用。
  rmSync(nextRoot, { recursive: true, force: true });
  mkdirSync(nextRoot, { recursive: true });
  cpSync(rendererSrc, path.join(nextRoot, 'renderer'), { recursive: true });
  cpSync(sharedSrc, path.join(nextRoot, 'shared'), {
    recursive: true,
    filter: (src) => {
      const norm = src.replaceAll('\\', '/'); // Windows 的 cpSync 传反斜杠路径
      return !SHARED_SKIP.some((ext) => norm.endsWith(ext));
    },
  });

  // TS 树里只剩悬浮层 / 独立面板页（r15 删 TS 主窗页）；主窗页另由 stageHmUi 过 stageHtml
  {
    const file = path.join(nextRoot, OVERLAY_PAGE);
    writeFileSync(file, stageHtml(readFileSync(file, 'utf8')), 'utf8');
  }
  if (existsSync(path.join(nextRoot, REMOVED_TS_MAIN_PAGE))) {
    throw new Error(
      `dist/renderer 里又出现了 TS 主窗页 ${REMOVED_TS_MAIN_PAGE}（r15 已删）——检查 scripts/copy-assets.mjs`,
    );
  }

  // 装配后自检：每个相对 import 都要能在 dist/tauri 内落到文件（本脚本存在的理由）。只扫 TS 两棵树：
  // hm-ui 的胶水 JS / 引导脚本另由 stageHmUi 按入口引用核对
  const missing = [];
  const tsTrees = [
    ...walk(path.join(nextRoot, 'renderer')),
    ...walk(path.join(nextRoot, 'shared')),
  ];
  for (const file of tsTrees.filter((f) => f.endsWith('.js'))) {
    const code = readFileSync(file, 'utf8');
    for (const m of code.matchAll(
      /(?:^|[\s;(])(?:import|export)\b[^'"]*?from\s*['"](\.[^'"]+)['"]/g,
    )) {
      const target = path.resolve(path.dirname(file), m[1]);
      if (!existsSync(target)) missing.push(`${path.relative(nextRoot, file)} → ${m[1]}`);
      if (!target.startsWith(nextRoot))
        missing.push(`${path.relative(nextRoot, file)} → ${m[1]}（越出 frontendDist）`);
    }
  }
  if (missing.length) {
    throw new Error(
      `装配后仍有解析不到的相对 import（Tauri 资产协议会 404）:\n  ${missing.join('\n  ')}`,
    );
  }

  // WASM 主窗（r13 w3-switch；r15 起是唯一的主窗）：hm-ui 产物装配到根（r14 起连同悬浮层试用页 / 悬浮层包）；
  // 装配后两页的 CSP 必须与宿主 CSP 逐字相同
  const distDir = path.join(projectRoot, HM_UI_DIST);
  const hostCsp = conf.app?.security?.csp;
  if (typeof hostCsp !== 'string') {
    throw new Error('tauri.conf.json 缺 app.security.csp（WASM 主窗页的 CSP 要与它逐字相同）');
  }
  warnIfHmUiStale(distDir);
  const hmUi = stageHmUi(distDir, nextRoot, { expectCsp: hostCsp });

  // 禁止进包（IR2-H-16）：frontendDist 整棵进安装包，测试夹具 / 测试文件 / sourcemap 混进来要在构建期红
  const forbidden = forbiddenBundlePaths(
    walk(nextRoot).map((f) => path.relative(nextRoot, f).replaceAll('\\', '/')),
  );
  if (forbidden.length) {
    throw new Error(`dist/tauri 混进了不该进安装包的文件:\n  ${forbidden.join('\n  ')}`);
  }

  publishStage(nextRoot, stageRoot);
  rmSync(nextRoot, { recursive: true, force: true });
  const files = walk(stageRoot).length;
  const detail = `；主窗 WASM：hm-ui 装配 ${hmUi.staged} 个、排除 ${hmUi.skipped} 个，含悬浮层试用页 ${OVERLAY_PAGE_WASM}`;
  console.log(`tauri frontend staged: ${STAGE_DIR} (${files} files${detail})`);
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) main();
