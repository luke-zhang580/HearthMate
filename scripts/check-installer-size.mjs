/**
 * 安装包体积预算（E1-11 / EN-17 的另一半）：CI 出包之后断言 msi / nsis 都不超过上限。
 *
 * 为什么是 40 MiB：随包资源约 2 MB（卡库快照两份各有 3 MB 上限、规则表、locales），
 * release + LTO 的 hearthmate.exe 在 NSIS（LZMA）/ MSI（CAB）压缩后预计十几 MB，
 * `webviewInstallMode = embedBootstrapper`（D-17）再加约 1.8 MB。40 MiB 留出一倍余量，
 * 同时能拦住「误切成 offlineInstaller（+127 MB）」「把大文件打进 resources」这类失控。
 * 首批真机 / CI 出包实测后按实际体积收紧（CI 日志逐个打印体积）。
 *
 * 用法：node scripts/check-installer-size.mjs [bundle 目录，缺省 target/release/bundle]
 * 找不到任何安装包也算失败（出包步骤悄悄没产物时不能静默放行）。
 */
import { existsSync, readdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/** 单个安装包的体积上限（字节）。 */
export const INSTALLER_MAX_BYTES = 40 * 1024 * 1024;

/** bundle 目录下认作安装包的文件：`msi/*.msi` 与 `nsis/*-setup.exe`（与 release.yml 收集口径一致）。 */
export function listInstallers(bundleDir) {
  const out = [];
  for (const [sub, test] of [
    ['msi', (n) => n.toLowerCase().endsWith('.msi')],
    ['nsis', (n) => n.toLowerCase().endsWith('-setup.exe')],
  ]) {
    const dir = path.join(bundleDir, sub);
    if (!existsSync(dir)) continue;
    for (const name of readdirSync(dir)) {
      if (!test(name)) continue;
      const file = path.join(dir, name);
      out.push({ file, bytes: statSync(file).size });
    }
  }
  return out;
}

/** 超预算的安装包（纯函数，便于单测）。 */
export function oversizedInstallers(installers, maxBytes = INSTALLER_MAX_BYTES) {
  return installers.filter((i) => i.bytes > maxBytes);
}

const mib = (bytes) => `${(bytes / 1024 / 1024).toFixed(1)} MiB`;

function main(argv) {
  const bundleDir = path.resolve(argv[0] ?? path.join('target', 'release', 'bundle'));
  const installers = listInstallers(bundleDir);
  if (installers.length === 0) {
    console.error(`[installer-size] ${bundleDir} 下没有 msi / nsis 安装包`);
    return 1;
  }
  for (const i of installers) {
    console.log(
      `[installer-size] ${path.basename(i.file)}：${mib(i.bytes)}（上限 ${mib(INSTALLER_MAX_BYTES)}）`,
    );
  }
  const over = oversizedInstallers(installers);
  if (over.length > 0) {
    console.error(
      `[installer-size] 超出体积预算：${over.map((i) => `${path.basename(i.file)} ${mib(i.bytes)}`).join('，')}`,
    );
    return 1;
  }
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
