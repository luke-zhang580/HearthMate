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
interface InstallerBaseline {
  installers: { msi?: number; nsis?: number };
  headroom: number;
  measuredAt: string | null;
}
interface InstallerSizeLib {
  INSTALLER_MAX_BYTES: number;
  listInstallers(bundleDir: string): Installer[];
  oversizedInstallers(
    installers: Installer[],
    limit?: number | InstallerBaseline | null,
  ): Installer[];
  parseBaseline(text: string): InstallerBaseline | null;
  installerLimit(file: string, baseline: InstallerBaseline | null): number;
}
const loadSizeLib = () =>
  import(
    pathToFileURL(path.join(REPO_ROOT, 'scripts', 'check-installer-size.mjs')).href
  ) as Promise<InstallerSizeLib>;

interface BundleGuardLib {
  forbiddenBundlePaths(paths: Iterable<string>): string[];
}
const loadBundleGuard = () =>
  import(
    pathToFileURL(path.join(REPO_ROOT, 'scripts', 'lib', 'bundleGuard.mjs')).href
  ) as Promise<BundleGuardLib>;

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

test('IR2-H-16：登记了实测基线时按「实测 + 20%」收紧（不超过总闸），坏基线按没有处理', async () => {
  const lib = await loadSizeLib();
  const mib = 1024 * 1024;
  const baseline = lib.parseBaseline(
    JSON.stringify({ installers: { nsis: 10 * mib, msi: 12 * mib }, measuredAt: '2026-09-25' }),
  );
  assert.ok(baseline, '合法基线');
  assert.equal(baseline.headroom, 0.2, '缺省 20% 余量');
  assert.equal(lib.installerLimit('HearthMate_0.9.0_x64-setup.exe', baseline), 12 * mib);
  assert.equal(
    lib.installerLimit('HearthMate_0.9.0_x64_zh-CN.msi', baseline),
    Math.floor(12 * mib * 1.2),
  );
  assert.equal(lib.installerLimit('other.zip', baseline), lib.INSTALLER_MAX_BYTES);
  const over = lib.oversizedInstallers(
    [
      { file: 'a-setup.exe', bytes: 12 * mib },
      { file: 'b-setup.exe', bytes: 12 * mib + 1 },
      { file: 'c.msi', bytes: 14 * mib },
    ],
    baseline,
  );
  assert.deepEqual(
    over.map((i) => i.file),
    ['b-setup.exe'],
    '40 MiB 以内但超出实测 + 20% 的要红',
  );
  // 总闸封顶：基线本身接近 40 MiB 时不因 20% 放宽
  const big = lib.parseBaseline(JSON.stringify({ installers: { nsis: 39 * mib } }));
  assert.equal(lib.installerLimit('x-setup.exe', big), lib.INSTALLER_MAX_BYTES);
  // 没有基线：总闸
  assert.equal(lib.installerLimit('x-setup.exe', null), lib.INSTALLER_MAX_BYTES);
  for (const bad of [
    '{not json',
    '{}',
    JSON.stringify({ installers: {} }),
    JSON.stringify({ installers: { nsis: -1 } }),
    JSON.stringify({ installers: { nsis: 1.5 } }),
    JSON.stringify({ installers: { nsis: 10 }, headroom: 3 }),
  ]) {
    assert.equal(lib.parseBaseline(bad), null, bad);
  }
});

