import * as tls from 'node:tls';

export type IrcParseResult =
  | { type: 'ping'; token: string }
  | { type: 'command'; cmd: 'deck' | 'wr'; nick: string; channel: string }
  | { type: 'welcome' }
  | { type: 'joined'; nick: string; channel: string }
  | { type: 'authfail'; message: string }
  | { type: 'other' };

/** 解析单行 Twitch IRC：PING / 001 / JOIN / 登录失败 NOTICE / PRIVMSG 命令（!deck|!卡组|!wr） */
export function parseIrcLine(line: string): IrcParseResult {
  const raw = line.replace(/\r$/, '');
  if (!raw) return { type: 'other' };

  if (raw.startsWith('PING ')) {
    return { type: 'ping', token: raw.slice(5) };
  }

  // :tmi.twitch.tv 001 <nick> :Welcome, GLHF! —— 登录成功
  if (/^:\S+ 001 /.test(raw)) return { type: 'welcome' };

  // :tmi.twitch.tv NOTICE * :Login authentication failed —— 登录失败
  const notice = raw.match(/^:\S+ NOTICE \* :(.+)$/i);
  if (notice) {
    const message = notice[1].trim();
    if (
      /login (authentication failed|unsuccessful)|improperly formatted auth|invalid nick/i.test(
        message,
      )
    ) {
      return { type: 'authfail', message };
    }
    return { type: 'other' };
  }

  // :nick!user@host JOIN #channel —— 入房成功
  const join = raw.match(/^:([^!]+)!\S+ JOIN (#\S+)$/i);
  if (join) return { type: 'joined', nick: join[1], channel: join[2] };

  // :nick!user@host PRIVMSG #channel :message
  const m = raw.match(/^:([^!]+)![^ ]+ PRIVMSG (#[^ ]+) :(.+)$/i);
  if (!m) return { type: 'other' };

  const nick = m[1];
  const channel = m[2];
  const text = m[3].trim();
  const lower = text.toLowerCase();
  if (lower === '!deck' || text === '!卡组') {
    return { type: 'command', cmd: 'deck', nick, channel };
  }
  if (lower === '!wr') {
    return { type: 'command', cmd: 'wr', nick, channel };
  }
  return { type: 'other' };
}

const COOLDOWN_MS = 10_000;
/** 重连退避：10 s 起指数增长到 5 min（与 obs.ts 同策略），成功入房后复位 */
export const TWITCH_RECONNECT_MIN_MS = 10_000;
export const TWITCH_RECONNECT_MAX_MS = 5 * 60_000;
/** 客户端主动 PING 周期：Twitch 服务端约 5 min 一次 PING，本端 3 min 一次保活 */
export const TWITCH_PING_INTERVAL_MS = 3 * 60_000;
/** 空闲超时：超过此时长没有收到任何字节即视为静默断链，destroy 并走重连 */
export const TWITCH_IDLE_TIMEOUT_MS = 6 * 60_000;
/** TLS 建连超时：半连接时 destroy 并走重连 */
export const TWITCH_TLS_TIMEOUT_MS = 10_000;
/** IRC 登录超时：等 001 + 目标频道 JOIN，超时 destroy 并走重连 */
export const TWITCH_LOGIN_TIMEOUT_MS = 15_000;
/** 无换行的异常 IRC 流量上限，防止 buf 无限膨胀 */
export const MAX_IRC_BUF = 64 * 1024;
const HOST = 'irc.chat.twitch.tv';
const PORT = 6697;

/** 把 chunk 拼进行缓冲并切出完整行；超长无换行时丢弃残余 */
export function takeIrcLines(
  buf: string,
  chunk: string,
  maxBuf = MAX_IRC_BUF,
): { buf: string; lines: string[] } {
  const parts = (buf + chunk).split('\n');
  let rest = parts.pop() ?? '';
  if (rest.length > maxBuf) rest = '';
  const lines = parts.filter((l) => l.length <= maxBuf);
  return { buf: rest, lines };
}

/** Twitch 频道/昵称白名单：仅小写字母、数字、下划线，长度 1–25 */
const IRC_NAME_RE = /^[a-z0-9_]{1,25}$/;

/** 剥离所有 ASCII 控制字符与空白（含 CR/LF，防 IRC 指令注入） */
function stripControlAndSpace(s: string): string {
  return String(s ?? '').replace(/[\u0000-\u001f\u007f\s]/g, '');
}

/**
 * 规范化频道/昵称：剥控制字符与空白、去前导 #、转小写；
 * 不满足白名单 ^[a-z0-9_]{1,25}$ 时返回 null（拒绝而非修补）。
 */
export function normalizeIrcName(raw: string): string | null {
  const s = stripControlAndSpace(raw).replace(/^#/, '').toLowerCase();
  return IRC_NAME_RE.test(s) ? s : null;
}

/**
 * 规范化 oauth token：剥控制字符与空白，仅接受可选 oauth: 前缀 + 字母数字体；
 * 返回统一的 `oauth:<token>` 形式，不合法返回 null。
 */
export function normalizeOauthToken(raw: string): string | null {
  const s = stripControlAndSpace(raw);
  if (!s) return null;
  const m = s.match(/^(?:oauth:)?([a-z0-9]+)$/i);
  return m ? `oauth:${m[1]}` : null;
}

/** 单条出站 PRIVMSG 上限（Twitch 消息上限 500 字符，预留协议开销余量） */
export const MAX_PRIVMSG_LEN = 400;

/** 出站消息净化：CR/LF 及其他控制字符折叠为空格，并截断到 maxLen */
export function sanitizeOutboundMessage(text: string, maxLen = MAX_PRIVMSG_LEN): string {
  const cleaned = String(text ?? '')
    .replace(/[\r\n\u0000-\u001f\u007f]+/g, ' ')
    .trim();
  return cleaned.length > maxLen ? cleaned.slice(0, maxLen) : cleaned;
}

/** !deck 只分享卡组名和卡组码 */
export function twitchDeckShare(
  deck: { name: string; code?: string } | null | undefined,
): { name: string; code?: string } | null {
  if (!deck) return null;
  return { name: deck.name, code: deck.code };
}

export function twitchBotSyncArgs(s: {
  twitchEnabled?: boolean;
  twitchChannel?: string;
  twitchOauth?: string;
  twitchNick?: string;
}): { enabled: boolean; channel: string; oauth: string; nick?: string } {
  return {
    enabled: !!s.twitchEnabled,
    channel: s.twitchChannel ?? '',
    oauth: s.twitchOauth ?? '',
    nick: s.twitchNick || undefined,
  };
}

export function twitchBotConnected(connected: boolean | undefined): boolean {
  return !!connected;
}

/** 指数退避下一档（含 ±15% 抖动）；纯函数便于单测 */
export function twitchNextReconnectDelay(
  currentMs: number,
  random = Math.random(),
  minMs = TWITCH_RECONNECT_MIN_MS,
  maxMs = TWITCH_RECONNECT_MAX_MS,
): { delayMs: number; nextMs: number } {
  const base = Math.max(minMs, Math.min(maxMs, currentMs));
  const delayMs = Math.round(base * (0.85 + random * 0.3));
  return { delayMs, nextMs: Math.min(maxMs, base * 2) };
}

/** 机器人回复文案：走 locales（A-29）；缺 i18n 时用英文兜底 */
export type TwitchReplyText = (key: string, fallback: string) => string;

export function twitchReplyFormat(text: string, vars: Record<string, string | number>): string {
  return text.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k]) : m));
}

export class TwitchBot {
  private socket: tls.TLSSocket | null = null;
  private buf = '';
  private channel = '';
  private oauth = '';
  private nick = '';
  private wantRun = false;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private tlsTimer: ReturnType<typeof setTimeout> | null = null;
  private loginTimer: ReturnType<typeof setTimeout> | null = null;
  private pingTimer: ReturnType<typeof setInterval> | null = null;
  private idleTimer: ReturnType<typeof setTimeout> | null = null;
  /** 当前退避档位；成功入房复位到最小值 */
  private reconnectDelayMs = TWITCH_RECONNECT_MIN_MS;
  /** 测试可缩短 / 替换；生产走真实 tls.connect */
  private tlsTimeoutMs = TWITCH_TLS_TIMEOUT_MS;
  private loginTimeoutMs = TWITCH_LOGIN_TIMEOUT_MS;
  private pingIntervalMs = TWITCH_PING_INTERVAL_MS;
  private idleTimeoutMs = TWITCH_IDLE_TIMEOUT_MS;
  private tlsConnectFn = tls.connect.bind(tls) as (
    options: tls.ConnectionOptions,
    secureConnectListener?: () => void,
  ) => tls.TLSSocket;
  private lastReplyAt = new Map<'deck' | 'wr', number>();
  private _connected = false;
  private authenticated = false;
  /** 收到登录失败 NOTICE 后置位：凭据不换则重连无意义 */
  private authFailed = false;
  /** 登录失败的服务端原文（A-17：透出到状态页，而非只 console.warn）；凭据变更 / 登录成功后清空 */
  private authFailMessage: string | undefined;
  private onStatus?: () => void;
  private text: TwitchReplyText;

  constructor(
    private getDeck: () => { name: string; code?: string } | null,
    private getRecord: () => { w: number; l: number },
    opts?: { text?: TwitchReplyText },
  ) {
    this.text = opts?.text ?? ((_key, fallback) => fallback);
  }

  get connected(): boolean {
    return this._connected;
  }

  /** 最近一次登录失败原因；未失败 / 已恢复时 undefined */
  get authError(): string | undefined {
    return this.authFailMessage;
  }

  /** 状态变化回调（连接/断开时触发 broadcast） */
  setStatusListener(cb: () => void): void {
    this.onStatus = cb;
  }

  /**
   * 配置齐全且通过白名单校验时启动；否则停止。设置变更时调用。
   * nick 可选：bot 账号与频道不同名时传入（缺省回退频道名）。
   * channel/nick 必须满足 ^[a-z0-9_]{1,25}$，oauth 仅接受字母数字体，均剥离控制字符。
   */
  sync(enabled: boolean, channel: string, oauth: string, nick?: string): void {
    if (!enabled) {
      this.stop();
      return;
    }
    const ch = normalizeIrcName(channel ?? '');
    const token = normalizeOauthToken(oauth ?? '');
    // nick 显式给了但非法 → 视为配置错误整体停机，而不是悄悄换身份
    const nk = nick != null && nick.trim() !== '' ? normalizeIrcName(nick) : ch;
    if (!ch || !token || !nk) {
      if ((channel ?? '').trim() || (oauth ?? '').trim()) {
        console.warn('[twitch] channel/oauth/nick failed sanitization; bot stays stopped');
      }
      this.stop();
      return;
    }
    if (
      this.wantRun &&
      this.channel === ch &&
      this.oauth === token &&
      this.nick === nk &&
      this.socket
    ) {
      return; // 配置未变且已在跑
    }
    this.stop();
    this.channel = ch;
    this.oauth = token;
    this.nick = nk;
    this.wantRun = true;
    this.authFailed = false;
    this.authFailMessage = undefined;
    this.reconnectDelayMs = TWITCH_RECONNECT_MIN_MS;
    this.connect();
  }

  stop(): void {
    this.wantRun = false;
    this.clearReconnect();
    this.teardownSocket();
    this.buf = '';
    this.authenticated = false;
    this.setConnected(false);
  }

  private clearKeepalive(): void {
    if (this.pingTimer) {
      clearInterval(this.pingTimer);
      this.pingTimer = null;
    }
    if (this.idleTimer) {
      clearTimeout(this.idleTimer);
      this.idleTimer = null;
    }
  }

  /** 每收到一个字节就重置；到期即认定静默断链（A-16） */
  private armIdleTimer(sock: tls.TLSSocket): void {
    if (this.idleTimer) clearTimeout(this.idleTimer);
    this.idleTimer = setTimeout(() => {
      this.idleTimer = null;
      if (this.socket !== sock) return;
      console.warn('[twitch] idle timeout, assuming dead connection');
      this.teardownSocket();
      this.authenticated = false;
      this.setConnected(false);
      this.scheduleReconnect();
    }, this.idleTimeoutMs);
    this.idleTimer.unref?.();
  }

  private startPing(sock: tls.TLSSocket): void {
    if (this.pingTimer) clearInterval(this.pingTimer);
    this.pingTimer = setInterval(() => {
      if (this.socket !== sock) return;
      this.sendRaw(`PING :hearthmate-${Date.now()}`);
    }, this.pingIntervalMs);
    this.pingTimer.unref?.();
  }

  private clearReconnect(): void {
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }

  private clearHandshakeTimers(): void {
    if (this.tlsTimer) {
      clearTimeout(this.tlsTimer);
      this.tlsTimer = null;
    }
    if (this.loginTimer) {
      clearTimeout(this.loginTimer);
      this.loginTimer = null;
    }
  }

  /** 移除监听并销毁，避免旧 socket 的 close 误清新连接 */
  private teardownSocket(): void {
    this.clearHandshakeTimers();
    this.clearKeepalive();
    const sock = this.socket;
    this.socket = null;
    if (!sock) return;
    try {
      sock.removeAllListeners();
      sock.destroy();
    } catch {
      /* ignore */
    }
  }

  private setConnected(v: boolean): void {
    if (v) {
      this.clearHandshakeTimers();
      this.reconnectDelayMs = TWITCH_RECONNECT_MIN_MS;
      if (this.socket) this.startPing(this.socket);
    }
    if (this._connected === v) return;
    this._connected = v;
    try {
      this.onStatus?.();
    } catch (err) {
      console.warn('[twitch] status callback error', err);
    }
  }

  private armTlsTimer(sock: tls.TLSSocket): void {
    if (this.tlsTimer) clearTimeout(this.tlsTimer);
    this.tlsTimer = setTimeout(() => {
      this.tlsTimer = null;
      if (this.socket !== sock) return;
      console.warn('[twitch] tls connect timeout');
      this.teardownSocket();
      this.scheduleReconnect();
    }, this.tlsTimeoutMs);
    this.tlsTimer.unref?.();
  }

  private armLoginTimer(sock: tls.TLSSocket): void {
    if (this.loginTimer) clearTimeout(this.loginTimer);
    this.loginTimer = setTimeout(() => {
      this.loginTimer = null;
      if (this.socket !== sock || this._connected) return;
      console.warn('[twitch] irc login timeout');
      this.teardownSocket();
      this.scheduleReconnect();
    }, this.loginTimeoutMs);
    this.loginTimer.unref?.();
  }

  private connect(): void {
    if (!this.wantRun) return;
    try {
      this.teardownSocket();
      this.authenticated = false;
      const sock = this.tlsConnectFn({ host: HOST, port: PORT, servername: HOST }, () => {
        if (this.socket !== sock) return;
        if (this.tlsTimer) {
          clearTimeout(this.tlsTimer);
          this.tlsTimer = null;
        }
        this.armLoginTimer(sock);
        try {
          // oauth 已由 normalizeOauthToken 统一为 oauth:xxx 形式
          sock.write(`PASS ${this.oauth}\r\n`);
          sock.write(`NICK ${this.nick}\r\n`);
          sock.write(`JOIN #${this.channel}\r\n`);
          // 不在此处置 connected：等服务器回 001/JOIN 才算登录成功
        } catch (err) {
          console.warn('[twitch] handshake write failed', err);
        }
      });
      this.socket = sock;
      this.buf = '';
      this.armTlsTimer(sock);
      this.armIdleTimer(sock);
      sock.setEncoding('utf8');
      sock.on('data', (chunk: string) => {
        if (this.socket !== sock) return;
        this.armIdleTimer(sock);
        this.onData(chunk);
      });
      sock.on('error', (err) => {
        if (this.socket !== sock) return;
        console.warn('[twitch] socket error', err);
      });
      sock.on('close', () => {
        if (this.socket !== sock) return;
        this.clearHandshakeTimers();
        this.socket = null;
        this.authenticated = false;
        this.setConnected(false);
        this.scheduleReconnect();
      });
    } catch (err) {
      console.warn('[twitch] connect failed', err);
      this.setConnected(false);
      this.scheduleReconnect();
    }
  }

  private scheduleReconnect(): void {
    if (!this.wantRun) return;
    // 登录失败重连只会再次失败（还可能触发 Twitch 限流），等设置变更由 sync 重启
    if (this.authFailed) return;
    if (this.reconnectTimer) return;
    // 指数退避 + 抖动（A-17）：10 s 起翻倍到 5 min；成功入房后 setConnected 复位
    const { delayMs: delay, nextMs } = twitchNextReconnectDelay(this.reconnectDelayMs);
    this.reconnectDelayMs = nextMs;
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      if (this.wantRun) this.connect();
    }, delay);
    this.reconnectTimer.unref?.();
  }

  private onData(chunk: string): void {
    const taken = takeIrcLines(this.buf, chunk);
    this.buf = taken.buf;
    for (const part of taken.lines) {
      try {
        this.handleLine(part);
      } catch (err) {
        console.warn('[twitch] handle line error', err);
      }
    }
  }

  private handleLine(line: string): void {
    const parsed = parseIrcLine(line);
    if (parsed.type === 'ping') {
      this.sendRaw(`PONG ${parsed.token}`);
      return;
    }
    if (parsed.type === 'welcome') {
      // 001 只表示鉴权成功；必须等目标频道 JOIN 回显才宣告可用。
      this.authFailed = false;
      this.authFailMessage = undefined;
      this.authenticated = true;
      return;
    }
    if (parsed.type === 'joined') {
      if (
        this.authenticated &&
        parsed.nick.toLowerCase() === this.nick &&
        parsed.channel.toLowerCase() === `#${this.channel}`
      ) {
        this.setConnected(true);
      }
      return;
    }
    if (parsed.type === 'authfail') {
      console.warn('[twitch] login failed:', parsed.message);
      this.authFailed = true;
      this.authFailMessage = parsed.message.slice(0, 200);
      this.authenticated = false;
      this.clearHandshakeTimers();
      this.setConnected(false);
      // 状态未变（本就未连接）也要广播一次，让 authError 透出到状态页
      try {
        this.onStatus?.();
      } catch (err) {
        console.warn('[twitch] status callback error', err);
      }
      return;
    }
    if (parsed.type !== 'command' || !this._connected) return;

    const now = Date.now();
    const last = this.lastReplyAt.get(parsed.cmd) ?? 0;
    if (now - last < COOLDOWN_MS) return;
    this.lastReplyAt.set(parsed.cmd, now);

    if (parsed.cmd === 'deck') {
      const deck = this.getDeck();
      if (!deck) {
        this.privmsg(this.text('twitch.reply.noDeck', 'No deck right now'));
      } else {
        const code = deck.code?.trim() || '';
        this.privmsg(code ? `${deck.name} | ${code}` : deck.name);
      }
      return;
    }

    const rec = this.getRecord();
    this.privmsg(
      twitchReplyFormat(this.text('twitch.reply.record', 'Today: {w}W-{l}L'), {
        w: rec.w,
        l: rec.l,
      }),
    );
  }

  private privmsg(text: string): void {
    // deck.name / deck.code 等外部数据：剥控制字符并截断后才能出站
    const msg = sanitizeOutboundMessage(text);
    if (!msg) return;
    this.sendRaw(`PRIVMSG #${this.channel} :${msg}`);
  }

  private sendRaw(line: string): void {
    try {
      // 最后防线：任何出站行不得携带内嵌 CR/LF（防注入额外 IRC 指令）
      this.socket?.write(`${line.replace(/[\r\n]/g, '')}\r\n`);
    } catch (err) {
      console.warn('[twitch] send failed', err);
    }
  }
}
