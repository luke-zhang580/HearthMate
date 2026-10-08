/**
 * 在 Linux / macOS 上把 hm-app 交叉编译成 Windows exe（**只出 exe，不出安装包**）。
 *
 * 目标优先级与依据（Tauri v2 官方文档 Distribute → Windows Installer，
 * https://v2.tauri.app/distribute/windows-installer/ ）：
 *
 * 1. `x86_64-pc-windows-msvc` + `cargo-xwin`（首选）。文档原文：
 *    “Since Tauri officially only supports the MSVC Windows target, the setup is a bit
 *    more involved.” —— Tauri 官方支持的 Windows 目标**只有 MSVC**，跨平台构建推荐
 *    `--runner cargo-xwin --target x86_64-pc-windows-msvc`，由 cargo-xwin 自动下载
 *    Windows SDK / CRT。下载即意味着接受微软 VS Build Tools / Windows SDK 许可：
 *    **本脚本不替开发者接受**（E1-16），需要自己读过许可后显式设 `XWIN_ACCEPT_LICENSE=1`。
 *    Linux 侧另需 `lld` 与 `llvm`（`llvm-rc` 处理 Windows 资源文件）。
 * 2. `x86_64-pc-windows-gnu`（回落）。**已知限制**，按同一份文档与 Tauri 的实际情况：
 *    - 官方不支持该目标，CI 不覆盖，问题不受支持（“officially only supports the MSVC
 *      Windows target”）；
 *    - WebView2 的 loader（`webview2-com-sys`）走 MSVC 链接口径，gnu 目标的链接与
 *      运行期行为未经 Tauri 验证；
 *    - 资源 / 图标嵌入（`tauri-build` 的 winres 路径）与代码签名工具链同样只按 MSVC 验证。
 *    所以 gnu 产物**只作为「本机能不能编出 Windows exe」的烟测**，不得用于分发。
 *
 * 安装包一律由 CI 的 windows-latest 作业出（`.github/workflows/rust.yml`）：
 * 同一份文档也写明「只有 NSIS 能在非 Windows 上打包，`.msi` 不能」——
 * 与其在 Linux 上维护一条半残的打包路径，不如让 Windows CI 出唯一的发布件。
 *
 * 用法：
 *   node scripts/cross-build-windows.mjs            # 先试 msvc，失败回落 gnu
 *   node scripts/cross-build-windows.mjs --target x86_64-pc-windows-gnu
 *   node scripts/cross-build-windows.mjs --debug    # debug 档（快，供冒烟）
 *
 * 环境变量：
 *   CARGO_TARGET_DIR      目标目录（本仓库开发机指到仓库外共用）
 *   HEARTHMATE_CARGO_JOBS cargo 并行度（低配开发机用；默认不限）
 *   XWIN_ACCEPT_LICENSE=1 你已阅读并接受微软 SDK 许可（见 XWIN_LICENSE_URL）。
 *                         没设时 msvc 目标不跑：显式 --target msvc 直接报错，缺省模式跳过并回落 gnu。
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const MSVC = 'x86_64-pc-windows-msvc';
const GNU = 'x86_64-pc-windows-gnu';
/** cargo-xwin / xwin 下载的 CRT 与 Windows SDK 适用的微软许可（xwin 的 --accept-license 指向同一份）。 */
const XWIN_LICENSE_URL = 'https://go.microsoft.com/fwlink/?LinkId=2086102';

/** 开发者是否自己显式接受了微软许可（E1-16：脚本不再代为设置）。 */
function xwinLicenseAccepted(env = process.env) {
  return env.XWIN_ACCEPT_LICENSE === '1' || env.XWIN_ACCEPT_LICENSE === 'true';
}

function xwinLicenseHint() {
  return (
    `msvc 目标要由 cargo-xwin 下载微软 CRT / Windows SDK，须先接受微软许可：${XWIN_LICENSE_URL}\n` +
    '  阅读并同意后显式设置环境变量再重跑，例如：XWIN_ACCEPT_LICENSE=1 cargo xtask cross-win'
  );
}

function fail(message) {
  console.error(`[cross-build] ${message}`);
  process.exit(1);
}

function parseArgs(argv) {
  const out = { target: '', debug: false };
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--target') {
      const value = argv[++i];
      if (!value) fail('--target 需要一个 triple 参数');
      out.target = value;
    } else if (argv[i] === '--debug') {
      out.debug = true;
    } else {
      fail(`未知参数：${argv[i]}`);
    }
  }
  return out;
}

