/**
 * Tauri 前端资产装配（`tauri.conf.json` 的 beforeDev/beforeBuild 末步）。
 *
 * 为什么需要这一步：`npm run build` 产出三棵树，渲染层与共享层是**并列**的两棵——
 *   dist/renderer/js/app.js   import '../../shared/i18n.js'
 *   dist/shared/i18n.js
 * 即 `dist/renderer/js/../../shared/x.js` = `dist/shared/x.js`，落在 `dist/renderer` **之外**。
 * Electron 用 `file://` 加载，父目录随便跨；Tauri 的资产协议只服务 `frontendDist` 这一棵子树，
 * 于是 `frontendDist: ../../dist/renderer` 时每个 `../../shared/*.js` 都 404（阶段 0 汇报的已知问题）。
 *
 * 做法：把两棵树并进 `dist/tauri/{renderer,shared}`，相对关系 `js/../../shared` 原样成立，
 * 且整棵 `dist/tauri` 都在 frontendDist 内。窗口 URL 随之变成 `renderer/index.html`。
 *
 * 顺带做两件只有在这里才做得了的事：
 *   ① 给两份 HTML 的 CSP 加上 Tauri 专属来源（见 TAURI_CSP_ADDITIONS）——源码里的 CSP
 *      保持 Electron 的最小面，不让 `ipc:` / `*.localhost` 这些 Tauri 才需要的来源
 *      白白扩大 Electron 侧的攻击面；
 *   ② 校验装配后每个相对 import 都能在 `dist/tauri` 内落到文件——这正是本脚本要防的那类
 *      404，静默漏拷会在运行期变成一屏空白，必须在构建期红。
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

/** 共享层只拷运行时要用的 ESM 产物；声明件与增量构建缓存不进前端资产。 */
const SHARED_SKIP = ['.d.ts', '.tsbuildinfo', '.map'];
const HOST_FILES = ['renderer/index.html', 'renderer/overlay.html'];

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
    copyFileSync(path.join(nextRoot, rel), path.join(stageRoot, rel));
  }
}

function main() {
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
    filter: (src) => !SHARED_SKIP.some((ext) => src.endsWith(ext)),
  });

  for (const host of ['index.html', 'overlay.html']) {
    const file = path.join(nextRoot, 'renderer', host);
    writeFileSync(file, stageHtml(readFileSync(file, 'utf8')), 'utf8');
  }

  // 装配后自检：每个相对 import 都要能在 dist/tauri 内落到文件（本脚本存在的理由）
  const missing = [];
  for (const file of walk(nextRoot).filter((f) => f.endsWith('.js'))) {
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
  console.log(`tauri frontend staged: ${STAGE_DIR} (${files} files)`);
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) main();
