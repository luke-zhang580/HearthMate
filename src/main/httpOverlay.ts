import * as http from 'node:http';
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import { SECRET_PLACEHOLDER } from './settingsSchema';

export interface OverlayDeckCardJson {
  name: string;
  remaining: number;
  /** 法力费用（CardsDb 解析）；缺省时不渲染费用宝石 */
  cost?: number;
}

/** 备牌区分组（乐队经理 ETC / 千变机甲）：owner 为主人卡名 */
export interface OverlaySideboardJson {
  owner: string;
  cards: { name: string; count: number }[];
}

export interface OverlayDeckJson {
  name: string;
  totalRemaining: number;
  cards: OverlayDeckCardJson[];
  /** 备牌区分组；无备牌时可缺省或空数组 */
  sideboards?: OverlaySideboardJson[];
}

/** DeckVM → OBS 浏览器源 JSON；无卡组时返回 null */
export function overlayDeckFromTracker<T>(
  tracker: { deckVM(): T } | null | undefined,
): T | null {
  return tracker ? tracker.deckVM() : null;
}

export function deckToOverlayJson(
  deck: {
    name: string;
    totalRemaining: number;
    cards: readonly { name: string; cost: number; remaining: number }[];
    sideboards: readonly {
      ownerName: string;
      cards: readonly { name: string; initial: number }[];
    }[];
  } | null,
): OverlayDeckJson | null {
  if (!deck) return null;
  return {
    name: deck.name,
    totalRemaining: deck.totalRemaining,
    cards: deck.cards.map((c) => ({ name: c.name, cost: c.cost, remaining: c.remaining })),
    sideboards: deck.sideboards.map((sb) => ({
      owner: sb.ownerName,
      cards: sb.cards.map((c) => ({ name: c.name, count: c.initial })),
    })),
  };
}

/**
 * Host 头校验：仅接受 127.0.0.1 / localhost / [::1]（可带端口）。
 * 服务本就只绑 127.0.0.1，此检查用于挡 DNS rebinding（攻击域名解析到 127.0.0.1
 * 后从浏览器同源读取本服务）。
 */
export function isAllowedHostHeader(host: string | undefined): boolean {
  if (!host) return false;
  const h = host.trim().toLowerCase();
  const name = h.startsWith('[') ? h.replace(/\]:\d+$/, ']') : h.replace(/:\d+$/, '');
  return name === '127.0.0.1' || name === 'localhost' || name === '[::1]';
}

export const DEFAULT_HTTP_OVERLAY_PORT = 9666;
/** listen 是异步的：短暂轮询后再把失败/URL 刷到状态页 */
export const HTTP_OVERLAY_READY_POLL_MS = 150;

/** 监听端口：非法 / 0 / 越界回退 9666 */
export function httpOverlayListenPort(raw: unknown): number {
  const n = Math.floor(Number(raw));
  if (!Number.isFinite(n) || n < 1 || n > 65535) return DEFAULT_HTTP_OVERLAY_PORT;
  return n;
}

/** 磁盘上的 token 与内存不一致才重写，避免每次 sync 都打盘 */
export function httpOverlayTokenNeedsPersist(
  tokenFile: string,
  persisted: string,
  current: string,
): boolean {
  return !!tokenFile && persisted !== current;
}

/** 未启用 / 启动失败 / 尚未监听时不下发 URL（token 不进广播） */
export function httpOverlayUrlIfReady(
  enabled: boolean,
  failed: boolean,
  url: string | undefined | null,
): string | null {
  if (!enabled || failed) return null;
  return url ?? null;
}

export function httpOverlayListenReady(
  failed: boolean,
  url: string | undefined | null,
): boolean {
  return !failed && !!url;
}

/** 轮询后：listen 失败或还没有 URL 都算未就绪 */
export function httpOverlayListenLooksFailed(
  failed: boolean | undefined,
  url: string | undefined | null,
): boolean {
  return !!failed || !url;
}

export function httpOverlayShouldListen(enabled: boolean): boolean {
  return !!enabled;
}

export function httpOverlayCanRotate<T extends object>(
  server: T | null | undefined,
  tokenFile: string,
): server is T {
  return !!server && !!tokenFile;
}

export function httpOverlayRotateOk(
  url: string | null | undefined,
): { ok: true; url: string | null; error: null } {
  return { ok: true, url: url ?? null, error: null };
}

export function httpOverlayTokenFileBody(token: string): string {
  return `${token}\n`;
}

export function httpOverlayPersistedToken(raw: string | undefined | null): string {
  return raw?.trim() ?? '';
}

export function httpOverlayTokenFileReadable(
  path: string | undefined | null,
): path is string {
  return !!path;
}

