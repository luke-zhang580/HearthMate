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
 * - **测量包**（W10）：`--measure` 给 trunk 加 `--features replay`，把回放驱动（`?frames=N`）、状态页 PoC（`?page=status`）
 *   与帧耗时打点 `#hm-perf` 编进悬浮层包，给 `crates/hm-ui/tools/measure.mjs` / `hm-browser measure` 用；产物同样落
 *   `crates/hm-ui/dist`，体积不作数（`check-ui-size` 会超限），出货 / 量体积前不带 `--measure` 重建。
 * - **锁文件**：`--locked`，或环境变量 `CI` 为真（GitHub Actions 恒设）时自动加：hm-ui 是独立工作区，
 *   `crates/hm-ui/Cargo.lock` 没跟上依赖时 CI 直接红，不在 runner 上悄悄改锁。
 * - **目标目录**：环境变量 `HM_UI_TARGET_DIR` 给了就作为 trunk 子进程的 `CARGO_TARGET_DIR`（本机约定放 /data，
 *   如编排者门禁用的 `/data/build/hm-target-hmui`，与根工作区的目标目录分开）；没给就照常继承
 *   `CARGO_TARGET_DIR` / cargo 配置 / 缺省的 `crates/hm-ui/target`。
 * - **路径前缀映射（R12-X1 / r11 NEW-02，只在 release 档）**：wasm 里的 panic 定位串内嵌构建机绝对路径——hm-ui
 *   工作区外的 path 依赖（`crates/hm-contract`，cargo 传绝对路径）带仓库根，crates.io 依赖带 `$CARGO_HOME/registry/src/…`；
 *   换 worktree / 换机器体积就浮动数百字节（r12 验收方 1 122 450 vs 编排者 1 122 921，源码相同）。release 档给 cargo
 *   追加 `--remap-path-prefix`：仓库根 → `/hm`、`$CARGO_HOME` → `/cargo`、`$RUSTUP_HOME` → `/rustup`（std 预编译时已映射成
 *   `/rustc/<hash>`，一般不出现，防装了 rust-src 后被还原成本机路径），见 {@link remapPrefixes}。
 *   · 经 `CARGO_ENCODED_RUSTFLAGS` 传（路径里有空格也不会被 cargo 按空格切开）：已有的 `CARGO_ENCODED_RUSTFLAGS` /
 *     `RUSTFLAGS` 原样保留、映射追加在后（{@link withRustflags}）。代价是 cargo 配置文件里的 `build.rustflags` /
 *     `target.<triple>.rustflags` 会被环境变量盖掉——仓库根的 `.cargo/config.toml` 没写、`crates/hm-ui` 下没有 `.cargo/`（src/test/uiSizeBudget.test.ts 锁住）。
 *   · 增量缓存：RUSTFLAGS 进 cargo 指纹，**首次**带映射的 release 构建把 wasm32 一侧的依赖整体重编一次（host 侧的
 *     build script / proc-macro 不受影响：trunk 显式传 `--target`，RUSTFLAGS 不作用于 host 产物）；之后映射不变即照常增量。
 *     映射源路径含仓库根，不同 worktree 共用一个目标目录会互相冲刷（门禁固定在一个 worktree，不受影响）。
 *   · `--dev` 不加：debug 档不量体积，CI 的 debug 作业（rust-cache 的依赖产物）不因此失效。
 *   · 编排者门禁与 CI 一律经本脚本构建（不再直调 trunk）；`scripts/check-ui-size.mjs` 在 wasm 里搜到这几条源路径
 *     即判「未经映射、不作数」。
 *
 * 前置工具：wasm32-unknown-unknown 目标、trunk 0.21.14（`Trunk.toml` 的 trunk-version >=0.21.14），
 * wasm-bindgen-cli / wasm-opt 由 trunk 按 hm-ui 的 Cargo.lock 与 Trunk.toml 自取（crates/hm-ui/README.md）。
 *
 * 用法：node scripts/build-ui.mjs [--dev] [--measure] [--locked] [--force]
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
    measure: argv.includes('--measure'),
    locked: argv.includes('--locked') || truthy(env.CI),
    force: argv.includes('--force'),
  };
}

/**
 * trunk 的参数（工作目录 `crates/hm-ui`，入口由 Trunk.toml 的 `target = "index.html"` 定）。`measure`：测量包
 * （cargo feature `replay`，见头注释）。
 * `--skip-version-check`：trunk 每次启动缺省去 crates.io 查新版本（联网、与构建无关），构建链里不要它。
 */
export function trunkArgs({ dev = false, measure = false, locked = false } = {}) {
  return [
    '--skip-version-check',
    'build',
    ...(dev ? [] : ['--release']),
    ...(measure ? ['--features', 'replay'] : []),
    ...(locked ? ['--locked'] : []),
  ];
}

