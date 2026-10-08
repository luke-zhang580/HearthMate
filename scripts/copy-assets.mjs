import { cpSync, mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

// 与其余脚本同口径：以脚本位置定位仓库根，不依赖 CWD（E-15）
const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const from = (...p) => path.join(projectRoot, 'src', 'renderer', ...p);
const to = (...p) => path.join(projectRoot, 'dist', 'renderer', ...p);

/**
 * TS 树只剩悬浮层 / 独立面板窗（r15 删 TS 主窗页 index.html）：只拷 overlay.html。
 * 主窗专用的两张样式表不进 TS 树——WASM 主窗由 hm-ui 的 trunk 把整个 src/renderer/styles 拷进它自己的产物
 * （装配在 dist/tauri 根的 styles/），dist/renderer/styles 里再放一份只是装进安装包的死文件。
 */
const MAIN_ONLY_STYLES = Object.freeze(['components-main.css', 'main.css']);

mkdirSync(to(), { recursive: true });
cpSync(from('overlay.html'), to('overlay.html'));
cpSync(from('styles'), to('styles'), {
  recursive: true,
  filter: (src) => !MAIN_ONLY_STYLES.includes(path.basename(src)),
});
// 随包资源：内置皮肤纹理（规范 §5.7「底图示例」，skin JSON 里以 asset:texture-1.jpg 引用，D2-26）
cpSync(from('assets'), to('assets'), { recursive: true });
console.log('assets copied');
