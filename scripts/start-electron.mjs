/**
 * `npm start` / `npm run smoke` 的 Electron 启动入口（X-05）。
 *
 * 为什么不直接在 package.json 里写 `electron .`：VS Code / Cursor 等编辑器的集成终端会向子进程注入
 * ELECTRON_RUN_AS_NODE=1，Electron 二进制见到它就以纯 Node 方式启动——require('electron') 返回的是
 * 路径字符串而非 API 对象，dist/main/main.js 在 app.setPath 处报
 * `Cannot read properties of undefined (reading 'setPath')`。这里先从环境里剥掉该变量再 spawn。
 *
 * 用法：node scripts/start-electron.mjs [electron 的附加参数，如 --smoke]
 * 退出码与 Electron 子进程一致（被信号杀掉时按 1 退出）。
 *
 * 注意：src/main/main.ts 自己会给「以 Node 方式运行的工具子进程」设 ELECTRON_RUN_AS_NODE=1，
 * 那是正常用途，不受本脚本影响。
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const require = createRequire(import.meta.url);

let electron;
try {
  // 在纯 Node 里 require('electron') 返回二进制路径（node_modules/electron/index.js）
  electron = require('electron');
} catch (error) {
  console.error(`[start-electron] 无法加载 electron 模块：${error?.message ?? error}`);
  process.exit(1);
}
if (typeof electron !== 'string' || !fs.existsSync(electron)) {
  console.error(
    '[start-electron] electron 二进制不在磁盘上（npm ci --ignore-scripts 装法不会下载它）；请重新 npm install',
  );
  process.exit(1);
}

// X-05：用显式 delete 而不是 `ELECTRON_RUN_AS_NODE: undefined`：意图一眼可见，也不依赖 spawn 对 undefined 的处理。
const env = { ...process.env };
delete env.ELECTRON_RUN_AS_NODE;

const result = spawnSync(electron, [root, ...process.argv.slice(2)], {
  cwd: root,
  stdio: 'inherit',
  env,
});
if (result.error) {
  console.error(`[start-electron] 启动 Electron 失败：${result.error.message}`);
  process.exit(1);
}
process.exit(result.status ?? 1);
