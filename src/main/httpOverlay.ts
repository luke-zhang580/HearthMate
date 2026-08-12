import * as http from 'node:http';

export interface OverlayDeckJson {
  name: string;
  totalRemaining: number;
  cards: { name: string; remaining: number }[];
}

/** 生成 OBS 浏览器源用的自包含 HTML（深色透明底、金色系） */
export function buildDeckHtml(initial?: OverlayDeckJson | null): string {
  const deck = initial ?? { name: '', totalRemaining: 0, cards: [] };
  const safeJson = JSON.stringify(deck).replace(/</g, '\\u003c');
  const rows =
    deck.cards.length > 0
      ? deck.cards
          .map(
            (c) =>
              `<div class="row"><span class="name">${escapeHtml(c.name)}</span>` +
              `<span class="cnt">×${escapeHtml(String(c.remaining))}</span></div>`,
          )
          .join('')
      : '<div class="empty">—</div>';
  const title = deck.name ? escapeHtml(deck.name) : '暂无卡组 / No deck';
  const meta = deck.name ? `剩余 ${deck.totalRemaining || 0}` : '';

  return `<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>HearthMate Deck</title>
<style>
  html, body {
    margin: 0;
    padding: 0;
    background: transparent;
    color: #e8c872;
    font-family: "Segoe UI", "Microsoft YaHei", sans-serif;
    font-size: 14px;
    line-height: 1.35;
  }
  #wrap {
    padding: 8px 10px;
    background: rgba(12, 10, 6, 0.55);
    min-width: 180px;
    max-width: 320px;
  }
  #title {
    font-size: 13px;
    font-weight: 600;
    color: #f0d78c;
    margin-bottom: 6px;
    letter-spacing: 0.02em;
    border-bottom: 1px solid rgba(232, 200, 114, 0.35);
    padding-bottom: 4px;
  }
  #meta {
    font-size: 11px;
    color: rgba(232, 200, 114, 0.75);
    margin-bottom: 6px;
  }
  #list {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .row {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    padding: 1px 0;
  }
  .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: #f5e6b8;
  }
  .cnt {
    flex-shrink: 0;
    color: #c9a227;
    font-variant-numeric: tabular-nums;
  }
  .empty { color: rgba(232, 200, 114, 0.55); font-size: 12px; }
</style>
</head>
<body>
<div id="wrap">
  <div id="title">${title}</div>
  <div id="meta">${meta}</div>
  <div id="list">${rows}</div>
</div>
<script>
(function () {
  var title = document.getElementById('title');
  var meta = document.getElementById('meta');
  var list = document.getElementById('list');
  var boot = ${safeJson};
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }
  function render(d) {
    if (!d || !d.name) {
      title.textContent = '暂无卡组 / No deck';
      meta.textContent = '';
      list.innerHTML = '<div class="empty">—</div>';
      return;
    }
    title.textContent = d.name;
    meta.textContent = '剩余 ' + (d.totalRemaining || 0);
    var cards = Array.isArray(d.cards) ? d.cards : [];
    if (!cards.length) {
      list.innerHTML = '<div class="empty">—</div>';
      return;
    }
    list.innerHTML = cards.map(function (c) {
      return '<div class="row"><span class="name">' + esc(c.name) +
        '</span><span class="cnt">×' + esc(c.remaining) + '</span></div>';
    }).join('');
  }
  function refresh() {
    fetch('/deck.json').then(function (r) { return r.json(); }).then(render).catch(function () {});
  }
  render(boot);
  setInterval(refresh, 2000);
})();
</script>
</body>
</html>`;
}

function escapeHtml(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

export class HttpOverlayServer {
  private server: http.Server | null = null;
  private _url: string | undefined;
  private _failed = false;
  private getDeck: (() => OverlayDeckJson | null) | null = null;

  get url(): string | undefined {
    return this._url;
  }

  get failed(): boolean {
    return this._failed;
  }

  /** 启用时监听 127.0.0.1:port；失败仅 warn 并标记 failed */
  start(port: number, getDeck: () => OverlayDeckJson | null): void {
    this.stop();
    this.getDeck = getDeck;
    this._failed = false;
    this._url = undefined;
    const p = Math.floor(Number(port)) || 9666;

    try {
      const server = http.createServer((req, res) => {
        try {
          this.handle(req, res);
        } catch (err) {
          console.warn('[httpOverlay] request error', err);
          try {
            res.writeHead(500);
            res.end('error');
          } catch {
            /* ignore */
          }
        }
      });
      server.on('error', (err) => {
        console.warn('[httpOverlay] listen error', err);
        this._failed = true;
        this._url = undefined;
        try {
          server.close();
        } catch {
          /* ignore */
        }
        if (this.server === server) this.server = null;
      });
      server.listen(p, '127.0.0.1', () => {
        this._url = `http://127.0.0.1:${p}/deck`;
        this._failed = false;
      });
      this.server = server;
    } catch (err) {
      console.warn('[httpOverlay] start failed', err);
      this._failed = true;
      this._url = undefined;
      this.server = null;
    }
  }

  stop(): void {
    const s = this.server;
    this.server = null;
    this._url = undefined;
    this._failed = false;
    this.getDeck = null;
    if (!s) return;
    try {
      s.close();
    } catch (err) {
      console.warn('[httpOverlay] close error', err);
    }
  }

  private handle(req: http.IncomingMessage, res: http.ServerResponse): void {
    const url = (req.url || '/').split('?')[0];
    if (req.method === 'GET' && url === '/deck.json') {
      const deck = this.getDeck?.() ?? null;
      const body = JSON.stringify(
        deck ?? { name: '', totalRemaining: 0, cards: [] },
      );
      res.writeHead(200, {
        'Content-Type': 'application/json; charset=utf-8',
        'Access-Control-Allow-Origin': '*',
        'Cache-Control': 'no-store',
      });
      res.end(body);
      return;
    }
    if (req.method === 'GET' && (url === '/deck' || url === '/deck/')) {
      const deck = this.getDeck?.() ?? null;
      const html = buildDeckHtml(deck);
      res.writeHead(200, {
        'Content-Type': 'text/html; charset=utf-8',
        'Cache-Control': 'no-store',
      });
      res.end(html);
      return;
    }
    res.writeHead(404);
    res.end('not found');
  }
}
