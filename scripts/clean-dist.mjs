import { rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const distDir = path.join(projectRoot, 'dist');

rmSync(distDir, {
  recursive: true,
  force: true,
  maxRetries: 3,
  retryDelay: 100,
});

console.log('dist cleaned');
