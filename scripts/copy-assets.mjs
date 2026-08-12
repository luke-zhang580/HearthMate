import { cpSync, mkdirSync } from 'node:fs';

mkdirSync('dist/renderer', { recursive: true });
cpSync('src/renderer/index.html', 'dist/renderer/index.html');
cpSync('src/renderer/overlay.html', 'dist/renderer/overlay.html');
cpSync('src/renderer/styles', 'dist/renderer/styles', { recursive: true });
console.log('assets copied');
