import { cpSync, mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

// 与其余脚本同口径：以脚本位置定位仓库根，不依赖 CWD（E-15）
const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const from = (...p) => path.join(projectRoot, 'src', 'renderer', ...p);
const to = (...p) => path.join(projectRoot, 'dist', 'renderer', ...p);

mkdirSync(to(), { recursive: true });
cpSync(from('index.html'), to('index.html'));
cpSync(from('overlay.html'), to('overlay.html'));
cpSync(from('styles'), to('styles'), { recursive: true });
console.log('assets copied');
