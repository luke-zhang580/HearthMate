/**
 * sidecar-dev / build-sidecar 必须能在「rustup 已装、编辑器 PATH 未刷新」时找到 cargo。
 * 这些是脚本行为，普通用例发现不了，这里按隔离 env 测，不依赖本机是否已装 Rust。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

const REPO_ROOT = path.join(__dirname, '..', '..', '..');
const cargoName = process.platform === 'win32' ? 'cargo.exe' : 'cargo';

interface ResolveCargoLib {
  resolveCargo(env?: NodeJS.ProcessEnv): string | null;
  withCargoPath(env?: NodeJS.ProcessEnv): NodeJS.ProcessEnv;
  selectSidecarTargets(
    explicit: string,
    platform: NodeJS.Platform,
    installed: string[] | null,
  ): string[];
  cargoTargetDir(env: NodeJS.ProcessEnv | undefined, crateDir: string): string;
  resolveSidecarExe(targetDir: string, target: string): string | null;
}

const load = () =>
  import(
    pathToFileURL(path.join(REPO_ROOT, 'scripts', 'lib', 'resolveCargo.mjs')).href
  ) as Promise<ResolveCargoLib>;

function fakeCargoHome(t: { after(fn: () => void): void }): { home: string; cargo: string } {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cargo-home-'));
  t.after(() => fs.rmSync(home, { recursive: true, force: true }));
  const bin = path.join(home, 'bin');
  fs.mkdirSync(bin, { recursive: true });
  const cargo = path.join(bin, cargoName);
  fs.writeFileSync(cargo, '');
  return { home, cargo };
}

test('resolveCargo：CARGO_HOME/bin 命中，不依赖进程 PATH', async (t) => {
  const lib = await load();
  const { home, cargo } = fakeCargoHome(t);
  assert.equal(lib.resolveCargo({ CARGO_HOME: home, PATH: '', Path: '' }), cargo);
});

test('resolveCargo：HEARTHMATE_CARGO 覆盖 rustup 默认布局', async (t) => {
  const lib = await load();
  const { home } = fakeCargoHome(t);
  const overrideDir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cargo-override-'));
  t.after(() => fs.rmSync(overrideDir, { recursive: true, force: true }));
  const override = path.join(overrideDir, cargoName);
  fs.writeFileSync(override, '');
  assert.equal(
    lib.resolveCargo({ CARGO_HOME: home, HEARTHMATE_CARGO: override, PATH: '', Path: '' }),
    override,
  );
});

test('resolveCargo：覆盖路径不存在时继续搜 CARGO_HOME', async (t) => {
  const lib = await load();
  const { home, cargo } = fakeCargoHome(t);
  assert.equal(
    lib.resolveCargo({
      CARGO_HOME: home,
      HEARTHMATE_CARGO: path.join(home, 'missing-cargo'),
      PATH: '',
      Path: '',
    }),
    cargo,
  );
});

test('resolveCargo：没有任何候选时返回 null', async () => {
  const lib = await load();
  const empty = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cargo-empty-'));
  try {
    assert.equal(lib.resolveCargo({ CARGO_HOME: empty, PATH: '', Path: '' }), null);
  } finally {
    fs.rmSync(empty, { recursive: true, force: true });
  }
});

test('withCargoPath：把 CARGO_HOME/bin 插到 PATH 最前', async (t) => {
  const lib = await load();
  const { home } = fakeCargoHome(t);
  const env = lib.withCargoPath({ CARGO_HOME: home, PATH: '/usr/bin', Path: '/usr/bin' });
  const expectedBin = path.join(home, 'bin');
  const parts = String(env.PATH).split(path.delimiter);
  assert.equal(path.resolve(parts[0]!), path.resolve(expectedBin));
});

test('selectSidecarTargets：Windows 只装了 gnu 就不要先空跑 msvc', async () => {
  const lib = await load();
  assert.deepEqual(lib.selectSidecarTargets('', 'win32', ['x86_64-pc-windows-gnu']), [
    'x86_64-pc-windows-gnu',
  ]);
  assert.deepEqual(lib.selectSidecarTargets('', 'win32', null), [
    'x86_64-pc-windows-msvc',
    'x86_64-pc-windows-gnu',
  ]);
  assert.deepEqual(lib.selectSidecarTargets('x86_64-pc-windows-gnu', 'win32', null), [
    'x86_64-pc-windows-gnu',
  ]);
  assert.deepEqual(lib.selectSidecarTargets('', 'linux', null), ['x86_64-pc-windows-gnu']);
});

test('cargoTargetDir：尊重 CARGO_TARGET_DIR，否则回落 crate/target', async () => {
  const lib = await load();
  const crate = path.join(os.tmpdir(), 'hm-crate');
  assert.equal(lib.cargoTargetDir({}, crate), path.join(crate, 'target'));
  assert.equal(
    lib.cargoTargetDir({ CARGO_TARGET_DIR: path.join(os.tmpdir(), 'hm-cargo-cache') }, crate),
    path.resolve(path.join(os.tmpdir(), 'hm-cargo-cache')),
  );
});

test('resolveSidecarExe：能在 CARGO_TARGET_DIR/<triple>/release 找到产物', async (t) => {
  const lib = await load();
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-cargo-target-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const exe = path.join(root, 'x86_64-pc-windows-gnu', 'release', 'HmReader.exe');
  fs.mkdirSync(path.dirname(exe), { recursive: true });
  fs.writeFileSync(exe, '');
  assert.equal(lib.resolveSidecarExe(root, 'x86_64-pc-windows-gnu'), exe);
  assert.equal(lib.resolveSidecarExe(root, 'x86_64-pc-windows-msvc'), null);
});

test('sidecar-dev.mjs 走 resolveCargo，不再只 spawn PATH 里的 cargo', () => {
  const src = fs.readFileSync(path.join(REPO_ROOT, 'scripts', 'sidecar-dev.mjs'), 'utf8');
  assert.match(src, /from '\.\/lib\/resolveCargo\.mjs'/);
  assert.match(src, /readCargoVersion/);
  assert.match(src, /delete env\.ELECTRON_RUN_AS_NODE;/);
});

test('build-sidecar.mjs 按 cargoTargetDir 找 HmReader.exe，不写死 crate/target', () => {
  const src = fs.readFileSync(path.join(REPO_ROOT, 'scripts', 'build-sidecar.mjs'), 'utf8');
  assert.match(src, /resolveSidecarExe/);
  assert.match(src, /cargoTargetDir/);
  assert.doesNotMatch(src, /crateDir,\s*'target',\s*built/);
});
