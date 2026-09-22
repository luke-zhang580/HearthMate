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
