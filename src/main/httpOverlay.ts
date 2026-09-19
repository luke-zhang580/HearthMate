import * as http from 'node:http';
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import { ENCRYPTED_SECRET_PREFIX } from './settings';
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
export function overlayDeckFromTracker<T>(tracker: { deckVM(): T } | null | undefined): T | null {
  return tracker ? tracker.deckVM() : null;
}

export function deckToOverlayJson(
  deck: {
    name: string;
    totalRemaining: number;
    cards: readonly { name: string; cost: number; remaining: number }[];
    sideboards: readonly {
      ownerName: string;
      cards: readonly { name: string; remaining?: number; initial?: number }[];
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
      cards: sb.cards.map((c) => ({ name: c.name, count: c.remaining ?? c.initial ?? 0 })),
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

export function httpOverlayListenReady(failed: boolean, url: string | undefined | null): boolean {
  return !failed && !!url;
}

/** 轮询后：listen 失败或还没有 URL 都算未就绪 */
export function httpOverlayListenLooksFailed(
  failed: boolean | undefined,
  url: string | undefined | null,
): boolean {
  return !!failed || !url;
}

/**
 * listen 成功/失败回调对应的失败位：成功必须清失败（即使固定延时轮询已先标失败）。
 */
export function httpOverlayFailedFromListenEvent(event: 'ready' | 'error'): boolean {
  return event === 'error';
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

export function httpOverlayRotateOk(url: string | null | undefined): {
  ok: true;
  url: string | null;
  error: null;
} {
  return { ok: true, url: url ?? null, error: null };
}

export function httpOverlayTokenFileBody(token: string): string {
  return `${token}\n`;
}

export function httpOverlayPersistedToken(raw: string | undefined | null): string {
  return raw?.trim() ?? '';
}

/**
 * token 落盘编码：safeStorage 可用时走密文（复用 settings.ts 的 safeStorage:v1: 前缀与降级
 * 语义）；加密不可用（无 DPAPI / 密钥环）时保留现状明文——token 只保护本机 127.0.0.1 服务，
 * 明文是既有边界内的降级而非新增暴露。与 settings.ts 对新密钥"拒写"不同，这里不拒：
 * 拒写会让 token 每次重启重新生成，OBS 浏览器源地址随之漂移。
 */
export function encodeHttpOverlayTokenForDisk(
  token: string,
  encrypt: (value: string) => string | undefined,
): string {
  return encrypt(token) ?? token;
}

/** token 磁盘读取：safeStorage:v1: 前缀走解密（失败视为无 token，上层重新生成）；旧明文原样返回 */
export function decodeHttpOverlayTokenFromDisk(
  raw: string,
  decrypt: (value: string) => string | undefined,
): string {
  if (!raw.startsWith(ENCRYPTED_SECRET_PREFIX)) return raw;
  return decrypt(raw) ?? '';
}

/** 旧明文 token 在加密可用时迁移为密文（对齐 settings.ts 旧明文密钥的加载即迁移语义） */
export function httpOverlayTokenNeedsEncryptMigration(
  rawOnDisk: string,
  encryptAvailable: boolean,
): boolean {
  return encryptAvailable && !!rawOnDisk && !rawOnDisk.startsWith(ENCRYPTED_SECRET_PREFIX);
}

export function httpOverlayTokenFileReadable(path: string | undefined | null): path is string {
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
export function buildDeckHtml(
  initial?: OverlayDeckJson | null,
  token?: string,
  lang: 'zh-CN' | 'en-US' = 'zh-CN',
): string {
  const deck: OverlayDeckJson = initial ?? { name: '', totalRemaining: 0, cards: [] };
  const safeJson = JSON.stringify(deck).replace(/</g, '\\u003c');
  const en = lang === 'en-US';
  const tNoDeck = en ? 'No deck' : '暂无卡组';
  const tRemaining = en ? 'Remaining ' : '剩余 ';
  const tSideboard = en ? 'Sideboard · ' : '备牌 · ';
  const cardRow = (c: OverlayDeckCardJson) =>
    `<div class="row">${
      c.cost != null ? `<span class="gem">${escapeHtml(String(c.cost))}</span>` : ''
    }<span class="name">${escapeHtml(c.name)}</span>` +
    `<span class="cnt">×${escapeHtml(String(c.remaining))}</span></div>`;
  const rows =
    deck.cards.length > 0 ? deck.cards.map(cardRow).join('') : '<div class="empty">—</div>';
  // 备牌区分组（服务端首帧；后续由页面轮询重绘，两处结构保持一致）
  const sbHtml = (deck.sideboards ?? [])
    .map(
      (g) =>
        `<div class="sb-group"><div class="sb-owner">${tSideboard}${escapeHtml(g.owner)}</div>` +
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
  const title = deck.name ? escapeHtml(deck.name) : tNoDeck;
  const meta = deck.name ? `${tRemaining}${deck.totalRemaining || 0}` : '';

  return `<!DOCTYPE html>
<html lang="${lang === 'en-US' ? 'en' : 'zh-CN'}">
<head>
<meta charset="utf-8" />
<!-- CSP 纵深（内容均已转义，此处兜底）：default-src 'none' 基线；页面自身为内联样式/脚本
     故放行 unsafe-inline；connect-src 'self' 仅允许轮询同源 /deck.json；base-uri/form-action
     不随 default-src 回退，显式关死 -->
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'" />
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
      return '<div class="sb-group"><div class="sb-owner">${tSideboard}' +
        esc(g.owner) + '</div>' + rows + '</div>';
    }).join('');
  }
  function render(d) {
    if (!d || !d.name) {
      title.textContent = ${JSON.stringify(tNoDeck)};
      meta.textContent = '';
      list.innerHTML = '<div class="empty">—</div>';
      sb.innerHTML = '';
      return;
    }
    title.textContent = d.name;
    meta.textContent = ${JSON.stringify(tRemaining)} + (d.totalRemaining || 0);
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

/** 元素文本与属性值通用转义：含单引号（A-27），供单引号属性插入点也安全。 */
export function escapeHtml(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

export class HttpOverlayServer {
  private server: http.Server | null = null;
  private _url: string | undefined;
  private _failed = false;
  private getDeck: (() => OverlayDeckJson | null) | null = null;
  lang: 'zh-CN' | 'en-US' = 'zh-CN';
  /** 跨 start/stop 稳定；由主进程持久化，deck/deck.json 均须携带。 */
  private token: string;
  /** listen 真正成功（有 URL）时回调；用于清掉轮询抢先打下的失败位 */
  onReady?: () => void;
  /** listen / start 失败时回调 */
  onError?: () => void;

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
        try {
          server.close();
        } catch (closeErr) {
          console.warn('[httpOverlay] close after listen error failed', closeErr);
        }
        // 已被新一轮 start/stop 替换的陈旧 server：只关不改状态，
        // 否则旧端口的迟到错误会误标新周期失败（回调也不得外发）。
        if (this.server !== server) return;
        this._failed = true;
        this._url = undefined;
        this.server = null;
        this.emitListen('error');
      });
      server.listen(p, '127.0.0.1', () => {
        if (this.server !== server) return;
        this._url = `http://127.0.0.1:${p}/deck?token=${this.token}`;
        this._failed = false;
        this.emitListen('ready');
      });
      this.server = server;
    } catch (err) {
      console.warn('[httpOverlay] start failed', err);
      this._failed = true;
      this._url = undefined;
      this.server = null;
      this.emitListen('error');
    }
  }

  private emitListen(event: 'ready' | 'error'): void {
    const cb = event === 'ready' ? this.onReady : this.onError;
    if (!cb) return;
    try {
      cb();
    } catch (err) {
      console.warn('[httpOverlay] listen callback', err);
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
      const body = JSON.stringify(deck ?? { name: '', totalRemaining: 0, cards: [] });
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
      const html = buildDeckHtml(deck, this.token, this.lang);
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
