import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { UPDATE_REPO_ENV, readPackageUpdateRepo, resolveUpdateRepo } from '../version';

const REPO_ROOT = path.join(__dirname, '..', '..', '..');

test('E-07：环境变量优先于 package.json；两者都须是 owner/repo 形状', () => {
  const pkg = JSON.stringify({ hearthmate: { updateRepo: 'owner/from-pkg' } });
  assert.equal(
    resolveUpdateRepo({ [UPDATE_REPO_ENV]: 'owner/from-env' }, () => pkg),
    'owner/from-env',
  );
  assert.equal(
    resolveUpdateRepo({}, () => pkg),
    'owner/from-pkg',
  );
  assert.equal(
    resolveUpdateRepo({ [UPDATE_REPO_ENV]: '  owner/from-env  ' }, () => pkg),
    'owner/from-env',
  );
  // 非法环境变量不回落到 package.json：显式配置错了就明确关闭，而不是悄悄用别的源
  assert.equal(
    resolveUpdateRepo({ [UPDATE_REPO_ENV]: 'https://github.com/o/r' }, () => pkg),
    '',
  );
  assert.equal(
    resolveUpdateRepo({ [UPDATE_REPO_ENV]: 'owner' }, () => pkg),
    '',
  );
  assert.equal(
    resolveUpdateRepo({ [UPDATE_REPO_ENV]: '../x/y' }, () => pkg),
    '',
  );
});

test('E-07：package.json 缺字段 / 非字符串 / 读取抛错 → 空串（维持 D3 不检查更新）', () => {
  assert.equal(readPackageUpdateRepo(JSON.stringify({ version: '0.9.0' })), '');
  assert.equal(readPackageUpdateRepo(JSON.stringify({ hearthmate: { updateRepo: 42 } })), '');
  assert.equal(readPackageUpdateRepo('not json'), '');
  assert.equal(
    resolveUpdateRepo({}, () => JSON.stringify({ hearthmate: { updateRepo: 'bad repo' } })),
    '',
  );
  assert.equal(
    resolveUpdateRepo({}, () => {
      throw new Error('ENOENT');
    }),
    '',
  );
});

test('E-07：仓库 package.json 自带 hearthmate.updateRepo 字段且默认为空（D3 裁决现状）', () => {
  const json = fs.readFileSync(path.join(REPO_ROOT, 'package.json'), 'utf8');
  const pkg = JSON.parse(json) as { hearthmate?: { updateRepo?: unknown } };
  assert.ok(pkg.hearthmate && 'updateRepo' in pkg.hearthmate);
  assert.equal(readPackageUpdateRepo(json), '');
  assert.equal(
    resolveUpdateRepo({}, () => json),
    '',
  );
});
