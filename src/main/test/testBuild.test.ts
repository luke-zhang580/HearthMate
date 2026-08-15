import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';

const root = path.join(__dirname, '..', '..', '..');

test('测试构建走增量 tsc，不清空整个 .test-dist', () => {
  const pkg = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8'));
  assert.match(pkg.scripts['build:test'], /prune-test-dist/);
  assert.doesNotMatch(pkg.scripts['build:test'], /clean-test-dist/);

  const tsconfig = JSON.parse(readFileSync(path.join(root, 'tsconfig.main.test.json'), 'utf8'));
  assert.equal(tsconfig.compilerOptions.incremental, true);
  assert.equal(tsconfig.compilerOptions.tsBuildInfoFile, '.test-dist/main.tsbuildinfo');
});
