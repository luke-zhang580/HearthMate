/**
 * `npm start` 的侧车步骤（E-12）：内存侧车是可选功能——缺 exe 时应用自动降级为纯日志模式并在状态页提示，
 * 所以开发启动不应被它卡住。
 * - 调用 scripts/build-sidecar.mjs 走 cargo（Windows 优先本机已装目标：msvc→gnu）；
 * - cargo 不在 PATH 时仍查找 rustup 默认的 ~/.cargo/bin（编辑器终端经常没刷新用户 PATH）；
 * - Rust 工具链缺失或编译失败时告警后继续（应用以纯日志模式启动）；
 * - 设 HEARTHMATE_SIDECAR_REQUIRED=1 可把失败变成阻断（真机验证侧车时用）。
 */
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { readCargoVersion, withCargoPath } from './lib/resolveCargo.mjs';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const required = process.env.HEARTHMATE_SIDECAR_REQUIRED === '1';

function skip(reason) {
  if (required) {
    console.error(`[sidecar-dev] ${reason}（HEARTHMATE_SIDECAR_REQUIRED=1，阻断）`);
    process.exit(1);
  }
  console.warn(`[sidecar-dev] ${reason}；跳过侧车构建，应用将以纯日志模式启动`);
}

// X-05：与 e2e-electron.mjs / start-electron.mjs 保持一致，不把编辑器终端注入的
// ELECTRON_RUN_AS_NODE 往下传。
const env = { ...process.env };
delete env.ELECTRON_RUN_AS_NODE;
const cargoEnv = withCargoPath(env);

const cargo = readCargoVersion(cargoEnv);
if (!cargo) {
  skip('未找到 Rust 工具链（cargo）');
} else {
  const result = spawnSync(
    process.execPath,
    [
      path.join(projectRoot, 'scripts', 'build-sidecar.mjs'),
      '--out-dir',
      path.join('build', 'sidecar-dev'),
    ],
    { cwd: projectRoot, stdio: 'inherit', env: cargoEnv },
  );
  if (result.error) {
    skip(`无法启动构建脚本：${result.error.message}`);
  } else if (result.status !== 0) {
    skip(`侧车构建失败（exit ${result.status}）`);
  } else {
    console.log('[sidecar-dev] 侧车已构建到 build/sidecar-dev/');
  }
}