/** 设置页展示用：query token 只留末 6 位，非法 URL 整段占位 */
export function maskedHttpOverlayUrl(url: string): string {
  try {
    const parsed = new URL(url);
    const token = parsed.searchParams.get('token') ?? '';
    if (token) parsed.searchParams.set('token', `${SECRET_PLACEHOLDER}${token.slice(-6)}`);
    return parsed.toString();
  } catch {
    return SECRET_PLACEHOLDER;
  }
}

/** 常量时间比较 token（先各自哈希对齐长度，长度差异不泄露时序） */
function safeTokenEqual(a: string, b: string): boolean {
  const ha = createHash('sha256').update(a, 'utf8').digest();
  const hb = createHash('sha256').update(b, 'utf8').digest();
  return timingSafeEqual(ha, hb);
}

/** 生成 OBS 浏览器源用的自包含 HTML（深色透明底、金色系）；token 内嵌供页面轮询 deck.json */
export function buildDeckHtml(initial?: OverlayDeckJson | null, token?: string): string {
  const deck: OverlayDeckJson = initial ?? { name: '', totalRemaining: 0, cards: [] };
  const safeJson = JSON.stringify(deck).replace(/</g, '\\u003c');
  const cardRow = (c: OverlayDeckCardJson) =>
    `<div class="row">${
      c.cost != null ? `<span class="gem">${escapeHtml(String(c.cost))}</span>` : ''
    }<span class="name">${escapeHtml(c.name)}</span>` +
    `<span class="cnt">×${escapeHtml(String(c.remaining))}</span></div>`;
  const rows = deck.cards.length > 0 ? deck.cards.map(cardRow).join('') : '<div class="empty">—</div>';
  // 备牌区分组（服务端首帧；后续由页面轮询重绘，两处结构保持一致）
  const sbHtml = (deck.sideboards ?? [])
    .map(
      (g) =>
        `<div class="sb-group"><div class="sb-owner">备牌 / Sideboard · ${escapeHtml(g.owner)}</div>` +
        g.cards
          .map(
            (c) =>
              `<div class="row"><span class="name">${escapeHtml(c.name)}</span>` +
              `<span class="cnt">×${escapeHtml(String(c.count))}</span></div>`,
          )
          .join('') +
        '</div>',
    )
    .join('');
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
  .gem {
    flex-shrink: 0;
    min-width: 16px;
    padding: 0 2px;
    text-align: center;
    border-radius: 3px;
    background: rgba(38, 84, 164, 0.9);
    color: #dbe9ff;
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .empty { color: rgba(232, 200, 114, 0.55); font-size: 12px; }
  #sb {
    margin-top: 8px;
    padding-top: 6px;
    border-top: 1px solid rgba(232, 200, 114, 0.25);
  }
  #sb:empty { display: none; }
  .sb-owner {
    font-size: 11px;
    color: rgba(232, 200, 114, 0.8);
    margin: 4px 0 2px;
  }
</style>
</head>
<body>
<div id="wrap">
  <div id="title">${title}</div>
  <div id="meta">${meta}</div>
  <div id="list">${rows}</div>
  <div id="sb">${sbHtml}</div>
</div>
<script>
(function () {
  var title = document.getElementById('title');
  var meta = document.getElementById('meta');
  var list = document.getElementById('list');
  var sb = document.getElementById('sb');
  var boot = ${safeJson};
  var TOKEN = ${JSON.stringify(token ?? '')};
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }
  function cardRow(c) {
    var gem = c.cost == null ? '' : '<span class="gem">' + esc(c.cost) + '</span>';
    return '<div class="row">' + gem + '<span class="name">' + esc(c.name) +
      '</span><span class="cnt">×' + esc(c.remaining) + '</span></div>';
  }
  function renderSb(d) {
    var groups = d && Array.isArray(d.sideboards) ? d.sideboards : [];
    sb.innerHTML = groups.map(function (g) {
      var rows = (Array.isArray(g.cards) ? g.cards : []).map(function (c) {
        return '<div class="row"><span class="name">' + esc(c.name) +
          '</span><span class="cnt">×' + esc(c.count) + '</span></div>';
      }).join('');
      return '<div class="sb-group"><div class="sb-owner">备牌 / Sideboard · ' +
        esc(g.owner) + '</div>' + rows + '</div>';
    }).join('');
  }
  function render(d) {
    if (!d || !d.name) {
      title.textContent = '暂无卡组 / No deck';
      meta.textContent = '';
      list.innerHTML = '<div class="empty">—</div>';
      sb.innerHTML = '';
      return;
    }
    title.textContent = d.name;
    meta.textContent = '剩余 ' + (d.totalRemaining || 0);
    var cards = Array.isArray(d.cards) ? d.cards : [];
    list.innerHTML = cards.length
      ? cards.map(cardRow).join('')
      : '<div class="empty">—</div>';
    renderSb(d);
  }
  function refresh() {
    fetch('/deck.json?token=' + encodeURIComponent(TOKEN))
      .then(function (r) { return r.json(); })
      .then(render)
      .catch(function () {});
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
  /** 跨 start/stop 稳定；由主进程持久化，deck/deck.json 均须携带。 */
  private token: string;

  constructor(token?: string) {
    this.token = /^[0-9a-f]{32}$/i.test(token ?? '')
      ? String(token).toLowerCase()
      : randomBytes(16).toString('hex');
  }

  get accessToken(): string {
    return this.token;
  }

  get url(): string | undefined {
    return this._url;
  }

  get failed(): boolean {
    return this._failed;
  }

  rotateToken(nextToken?: string): string {
    this.token = /^[0-9a-f]{32}$/i.test(nextToken ?? '')
      ? String(nextToken).toLowerCase()
      : randomBytes(16).toString('hex');
    if (this._url) {
      const url = new URL(this._url);
      url.searchParams.set('token', this.token);
      this._url = url.toString();
    }
    return this.token;
  }

  /** 启用时监听 127.0.0.1:port；失败仅 warn 并标记 failed。url 携带随机 token。 */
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
            if (!res.headersSent) res.writeHead(500);
            res.end('error');
          } catch (err2) {
            console.warn('[httpOverlay] failed to finalize error response', err2);
          }
        }
      });
      // 本地覆盖页：短超时 + 限制连接数，避免挂起 socket 堆积
      server.timeout = 15_000;
      server.headersTimeout = 10_000;
      server.requestTimeout = 10_000;
      server.maxConnections = 32;
      server.on('error', (err) => {
        console.warn('[httpOverlay] listen error', err);
        this._failed = true;
        this._url = undefined;
        try {
          server.close();
        } catch (closeErr) {
          console.warn('[httpOverlay] close after listen error failed', closeErr);
        }
        if (this.server === server) this.server = null;
      });
      server.listen(p, '127.0.0.1', () => {
        this._url = `http://127.0.0.1:${p}/deck?token=${this.token}`;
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
      s.closeAllConnections();
    } catch {
      /* 旧 Node 无此 API 时忽略 */
    }
    try {
      s.close();
    } catch (err) {
      console.warn('[httpOverlay] close error', err);
    }
  }

  /** query ?token= 或请求头 x-overlay-token 与持久化随机 token 匹配才放行 */
  private isAuthorized(req: http.IncomingMessage, query: URLSearchParams): boolean {
    if (!this.token) return false;
    const header = req.headers['x-overlay-token'];
    const fromHeader = typeof header === 'string' ? header : Array.isArray(header) ? header[0] : '';
    const provided = query.get('token') ?? fromHeader;
    return !!provided && safeTokenEqual(provided, this.token);
  }

  private handle(req: http.IncomingMessage, res: http.ServerResponse): void {
    // 防 DNS rebinding：Host 必须是本机
    if (!isAllowedHostHeader(req.headers.host)) {
      res.writeHead(403, { 'Content-Type': 'text/plain; charset=utf-8' });
      res.end('forbidden');
      return;
    }
    const rawUrl = req.url || '/';
    const qIdx = rawUrl.indexOf('?');
    const url = qIdx >= 0 ? rawUrl.slice(0, qIdx) : rawUrl;
    const query = new URLSearchParams(qIdx >= 0 ? rawUrl.slice(qIdx + 1) : '');

    if (req.method === 'GET' && url === '/deck.json') {
      if (!this.isAuthorized(req, query)) {
        res.writeHead(401, { 'Content-Type': 'text/plain; charset=utf-8' });
        res.end('unauthorized');
        return;
      }
      const deck = this.getDeck?.() ?? null;
      const body = JSON.stringify(
        deck ?? { name: '', totalRemaining: 0, cards: [] },
      );
      // 不设 Access-Control-Allow-Origin：页面与接口同源，无需跨域放行
      res.writeHead(200, {
        'Content-Type': 'application/json; charset=utf-8',
        'Cache-Control': 'no-store',
        'X-Content-Type-Options': 'nosniff',
      });
      res.end(body);
      return;
    }
    if (req.method === 'GET' && (url === '/deck' || url === '/deck/')) {
      if (!this.isAuthorized(req, query)) {
        res.writeHead(401, { 'Content-Type': 'text/plain; charset=utf-8' });
        res.end('unauthorized');
        return;
      }
      const deck = this.getDeck?.() ?? null;
      const html = buildDeckHtml(deck, this.token);
      res.writeHead(200, {
        'Content-Type': 'text/html; charset=utf-8',
        'Cache-Control': 'no-store',
        'X-Content-Type-Options': 'nosniff',
      });
      res.end(html);
      return;
    }
    res.writeHead(404);
    res.end('not found');
  }
}
