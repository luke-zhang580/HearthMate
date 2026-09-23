/**
 * WP-1G 安装器与构建脚本的形状锁（E1-11 / F2-17 / E1-16）：这几处都只在 Windows 出包或
 * 开发者本机交叉编译时才生效，普通用例覆盖不到，回退成旧写法时在这里先红。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

const REPO_ROOT = path.join(__dirname, '..', '..');
const read = (rel: string) =>
  fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8').replace(/\r\n/g, '\n');

interface Installer {
  file: string;
  bytes: number;
}
interface InstallerSizeLib {
  INSTALLER_MAX_BYTES: number;
  listInstallers(bundleDir: string): Installer[];
  oversizedInstallers(installers: Installer[], maxBytes?: number): Installer[];
}
const loadSizeLib = () =>
  import(
    pathToFileURL(path.join(REPO_ROOT, 'scripts', 'check-installer-size.mjs')).href
  ) as Promise<InstallerSizeLib>;

interface TauriConf {
  bundle: {
    windows: {
      webviewInstallMode?: { type?: string };
      nsis?: { installerHooks?: string };
    };
  };
}
const tauriConf = () => JSON.parse(read('crates/hm-app/tauri.conf.json')) as TauriConf;

test('E1-11（D-17）：WebView2 引导程序随包（embedBootstrapper），不再依赖安装时在线下载', () => {
  assert.equal(tauriConf().bundle.windows.webviewInstallMode?.type, 'embedBootstrapper');
});

test('E1-11：安装包体积预算——超上限的挑出来，恰好等于上限放行', async () => {
  const lib = await loadSizeLib();
  const max = lib.INSTALLER_MAX_BYTES;
  assert.ok(max >= 20 * 1024 * 1024 && max <= 64 * 1024 * 1024, `上限不合理：${max}`);
  const over = lib.oversizedInstallers([
    { file: 'a.msi', bytes: max },
    { file: 'b-setup.exe', bytes: max + 1 },
    { file: 'c-setup.exe', bytes: 130 * 1024 * 1024 }, // offlineInstaller 量级
  ]);
  assert.deepEqual(
    over.map((i) => i.file),
    ['b-setup.exe', 'c-setup.exe'],
  );
});

test('E1-11：只认 msi/*.msi 与 nsis/*-setup.exe（与发版收集口径一致）', async () => {
  const lib = await loadSizeLib();
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-bundle-'));
  try {
    fs.mkdirSync(path.join(dir, 'msi'));
    fs.mkdirSync(path.join(dir, 'nsis'));
    fs.writeFileSync(path.join(dir, 'msi', 'HearthMate_0.9.0_x64_zh-CN.msi'), 'x'.repeat(10));
    fs.writeFileSync(path.join(dir, 'nsis', 'HearthMate_0.9.0_x64-setup.exe'), 'x'.repeat(20));
    fs.writeFileSync(path.join(dir, 'nsis', 'nsis-output.log'), 'noise');
    const got = lib
      .listInstallers(dir)
      .map((i) => [path.basename(i.file), i.bytes] as const)
      .sort();
    assert.deepEqual(got, [
      ['HearthMate_0.9.0_x64-setup.exe', 20],
      ['HearthMate_0.9.0_x64_zh-CN.msi', 10],
    ]);
    assert.deepEqual(lib.listInstallers(path.join(dir, 'missing')), []);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('E1-11：rust.yml / release.yml 出包之后都跑体积预算', () => {
  for (const rel of ['.github/workflows/rust.yml', '.github/workflows/release.yml']) {
    const text = read(rel);
    const build = text.indexOf('cargo tauri build');
    const check = text.indexOf('node scripts/check-installer-size.mjs target/release/bundle');
    assert.ok(build > 0, `${rel} 没有出包步骤`);
    assert.ok(check > build, `${rel} 出包之后没跑体积预算`);
  }
});

test('F2-17：卸载勾「删除应用程序数据」时补删 %APPDATA%\\HearthMate（Tauri 模板只删 identifier 目录）', () => {
  const hooks = tauriConf().bundle.windows.nsis?.installerHooks;
  assert.ok(hooks, '缺 bundle.windows.nsis.installerHooks');
  const text = read(path.posix.join('crates/hm-app', hooks));
  const body = /!macro NSIS_HOOK_POSTUNINSTALL\n([\s\S]*?)!macroend/.exec(text)?.[1] ?? '';
  assert.match(body, /\$\{If\} \$DeleteAppDataCheckboxState = 1/, '只在勾选时删');
  assert.match(body, /\$\{AndIf\} \$UpdateMode <> 1/, '升级（/UPDATE）时不得删用户数据');
  assert.match(body, /SetShellVarContext current/);
  assert.match(body, /RmDir \/r "\$APPDATA\\HearthMate"/);
  // 目录名必须与 paths.rs 的 PRODUCT_NAME 一致（改一边忘一边 = 删错 / 删不到）
  assert.match(read('crates/hm-app/src/paths.rs'), /pub const PRODUCT_NAME: &str = "HearthMate";/);
});

test('E1-16：交叉编译脚本不替开发者接受微软 SDK 许可', () => {
  const text = read('scripts/cross-build-windows.mjs');
  assert.doesNotMatch(
    text,
    /XWIN_ACCEPT_LICENSE\s*:\s*['"]/,
    '脚本不得在子进程环境里自行写入 XWIN_ACCEPT_LICENSE',
  );
  assert.doesNotMatch(text, /env\.XWIN_ACCEPT_LICENSE\s*=(?!=)/);
  assert.match(text, /https:\/\/go\.microsoft\.com\/fwlink\/\?LinkId=2086102/, '要给出许可链接');
});
