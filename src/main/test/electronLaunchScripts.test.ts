/**
 * X-05 的仓库形状锁：Electron 启动脚本必须剥离 ELECTRON_RUN_AS_NODE。
 *
 * VS Code / Cursor 等编辑器终端会向子进程注入 ELECTRON_RUN_AS_NODE=1，Electron 二进制见到它就以纯 Node
 * 方式启动——require('electron') 返回路径字符串，dist/main/main.js 在 app.setPath 处崩掉。
 * 因此三份 spawn 脚本都要先从 env 里 delete 掉它，且 package.json 的 start / smoke 不得再直接调 `electron .`
 * （那样没有机会剥离）。这些是脚本形状，普通用例发现不了，这里单独上锁。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';

const REPO_ROOT = path.join(__dirname, '..', '..', '..');
const readText = (rel: string) => fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8');

const LAUNCH_SCRIPTS = [
  'scripts/e2e-electron.mjs',
  'scripts/sidecar-dev.mjs',
  'scripts/start-electron.mjs',
];

test('X-05：三份 spawn 脚本都显式 delete env.ELECTRON_RUN_AS_NODE 并把 env 传给 spawnSync', () => {
  for (const rel of LAUNCH_SCRIPTS) {
    const src = readText(rel);
    assert.match(src, /delete env\.ELECTRON_RUN_AS_NODE;/, `${rel} 未剥离 ELECTRON_RUN_AS_NODE`);
    // 剥离后的 env 必须真的传下去，否则 delete 是空转
    assert.match(
      src,
      /spawnSync\([\s\S]*?\benv\b[\s\S]*?\)/,
      `${rel} 的 spawnSync 未传入剥离后的 env`,
    );
  }
});

test('X-05：package.json 的 start / smoke 经 scripts/start-electron.mjs 启动，不再直接 `electron .`', () => {
  const pkg = JSON.parse(readText('package.json')) as { scripts: Record<string, string> };
  for (const name of ['start', 'smoke']) {
    const script = pkg.scripts[name];
    assert.ok(script, `package.json 缺 scripts.${name}`);
    assert.doesNotMatch(script, /(^|&&\s*)electron\s+\./, `scripts.${name} 仍直接调用 electron .`);
    assert.match(
      script,
      /node scripts\/start-electron\.mjs/,
      `scripts.${name} 未经 start-electron.mjs`,
    );
  }
  assert.match(pkg.scripts.smoke, /start-electron\.mjs --smoke/, 'smoke 丢了 --smoke 参数');
});

test('X-05：start-electron.mjs 透传命令行参数并以子进程退出码退出', () => {
  const src = readText('scripts/start-electron.mjs');
  assert.match(src, /process\.argv\.slice\(2\)/, '未把附加参数透传给 Electron');
  assert.match(src, /stdio:\s*'inherit'/, '应继承 stdio，否则看不到应用日志');
  assert.match(src, /process\.exit\(result\.status/, '未以子进程退出码退出');
});
