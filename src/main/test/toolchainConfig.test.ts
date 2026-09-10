/**
 * 第二波 W3「工程收口」的仓库配置锁：
 *   Q9  —— TypeScript 归一为单包（不再有 typescript6 / @typescript/native 双别名）；
 *   E-06 —— prefer-const / no-useless-assignment 已升回 error 且退出 lint 账本；
 *   E-09 —— 三个根 tsconfig 开启 noUnusedLocals / noUnusedParameters，变体靠 extends 继承；
 *   R-01 —— typecheck:dts 门禁接入 npm run build、CI 与 pre-push。
 * 这些是构建/门禁形状，改坏了不会被普通用例发现，所以在这里单独上锁。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';

const REPO_ROOT = path.join(__dirname, '..', '..', '..');
const readText = (rel: string) => fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8');
const readJson = <T>(rel: string): T => JSON.parse(readText(rel)) as T;

interface PkgJson {
  scripts: Record<string, string>;
  devDependencies: Record<string, string>;
}
interface TsConfig {
  extends?: string;
  compilerOptions?: Record<string, unknown>;
}

test('Q9：TypeScript 单包——devDependencies 无 npm: 别名，typescript 为真 6.0.x', () => {
  const pkg = readJson<PkgJson>('package.json');
  assert.equal(
    Object.hasOwn(pkg.devDependencies, '@typescript/native'),
    false,
    '@typescript/native 别名应已删除',
  );
  for (const [name, spec] of Object.entries(pkg.devDependencies)) {
    assert.equal(spec.startsWith('npm:'), false, `${name} 仍是 npm: 别名：${spec}`);
  }
  // typescript-eslint（≤8.70）的 peerDependencies 仍是 >=4.8.4 <6.1.0，所以锁在 6.0.x
  assert.match(pkg.devDependencies.typescript, /^\^6\.0\./);
});

test('Q9：eslint.config.mjs 头注释描述的是单包布局，且写明升 TS 7 的条件', () => {
  const cfg = readText('eslint.config.mjs');
  assert.equal(cfg.includes('双版本布局'), false, '头注释仍在描述已撤销的双版本布局');
  assert.equal(cfg.includes('@typescript/typescript6'), false);
  assert.match(cfg, /单包布局/);
  // 升级条件必须留在注释里，否则下一个人不知道什么时候能动
  assert.match(cfg, /typescript-eslint/);
  assert.match(cfg, /<6\.1\.0/);
});

test('E-06：prefer-const / no-useless-assignment 已升回 error 且退出账本', () => {
  const cfg = readText('eslint.config.mjs');
  assert.match(cfg, /'no-useless-assignment': 'error'/);
  assert.match(cfg, /'prefer-const': 'error'/);
  const ledger = /LINT_BASELINE_BEGIN[\s\S]*?LINT_BASELINE_END/.exec(cfg);
  assert.ok(ledger, '账本块缺失');
  assert.equal(ledger[0].includes('prefer-const'), false, 'error 级规则不该出现在 warn 账本里');
  assert.equal(ledger[0].includes('no-useless-assignment'), false);
});

test('E-06：no-misused-promises / no-unused-expressions / switch-exhaustiveness-check 已升 error 且退出账本', () => {
  const cfg = readText('eslint.config.mjs');
  assert.match(cfg, /'@typescript-eslint\/no-misused-promises': 'error'/);
  assert.match(cfg, /'@typescript-eslint\/no-unused-expressions': 'error'/);
  assert.match(cfg, /'@typescript-eslint\/switch-exhaustiveness-check': 'error'/);
  const ledger = /LINT_BASELINE_BEGIN[\s\S]*?LINT_BASELINE_END/.exec(cfg);
  assert.ok(ledger, '账本块缺失');
  for (const rule of [
    'no-misused-promises',
    'no-unused-expressions',
    'switch-exhaustiveness-check',
  ]) {
    assert.equal(ledger[0].includes(rule), false, `${rule} 已是 error，不该留在 warn 账本里`);
  }
});

test('E-09：三个根 tsconfig 开启 noUnusedLocals / noUnusedParameters', () => {
  for (const rel of ['tsconfig.shared.json', 'tsconfig.main.json', 'tsconfig.renderer.json']) {
    const co = readJson<TsConfig>(rel).compilerOptions ?? {};
    assert.equal(co.noUnusedLocals, true, `${rel} 缺 noUnusedLocals`);
    assert.equal(co.noUnusedParameters, true, `${rel} 缺 noUnusedParameters`);
  }
});

test('E-09：prod / test 变体靠 extends 继承根配置，不得自行关掉这两项', () => {
  const variants: Record<string, string> = {
    'tsconfig.main.prod.json': './tsconfig.main.json',
    'tsconfig.main.test.json': './tsconfig.main.json',
    'tsconfig.shared.test.json': './tsconfig.shared.json',
    'tsconfig.renderer.test.json': './tsconfig.renderer.json',
  };
  for (const [rel, parent] of Object.entries(variants)) {
    const cfg = readJson<TsConfig>(rel);
    assert.equal(cfg.extends, parent, `${rel} 的 extends 变了`);
    const co = cfg.compilerOptions ?? {};
    assert.equal(Object.hasOwn(co, 'noUnusedLocals'), false, `${rel} 覆盖了 noUnusedLocals`);
    assert.equal(
      Object.hasOwn(co, 'noUnusedParameters'),
      false,
      `${rel} 覆盖了 noUnusedParameters`,
    );
  }
});

test('R-01：typecheck:dts 门禁接入 build / CI / pre-push', () => {
  const pkg = readJson<PkgJson>('package.json');
  assert.match(pkg.scripts['typecheck:dts'], /tsconfig\.dts\.json/);
  assert.match(pkg.scripts.build, /typecheck:dts/, 'npm run build 未跑 .d.ts 门禁');
  assert.match(readText('.github/workflows/ci.yml'), /npm run typecheck:dts/);
  assert.match(readText('scripts/pre-push.sh'), /npm run typecheck:dts/);
});

test('R-01：tsconfig.dts.json 保持 skipLibCheck=false 且只覆盖项目自己的 .d.ts', () => {
  const cfg = readJson<TsConfig>('tsconfig.dts.json');
  const co = cfg.compilerOptions ?? {};
  assert.equal(co.skipLibCheck, false, '关掉 skipLibCheck 就是本门禁的全部意义');
  assert.equal(co.noEmit, true);
  assert.deepEqual((cfg as { include?: string[] }).include, ['src/**/*.d.ts']);
});
