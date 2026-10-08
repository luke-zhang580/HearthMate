import { cpSync, mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

// 与其余脚本同口径：以脚本位置定位仓库根，不依赖 CWD（E-15）
const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const from = (...p) => path.join(projectRoot, 'src', 'renderer', ...p);
const to = (...p) => path.join(projectRoot, 'dist', 'renderer', ...p);

/**
 * r15：TS 主窗（r15-rebase-main）与 TS 悬浮层（r15-del-ovl-ts）都已删除，TS 宿主页与样式表不再拷——dist/renderer 也不再
 * 装配进 dist/tauri（stage 只装 hm-ui 产物，hm-ui 的 trunk 自己拷 src/renderer/styles / assets / icons.svg）。
 * 这里只剩内置皮肤纹理一步；整份脚本随 r15-de-npm 删除。
 */
mkdirSync(to(), { recursive: true });
// 随包资源：内置皮肤纹理（规范 §5.7「底图示例」，skin JSON 里以 asset:texture-1.jpg 引用，D2-26）
cpSync(from('assets'), to('assets'), { recursive: true });
console.log('assets copied');
