import * as tls from 'node:tls';

export type IrcParseResult =
  | { type: 'ping'; token: string }
  | { type: 'command'; cmd: 'deck' | 'wr'; nick: string; channel: string }
  | { type: 'other' };

/** 解析单行 Twitch IRC：PING / PRIVMSG 命令（!deck|!卡组|!wr） */
export function parseIrcLine(line: string): IrcParseResult {
  const raw = line.replace(/\r$/, '');
  if (!raw) return { type: 'other' };

  if (raw.startsWith('PING ')) {
    return { type: 'ping', token: raw.slice(5) };
  }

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
const RECONNECT_MS = 30_000;
const HOST = 'irc.chat.twitch.tv';
const PORT = 6697;

export class TwitchBot {
  private socket: tls.TLSSocket | null = null;
  private buf = '';
  private channel = '';
  private oauth = '';
  private nick = '';
  private wantRun = false;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private lastReplyAt = new Map<'deck' | 'wr', number>();
  private _connected = false;
  private onStatus?: () => void;

  constructor(
    private getDeck: () => { name: string; code?: string } | null,
    private getRecord: () => { w: number; l: number },
  ) {}

  get connected(): boolean {
    return this._connected;
  }

  /** 状态变化回调（连接/断开时触发 broadcast） */
  setStatusListener(cb: () => void): void {
    this.onStatus = cb;
  }

  /** 配置齐全时启动；否则停止。设置变更时调用。 */
  sync(enabled: boolean, channel: string, oauth: string): void {
    const ch = channel.trim().replace(/^#/, '').toLowerCase();
    const token = oauth.trim();
    if (!enabled || !ch || !token) {
      this.stop();
      return;
    }
    if (this.wantRun && this.channel === ch && this.oauth === token && this.socket) {
      return; // 配置未变且已在跑
    }
    this.stop();
    this.channel = ch;
    this.oauth = token;
    this.nick = ch;
    this.wantRun = true;
    this.connect();
  }

  stop(): void {
    this.wantRun = false;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    const sock = this.socket;
    this.socket = null;
    if (sock) {
      try {
        sock.removeAllListeners();
        sock.destroy();
      } catch {
        /* ignore */
      }
    }
    this.setConnected(false);
  }

  private setConnected(v: boolean): void {
    if (this._connected === v) return;
    this._connected = v;
    try {
      this.onStatus?.();
    } catch (err) {
      console.warn('[twitch] status callback error', err);
    }
  }

  private connect(): void {
    if (!this.wantRun) return;
    try {
      const sock = tls.connect({ host: HOST, port: PORT, servername: HOST }, () => {
        try {
          const pass = this.oauth.toLowerCase().startsWith('oauth:')
            ? this.oauth
            : `oauth:${this.oauth}`;
          sock.write(`PASS ${pass}\r\n`);
          sock.write(`NICK ${this.nick}\r\n`);
          sock.write(`JOIN #${this.channel}\r\n`);
          this.setConnected(true);
        } catch (err) {
          console.warn('[twitch] handshake write failed', err);
        }
      });
      this.socket = sock;
      this.buf = '';
      sock.setEncoding('utf8');
      sock.on('data', (chunk: string) => this.onData(chunk));
      sock.on('error', (err) => {
        console.warn('[twitch] socket error', err);
      });
      sock.on('close', () => {
        this.socket = null;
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
    if (this.reconnectTimer) return;
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      if (this.wantRun) this.connect();
    }, RECONNECT_MS);
  }

  private onData(chunk: string): void {
    this.buf += chunk;
    const parts = this.buf.split('\n');
    this.buf = parts.pop() ?? '';
    for (const part of parts) {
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
    if (parsed.type !== 'command') return;

    const now = Date.now();
    const last = this.lastReplyAt.get(parsed.cmd) ?? 0;
    if (now - last < COOLDOWN_MS) return;
    this.lastReplyAt.set(parsed.cmd, now);

    if (parsed.cmd === 'deck') {
      const deck = this.getDeck();
      if (!deck) {
        this.privmsg('暂无卡组 / No deck');
      } else {
        const code = deck.code?.trim() || '';
        this.privmsg(code ? `${deck.name} | ${code}` : deck.name);
      }
      return;
    }

    const rec = this.getRecord();
    this.privmsg(`今日战绩 Today: ${rec.w}W-${rec.l}L`);
  }

  private privmsg(text: string): void {
    this.sendRaw(`PRIVMSG #${this.channel} :${text}`);
  }

  private sendRaw(line: string): void {
    try {
      this.socket?.write(`${line}\r\n`);
    } catch (err) {
      console.warn('[twitch] send failed', err);
    }
  }
}