test('IR2-H-16：随包资源与前端产物的「禁止进包」清单——测试夹具 / 测试文件 / 测试目录 / sourcemap', async () => {
  const { forbiddenBundlePaths } = await loadBundleGuard();
  assert.deepEqual(
    forbiddenBundlePaths([
      'data/rules/secrets.json',
      'locales/zh-CN.json',
      'renderer/js/app.js',
      'fixtures/golden/power/real-bg-1.log',
      'crates/hm-app/../../fixtures/x',
      'src/test/rendererDeckLib.test.ts',
      'renderer\\js\\app.js.map',
      'renderer/js/foo.test.js',
      'shared/contract/vectors.js',
      'shared/contract/types.js',
    ]).map((p) => p.split('（')[0]),
    [
      'fixtures/golden/power/real-bg-1.log',
      'crates/hm-app/../../fixtures/x',
      'src/test/rendererDeckLib.test.ts',
      'renderer/js/app.js.map',
      'renderer/js/foo.test.js',
      'shared/contract/vectors.js',
    ],
  );
  // 当前的 bundle.resources 映射干净（verify-production-build 在构建期逐文件再核一遍）
  const resources = (
    JSON.parse(read('crates/hm-app/tauri.conf.json')) as {
      bundle: { resources: Record<string, string> };
    }
  ).bundle.resources;
  assert.deepEqual(
    forbiddenBundlePaths([...Object.keys(resources), ...Object.values(resources)]),
    [],
  );
  // 两个构建脚本都接了这张清单
  assert.match(read('scripts/verify-production-build.mjs'), /forbiddenBundlePaths\(candidates\)/);
  assert.match(read('scripts/stage-tauri-frontend.mjs'), /forbiddenBundlePaths\(/);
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

test('IR-D-24：勾「删除应用程序数据」时一并删凭据管理器里的 HearthMate 凭据（OBS 密码 / Twitch 令牌 / 覆盖页 token）', () => {
  const hooks = tauriConf().bundle.windows.nsis?.installerHooks;
  assert.ok(hooks, '缺 bundle.windows.nsis.installerHooks');
  const text = read(path.posix.join('crates/hm-app', hooks));
  const body = /!macro NSIS_HOOK_POSTUNINSTALL\n([\s\S]*?)!macroend/.exec(text)?.[1] ?? '';
  // 只在勾选且不是 /UPDATE 升级时删（与删 %APPDATA%\HearthMate 同一个条件块）
  const guarded =
    /\$\{If\} \$DeleteAppDataCheckboxState = 1\n\s*\$\{AndIf\} \$UpdateMode <> 1\n([\s\S]*?)\$\{EndIf\}/.exec(
      body,
    )?.[1] ?? '';
  assert.ok(guarded, '找不到「勾选删除数据且非升级」的条件块');
  // 目标名与宿主的写入端同源：keyring 3（windows-native）的 Target Name = `<键>.<服务名>`
  const secrets = read('crates/hm-app/src/integrations/secrets.rs');
  const service = /pub const KEYRING_SERVICE: &str = "([^"]+)";/.exec(secrets)?.[1];
  assert.ok(service, '读不到 KEYRING_SERVICE');
  const list = /pub const ALL_SECRET_KEYS: &\[&str\] = &\[([^\]]*)\];/.exec(secrets)?.[1] ?? '';
  const keys = list
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
    .map((name) => {
      const value = new RegExp(`pub const ${name}: &str = "([^"]+)";`).exec(secrets)?.[1];
      assert.ok(value, `读不到 ${name}`);
      return value;
    });
  assert.equal(keys.length, 4, 'ALL_SECRET_KEYS 应为四个密钥（含 U6 的 twitchRefresh）');
  for (const key of keys) {
    assert.ok(
      guarded.includes(`System::Call 'advapi32::CredDeleteW(w "${key}.${service}", i 1, i 0)'`),
      `卸载钩子没删凭据 ${key}.${service}`,
    );
  }
});

test('IR2-J-16：静默卸载可经 /DELETEAPPDATA 走「删除应用程序数据」，CI 真跑一遍并断言数据目录与凭据已删', () => {
  const hooks = tauriConf().bundle.windows.nsis?.installerHooks;
  assert.ok(hooks, '缺 bundle.windows.nsis.installerHooks');
  const text = read(path.posix.join('crates/hm-app', hooks));
  const pre = /!macro NSIS_HOOK_PREUNINSTALL\n([\s\S]*?)!macroend/.exec(text)?.[1] ?? '';
  assert.match(
    pre,
    /\$\{GetOptions\} \$CMDLINE "\/DELETEAPPDATA" \$R0/,
    'PREUNINSTALL 要认 /DELETEAPPDATA',
  );
  assert.match(pre, /\$\{IfNot\} \$\{Errors\}\n\s*StrCpy \$DeleteAppDataCheckboxState 1/);
  assert.match(pre, /Push \$R0[\s\S]*Pop \$R0/, '借用的寄存器要还原');
  // README 写明按机器安装 + 过肩提权卸载的限制
  assert.match(read('README.md'), /过肩提权/);
  // CI：同一个卸载步骤带上开关，卸前种标记目录与凭据、卸后断言两者都没了
  const rust = read('.github/workflows/rust.yml');
  const at = rust.indexOf('name: Uninstall (silent) and verify clean');
  assert.ok(at > 0, '找不到卸载步骤');
  const step = rust.slice(
    at,
    rust.indexOf('\n      - name:', at + 1) > 0
      ? rust.indexOf('\n      - name:', at + 1)
      : undefined,
  );
  assert.match(step, /-ArgumentList '\/CURRENTUSER', '\/S', '\/DELETEAPPDATA'/);
  assert.match(step, /cmdkey "\/generic:\$cred"/);
  assert.match(step, /\$cred = 'twitchOauth\.HearthMate'/);
  assert.match(step, /卸载后用户数据目录仍在/);
  assert.match(step, /卸载后凭据 \$cred 仍在/);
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
