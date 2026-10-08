/**
 * hm-ui 主窗包构建（`npm run build:ui`；`crates/hm-app/tauri.conf.json` 的 beforeBuildCommand /
 * beforeDevCommand 第一步，r13 w3-switch）。
 *
 * 做的事：在 `crates/hm-ui` 里跑 `trunk build [--release] [--locked]`，产物落 `crates/hm-ui/dist`，随后由
 * `scripts/stage-tauri-frontend.mjs` 装配进 `dist/tauri` 根（与 TS 悬浮层并存）。
 *
 * - **跟开关走**：tauri.conf.json 的主窗 url 是 TS 主窗（回退）时直接跳过（`--force` 照跑），所以回退只改那一行，
 *   不必同时把 trunk 从构建链里摘掉（scripts/lib/mainWindow.mjs）。
 * - **档位**：缺省 `--release`（出包口径：opt-level z + LTO + wasm-opt，ui-gate 量体积的也是它）；`--dev` 走 trunk 的
 *   debug 档（不跑 LTO / wasm-opt，增量快几倍、带 debug 断言，wasm 大很多、不代表体积与帧耗时）——给
 *   beforeDevCommand 与只要「frontendDist 存在」的 CI 作业（编译 / clippy hm-app、TS 构建自检）用。
 * - **锁文件**：`--locked`，或环境变量 `CI` 为真（GitHub Actions 恒设）时自动加：hm-ui 是独立工作区，
 *   `crates/hm-ui/Cargo.lock` 没跟上依赖时 CI 直接红，不在 runner 上悄悄改锁。
 * - **目标目录**：环境变量 `HM_UI_TARGET_DIR` 给了就作为 trunk 子进程的 `CARGO_TARGET_DIR`（本机约定放 /data，
 *   如编排者门禁用的 `/data/build/hm-target-hmui`，与根工作区的目标目录分开）；没给就照常继承
 *   `CARGO_TARGET_DIR` / cargo 配置 / 缺省的 `crates/hm-ui/target`。
 *
 * 前置工具：wasm32-unknown-unknown 目标、trunk 0.21.14（`Trunk.toml` 的 trunk-version >=0.21.14），
 * wasm-bindgen-cli / wasm-opt 由 trunk 按 hm-ui 的 Cargo.lock 与 Trunk.toml 自取（crates/hm-ui/README.md）。
 *
 * 用法：node scripts/build-ui.mjs [--dev] [--locked] [--force]
 */
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { HM_UI_DIR, MAIN_PAGES, mainBuild } from './lib/mainWindow.mjs';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));

/** 环境变量按「真」读：未设、空串、`0`、`false` 为假。 */
const truthy = (v) => v !== undefined && v !== '' && v !== '0' && v.toLowerCase() !== 'false';

/** 命令行 + 环境 → 选项。 */
export function parseArgs(argv, env) {
  return {
    dev: argv.includes('--dev'),
    locked: argv.includes('--locked') || truthy(env.CI),
    force: argv.includes('--force'),
  };
}

/**
 * trunk 的参数（工作目录 `crates/hm-ui`，入口由 Trunk.toml 的 `target = "index.html"` 定）。
 * `--skip-version-check`：trunk 每次启动缺省去 crates.io 查新版本（联网、与构建无关），构建链里不要它。
 */
export function trunkArgs({ dev = false, locked = false } = {}) {
  return [
    '--skip-version-check',
    'build',
    ...(dev ? [] : ['--release']),
    ...(locked ? ['--locked'] : []),
  ];
}

/** trunk 子进程的环境：`HM_UI_TARGET_DIR` → `CARGO_TARGET_DIR`。 */
export function trunkEnv(env) {
  const out = { ...env };
  if (env.HM_UI_TARGET_DIR) out.CARGO_TARGET_DIR = env.HM_UI_TARGET_DIR;
  return out;
}

function main(argv) {
  const opts = parseArgs(argv, process.env);
  const build = mainBuild(projectRoot);
  if (build !== 'wasm' && !opts.force) {
    console.log(
      `[build-ui] 主窗是 TS（tauri.conf.json 主窗 url = ${MAIN_PAGES.ts}），跳过 hm-ui 构建（--force 照跑）`,
    );
    return 0;
  }
  const args = trunkArgs(opts);
  const env = trunkEnv(process.env);
  console.log(
    `[build-ui] trunk ${args.join(' ')}（工作目录 ${HM_UI_DIR}` +
      `${env.CARGO_TARGET_DIR ? `，CARGO_TARGET_DIR=${env.CARGO_TARGET_DIR}` : ''}）`,
  );
  const r = spawnSync('trunk', args, {
    cwd: path.join(projectRoot, HM_UI_DIR),
    env,
    stdio: 'inherit',
  });
  if (r.error) {
    console.error(
      `[build-ui] 起不来 trunk：${r.error.message}——先装 wasm32-unknown-unknown 目标与 trunk 0.21.14` +
        '（crates/hm-ui/README.md「工具链」）',
    );
    return 1;
  }
  if (r.status !== 0) console.error(`[build-ui] trunk 退出码 ${r.status ?? `信号 ${r.signal}`}`);
  return r.status ?? 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