/** 路径前缀映射的目标（release 档；`scripts/check-ui-size.mjs` 与 `cargo xtask ui-size` 的「未映射」断言共用）。 */
export const REMAP_REPO = '/hm';
export const REMAP_CARGO_HOME = '/cargo';
export const REMAP_RUSTUP_HOME = '/rustup';

/**
 * 构建机绝对路径 → 固定前缀的映射表 `[{ from, to }]`：仓库根、`$CARGO_HOME`（缺省 `<家目录>/.cargo`）、
 * `$RUSTUP_HOME`（缺省 `<家目录>/.rustup`）；家目录按 cargo / rustup 的口径取（Windows `USERPROFILE`，其余 `HOME`），
 * 取不到的那条不映射。同一目录只映射一次（先到先得），按 `from` 的长度升序稳定排序——rustc 对同一路径取**最后一条**
 * 匹配的映射，更长（更具体）的放后面才生效（如 CARGO_HOME 放在仓库里时）。
 * `platform` 只决定路径语法（`path.win32` / `path.posix`），便于单测。
 */
export function remapPrefixes({ root, env = process.env, platform = process.platform }) {
  const p = platform === 'win32' ? path.win32 : path.posix;
  const home = platform === 'win32' ? env.USERPROFILE : env.HOME;
  const dirOf = (explicit, fallback) => {
    if (explicit) return p.resolve(explicit);
    return home ? p.join(home, fallback) : null;
  };
  const seen = new Set();
  const out = [];
  for (const m of [
    { from: p.resolve(root), to: REMAP_REPO },
    { from: dirOf(env.CARGO_HOME, '.cargo'), to: REMAP_CARGO_HOME },
    { from: dirOf(env.RUSTUP_HOME, '.rustup'), to: REMAP_RUSTUP_HOME },
  ]) {
    if (!m.from || seen.has(m.from)) continue;
    seen.add(m.from);
    out.push(m);
  }
  return out.sort((a, b) => a.from.length - b.from.length);
}

/** 映射表 → rustc 参数。 */
export function remapFlags(prefixes) {
  return prefixes.map(({ from, to }) => `--remap-path-prefix=${from}=${to}`);
}

/**
 * 在子进程环境里**追加** rustc 参数：取 cargo 原本会用的环境变量参数（`CARGO_ENCODED_RUSTFLAGS` 优先，设了空串即
 * 「无参数」；否则 `RUSTFLAGS` 按空格切、去空项——与 cargo `rustflags_from_env` 同口径），接上 `extra`，统一写回
 * `CARGO_ENCODED_RUSTFLAGS`（`\x1f` 分隔），并删掉 `RUSTFLAGS`（cargo 有前者时本就不读后者）。
 */
export function withRustflags(env, extra) {
  const out = { ...env };
  let base = [];
  if (env.CARGO_ENCODED_RUSTFLAGS !== undefined) {
    base = env.CARGO_ENCODED_RUSTFLAGS === '' ? [] : env.CARGO_ENCODED_RUSTFLAGS.split('\x1f');
  } else if (env.RUSTFLAGS !== undefined) {
    base = env.RUSTFLAGS.split(' ')
      .map((s) => s.trim())
      .filter(Boolean);
  }
  out.CARGO_ENCODED_RUSTFLAGS = [...base, ...extra].join('\x1f');
  delete out.RUSTFLAGS;
  return out;
}

/**
 * trunk 子进程的环境：`HM_UI_TARGET_DIR` → `CARGO_TARGET_DIR`；release 档（`dev` 为假）再追加路径前缀映射
 * （{@link remapPrefixes}，`root` / `platform` 缺省取本仓库与本机，单测可注入）。
 */
export function trunkEnv(
  env,
  { dev = false, root = projectRoot, platform = process.platform } = {},
) {
  let out = { ...env };
  if (env.HM_UI_TARGET_DIR) out.CARGO_TARGET_DIR = env.HM_UI_TARGET_DIR;
  if (!dev) out = withRustflags(out, remapFlags(remapPrefixes({ root, env, platform })));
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
  const env = trunkEnv(process.env, { dev: opts.dev });
  const remap = opts.dev
    ? ''
    : `，路径映射 ${remapPrefixes({ root: projectRoot })
        .map((m) => `${m.from} → ${m.to}`)
        .join('、')}`;
  console.log(
    `[build-ui] trunk ${args.join(' ')}（工作目录 ${HM_UI_DIR}` +
      `${env.CARGO_TARGET_DIR ? `，CARGO_TARGET_DIR=${env.CARGO_TARGET_DIR}` : ''}${remap}）`,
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
