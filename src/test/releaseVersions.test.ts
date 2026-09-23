import test from 'node:test';
import assert from 'node:assert/strict';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

const REPO_ROOT = path.join(__dirname, '..', '..');

interface VersionSources {
  packageJson: string;
  cargoToml: string;
  cargoLock: string;
  tauriConf: string;
  tag?: string;
}
interface CheckVersionsLib {
  cargoWorkspaceVersion(cargoToml: string): string | null;
  cargoLockMemberVersions(cargoLock: string): Map<string, string>;
  versionMismatches(src: VersionSources): string[];
  readVersionSources(root?: string): VersionSources;
  msiVersionProblem(version: string): string | null;
}
const load = () =>
  import(
    pathToFileURL(path.join(REPO_ROOT, 'scripts', 'check-versions.mjs')).href
  ) as Promise<CheckVersionsLib>;

const CARGO_TOML = [
  '[workspace]',
  'members = ["crates/*"]',
  '',
  '[workspace.package]',
  'version = "1.2.3"',
  'edition = "2021"',
  '',
  '[workspace.dependencies]',
  'serde = { version = "1" }',
].join('\n');
const CARGO_LOCK = [
  'version = 4',
  '',
  '[[package]]',
  'name = "hm-app"',
  'version = "1.2.3"',
  '',
  '[[package]]',
  'name = "hm-core"',
  'version = "1.2.3"',
  '',
  '[[package]]',
  'name = "hm-thirdparty-lookalike"',
  'version = "9.9.9"',
  'source = "registry+https://github.com/rust-lang/crates.io-index"',
  '',
].join('\n');
const fixture = (over: Partial<VersionSources> = {}): VersionSources => ({
  packageJson: JSON.stringify({ version: '1.2.3' }),
  cargoToml: CARGO_TOML,
  cargoLock: CARGO_LOCK,
  tauriConf: JSON.stringify({ version: '1.2.3' }),
  ...over,
});

test('EN-11：仓库里的 package.json / Cargo 工作区 / tauri.conf / Cargo.lock 版本一致', async () => {
  const lib = await load();
  assert.deepEqual(lib.versionMismatches(lib.readVersionSources(REPO_ROOT)), []);
});

test('EN-11：只认 [workspace.package] 段的 version，不被依赖表里的 version 带偏', async () => {
  const lib = await load();
  assert.equal(lib.cargoWorkspaceVersion(CARGO_TOML), '1.2.3');
  assert.equal(lib.cargoWorkspaceVersion('[package]\nversion = "0.1.0"\n'), null);
  const members = lib.cargoLockMemberVersions(CARGO_LOCK);
  assert.deepEqual([...members.keys()], ['hm-app', 'hm-core'], '带 source 的注册表包不算成员');
});

test('EN-11：任一处版本不同、lock 没重算、tag 不符都报出来', async () => {
  const lib = await load();
  assert.deepEqual(lib.versionMismatches(fixture()), []);
  assert.deepEqual(lib.versionMismatches(fixture({ tag: 'v1.2.3' })), []);
  assert.deepEqual(lib.versionMismatches(fixture({ tag: 'refs/tags/v1.2.3' })), []);

  const tauri = lib.versionMismatches(fixture({ tauriConf: JSON.stringify({ version: '1.2.4' }) }));
  assert.equal(tauri.length, 1);
  assert.match(tauri[0], /tauri\.conf\.json 1\.2\.4/);

  const cargo = lib.versionMismatches(fixture({ cargoToml: CARGO_TOML.replace('1.2.3', '1.3.0') }));
  // package ≠ cargo，外加两个 lock 成员 ≠ 工作区
  assert.equal(cargo.length, 3, cargo.join('\n'));

  assert.equal(lib.versionMismatches(fixture({ tag: 'v1.2.4' })).length, 1);
  assert.match(lib.versionMismatches(fixture({ tag: 'release-1' }))[0], /不是 v<semver>/);
  assert.match(
    lib.versionMismatches(fixture({ tauriConf: '{}' })).join('\n'),
    /tauri\.conf\.json 没有 version/,
  );
});

test('EN-11：CRLF 检出（Windows autocrlf）照样解析', async () => {
  const lib = await load();
  const crlf = (s: string) => s.replace(/\n/g, '\r\n');
  assert.deepEqual(
    lib.versionMismatches(fixture({ cargoToml: crlf(CARGO_TOML), cargoLock: crlf(CARGO_LOCK) })),
    [],
  );
});

test('E1-03：版本号按 MSI（WiX）口径收紧——只收 x.y.z 与 x.y.z-N，数值不超 bundler 上限', async () => {
  const lib = await load();
  for (const ok of [
    '0.9.0',
    '1.2.3',
    '1.2.3-4',
    '0.0.0-0',
    '255.255.65535',
    '255.255.65535-65535',
  ]) {
    assert.equal(lib.msiVersionProblem(ok), null, ok);
  }
  // tauri-bundler msi/mod.rs：预发行 / 构建元数据只收纯数字且 ≤ 65535；major / minor ≤ 255、patch ≤ 65535；
  // semver 本身不收前导零
  for (const bad of [
    '1.0.0-rc.1',
    '1.0.0-beta',
    '1.0.0-1.2',
    '1.2.3+4',
    '1.2.3-4+5',
    '01.2.3',
    '1.02.3',
    '1.2.03',
    '1.2.3-01',
    '256.0.0',
    '0.256.0',
    '0.0.65536',
    '1.2.3-65536',
    '1.2',
    'v1.2.3',
    '',
  ]) {
    assert.match(lib.msiVersionProblem(bad) ?? '', /MSI/, bad);
  }
});

test('E1-03：三方一致但版本号 MSI 不收时，发版断言与 npm run build 都先报出来', async () => {
  const lib = await load();
  const at = (version: string, tag?: string): VersionSources => ({
    packageJson: JSON.stringify({ version }),
    cargoToml: CARGO_TOML.replace('1.2.3', version),
    cargoLock: CARGO_LOCK.split('"1.2.3"').join(`"${version}"`),
    tauriConf: JSON.stringify({ version }),
    tag,
  });
  // 纯数字预发行 MSI 收（bundler 转成 1.2.3.4）
  assert.deepEqual(lib.versionMismatches(at('1.2.3-4', 'v1.2.3-4')), []);
  // v1.0.0-rc.1：原先断言放行，编译 20 多分钟后才在 msi 步骤报错
  const rc = lib.versionMismatches(at('1.0.0-rc.1', 'v1.0.0-rc.1'));
  assert.ok(
    rc.some((p) => p.startsWith('tag v1.0.0-rc.1') && /MSI/.test(p)),
    rc.join('\n'),
  );
  // 不带 tag（verify-production-build 在 npm run build 末步调）也报：不必等 windows 作业出包才红
  assert.match(
    lib.versionMismatches(at('1.0.0-beta')).join('\n'),
    /package\.json 1\.0\.0-beta.*MSI/,
  );
});