function has(cmd, args = ['--version']) {
  const res = spawnSync(cmd, args, { encoding: 'utf8' });
  return !res.error && res.status === 0;
}

/** cargo metadata 里的 target_directory（尊重 CARGO_TARGET_DIR）。 */
function targetDir() {
  const res = spawnSync('cargo', ['metadata', '--format-version', '1', '--no-deps'], {
    cwd: projectRoot,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
  if (res.error || res.status !== 0) return null;
  try {
    return JSON.parse(String(res.stdout || '{}')).target_directory ?? null;
  } catch {
    return null;
  }
}

function run(target, debug) {
  const xwin = target === MSVC;
  const args = xwin ? ['xwin', 'build'] : ['build'];
  args.push('-p', 'hm-app', '--target', target);
  if (!debug) args.push('--release');
  const jobs = process.env.HEARTHMATE_CARGO_JOBS;
  if (jobs && /^\d+$/.test(jobs)) args.push('-j', jobs);
  // E1-16：原样透传环境，不替开发者接受微软许可（XWIN_ACCEPT_LICENSE 只能由开发者自己设）
  const env = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  console.log(`[cross-build] cargo ${args.join(' ')}`);
  const res = spawnSync('cargo', args, { cwd: projectRoot, stdio: 'inherit', env });
  if (res.error) return { ok: false, reason: res.error.message };
  if (res.status !== 0) return { ok: false, reason: `cargo exit ${res.status}` };
  return { ok: true };
}

const args = parseArgs(process.argv.slice(2));

// IR-G2-07：hm-app 的 tauri.conf.json 指定 frontendDist: ../../dist/tauri（不是 dist/renderer——
// dist/renderer 与 dist/shared 是 `npm run build` 直出的两棵并列树，`npm run stage:tauri`
// 才把它们并成 dist/tauri/{renderer,shared} 这一棵，见 scripts/stage-tauri-frontend.mjs 头注释）。
// generate_context! 在编译期就要求 frontendDist 指向的目录存在，缺了报错很难懂，这里先给一句人话。
// 判据与 crates/hm-app/build.rs 同口径：主窗入口 dist/tauri/index.html（WASM 主窗页；r15 起 TS 主窗页
// dist/tauri/renderer/index.html 不再产出）。
if (!fs.existsSync(path.join(projectRoot, 'dist', 'tauri', 'index.html'))) {
  fail(
    'dist/tauri/index.html 不存在——先跑 `npm run build:ui && npm run build && npm run stage:tauri`' +
      '（tauri.conf.json 的 frontendDist 指向 dist/tauri，主窗页是 hm-ui 产物，装配在它的根）',
  );
}
if (!has('cargo')) fail('未找到 cargo（安装 rustup 后重试：https://rustup.rs）');

const candidates = args.target ? [args.target] : [MSVC, GNU];
if (candidates.includes(MSVC) && !has('cargo', ['xwin', '--version'])) {
  if (args.target === MSVC) fail('未找到 cargo-xwin：cargo install --locked cargo-xwin');
  console.warn('[cross-build] 未找到 cargo-xwin，跳过 msvc 目标');
  candidates.splice(candidates.indexOf(MSVC), 1);
}
if (candidates.includes(MSVC) && !xwinLicenseAccepted()) {
  if (args.target === MSVC) fail(xwinLicenseHint());
  console.warn(`[cross-build] 跳过 msvc 目标：${xwinLicenseHint()}`);
  candidates.splice(candidates.indexOf(MSVC), 1);
}

let built = null;
const failures = [];
for (const target of candidates) {
  const res = run(target, args.debug);
  if (res.ok) {
    built = target;
    break;
  }
  failures.push(`${target}: ${res.reason}`);
  console.warn(`[cross-build] ${target} 失败（${res.reason}）`);
}
if (!built) fail(`全部目标都失败：${failures.join('；')}`);

const dir = targetDir();
if (!dir) fail('cargo metadata 读不出 target_directory');
const exe = path.join(dir, built, args.debug ? 'debug' : 'release', 'hearthmate.exe');
if (!fs.existsSync(exe)) fail(`未产出预期文件：${exe}`);
const { size } = fs.statSync(exe);
console.log(`[cross-build] ${built} → ${exe}（${(size / 1024 / 1024).toFixed(1)} MiB）`);
if (built === GNU) {
  console.warn(
    '[cross-build] 注意：gnu 目标不被 Tauri 官方支持（WebView2 loader / 资源嵌入 / 签名都只按 MSVC 验证），' +
      '产物只作烟测，不得分发；发布件由 .github/workflows/rust.yml 的 windows-latest 作业出。',
  );
}
