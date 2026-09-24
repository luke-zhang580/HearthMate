/**
 * IR-E2-08-r1：本地静态服务，只服务已构建的渲染层（`npm run build && npm run stage:tauri`
 * 产出的 `dist/tauri`）。URL 路径与 `dist/tauri` 下的文件路径逐段相同，`renderer/js/*` 里
 * `../../shared/*` 这类相对 import 由浏览器按 URL 解析，不需要服务端做任何路径改写
 * （道理同 `scripts/stage-tauri-frontend.mjs` 头注释）。
 *
 * 用法：`node server.mjs [--port 4790] [--root dist/tauri]`，或 `import { startServer }`。
 */
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.woff2': 'font/woff2',
};

export function startServer({ root, port = 0 } = {}) {
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, 'http://localhost');
    const rel = decodeURIComponent(url.pathname).replace(/^\/+/, '');
    const file = path.join(root, rel || 'renderer/index.html');
    if (!file.startsWith(path.resolve(root))) {
      res.writeHead(403).end();
      return;
    }
    fs.readFile(file, (err, data) => {
      if (err) {
        res.writeHead(404, { 'content-type': 'text/plain' }).end('not found: ' + rel);
        return;
      }
      const ext = path.extname(file);
      res.writeHead(200, { 'content-type': MIME[ext] || 'application/octet-stream' });
      res.end(data);
    });
  });
  return new Promise((resolve) => {
    server.listen(port, '127.0.0.1', () => {
      const addr = server.address();
      resolve({ server, origin: `http://127.0.0.1:${addr.port}` });
    });
  });
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const args = process.argv.slice(2);
  const opt = (flag, def) => {
    const i = args.indexOf(flag);
    return i >= 0 ? args[i + 1] : def;
  };
  const root = path.resolve(opt('--root', 'dist/tauri'));
  const port = Number(opt('--port', '4790'));
  const { origin } = await startServer({ root, port });
  console.log(`cascade-smoke static server: ${origin} (root ${root})`);
}
