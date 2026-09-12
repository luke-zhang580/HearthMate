/**
 * `npm start` 的侧车步骤（E-12）：内存侧车是可选功能——缺 exe 时应用自动降级为纯日志模式并在状态页提示，
 * 所以开发启动不应被它卡住。
 * - 非 Windows：直接跳过（侧车只能在 Windows 上编译与运行）。
 * - Windows：调用 scripts/build-sidecar.ps1；PowerShell / csc 缺失或编译失败时告警后继续。
 * - 设 HEARTHMATE_SIDECAR_REQUIRED=1 可把失败变成阻断（真机验证侧车时用）。
 */
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const required = process.env.HEARTHMATE_SIDECAR_REQUIRED === '1';

function skip(reason) {
  if (required) {
    console.error(`[sidecar-dev] ${reason}（HEARTHMATE_SIDECAR_REQUIRED=1，阻断）`);
    process.exit(1);
  }
  console.warn(`[sidecar-dev] ${reason}；跳过侧车构建，应用将以纯日志模式启动`);
}

if (process.platform !== 'win32') {
  skip(`当前平台 ${process.platform} 无法编译 C# 侧车`);
} else {
  // X-05：与 e2e-electron.mjs / start-electron.mjs 保持一致，不把编辑器终端注入的
  // ELECTRON_RUN_AS_NODE 往下传（这里 spawn 的是 PowerShell，剥离无害）。
  const env = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  const result = spawnSync(
    'powershell',
    [
      '-NoProfile',
      '-ExecutionPolicy',
      'Bypass',
      '-File',
      path.join(projectRoot, 'scripts', 'build-sidecar.ps1'),
      '-OutputPath',
      path.join(projectRoot, 'build', 'sidecar-dev', 'HmReader.exe'),
    ],
    { cwd: projectRoot, stdio: 'inherit', env },
  );
  if (result.error) {
    skip(`无法启动 PowerShell：${result.error.message}`);
  } else if (result.status !== 0) {
    skip(`侧车构建失败（exit ${result.status}）`);
  } else {
    console.log('[sidecar-dev] 侧车已构建到 build/sidecar-dev/HmReader.exe');
  }
}
