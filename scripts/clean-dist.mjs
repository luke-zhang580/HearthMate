import { existsSync, readdirSync, rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const distDir = path.join(projectRoot, 'dist');

/**
 * 清理普通编译产物，但保留正在被 `cargo tauri dev` 提供服务的 staged 前端。
 *
 * Tauri 没有 devUrl 时会直接读取 dist/tauri。过去这里整棵删除 dist，任何会先跑
 * `npm run build` 的维护脚本（例如 refresh-archetypes）都会让已启动的 WebView
 * 立即变成白屏，直到另一次 stage:tauri。正式装配仍由 stage-tauri-frontend 全量替换。
 */
export function cleanDist(root = distDir) {
  if (!existsSync(root)) return;
  for (const name of readdirSync(root)) {
    if (name === 'tauri') continue;
    rmSync(path.join(root, name), {
      recursive: true,
      force: true,
      maxRetries: 3,
      retryDelay: 100,
    });
  }
}

const isDirect =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isDirect) {
  cleanDist();
  console.log('dist cleaned (preserved dist/tauri)');
}
