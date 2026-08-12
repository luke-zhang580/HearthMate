/**
 * OBS WebSocket v5 客户端（全局 WebSocket，无额外依赖）。
 *
 * 协议握手：Hello (op:0) → Identify (op:1) → Identified (op:2)
 * 请求：Request (op:6) StartRecord / StopRecord
 *
 * 认证（有密码时，v5 规范）：
 *   secret = base64(sha256(password + salt))
 *   authentication = base64(sha256(secret + challenge))
 * 其中 sha256 输出为原始二进制再 Base64；password/salt/challenge 按 UTF-8 字符串拼接。
 */
import { createHash } from 'node:crypto';

/** 按 obs-websocket v5 计算 Identify.authentication 字符串 */
export function obsAuthString(password: string, salt: string, challenge: string): string {
  const secret = createHash('sha256').update(password + salt, 'utf8').digest('base64');
  return createHash('sha256').update(secret + challenge, 'utf8').digest('base64');
}

export type ObsStatusListener = (connected: boolean) => void;

interface ObsHelloAuth {
  challenge?: string;
  salt?: string;
}

interface ObsMessage {
  op?: number;
  d?: {
    /** Hello 里为 {challenge,salt}；Identify 里为认证字符串 */
    authentication?: ObsHelloAuth | string;
    rpcVersion?: number;
    requestType?: string;
    requestId?: string;
    requestData?: Record<string, unknown>;
  };
}

export class ObsClient {
  private ws: WebSocket | null = null;
  private url = 'ws://127.0.0.1:4455';
  private password = '';
  private enabled = false;
  private intentionalClose = false;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private reconnectDelayMs = 10_000;
  private connected = false;
  private reqSeq = 0;
  onStatusChange: ObsStatusListener | null = null;

  get isConnected(): boolean {
    return this.connected;
  }

  /** 按设置启用/禁用；启用时连接，禁用时断开 */
  configure(opts: { enabled: boolean; url: string; password: string }): void {
    try {
      const nextUrl = (opts.url || 'ws://127.0.0.1:4455').trim() || 'ws://127.0.0.1:4455';
      const nextPass = opts.password ?? '';
      const nextEnabled = !!opts.enabled;
      const changed =
        nextEnabled !== this.enabled || nextUrl !== this.url || nextPass !== this.password;
      this.enabled = nextEnabled;
      this.url = nextUrl;
      this.password = nextPass;
      if (!this.enabled) {
        this.disconnect();
        return;
      }
      if (changed || !this.connected) this.connect();
    } catch (err) {
      console.warn('[obs] configure', err);
    }
  }

  startRecord(): void {
    void this.sendRequest('StartRecord');
  }

  stopRecord(): void {
    void this.sendRequest('StopRecord');
  }

  disconnect(): void {
    try {
      this.intentionalClose = true;
      this.clearReconnect();
      if (this.ws) {
        try {
          this.ws.close();
        } catch {
          /* ignore */
        }
      }
      this.ws = null;
      this.setConnected(false);
    } catch (err) {
      console.warn('[obs] disconnect', err);
    }
  }

  private connect(): void {
    try {
      this.intentionalClose = false;
      this.clearReconnect();
      if (this.ws) {
        try {
          this.ws.close();
        } catch {
          /* ignore */
        }
        this.ws = null;
      }
      const ws = new WebSocket(this.url);
      this.ws = ws;
      ws.addEventListener('open', () => {
        /* 等待 Hello */
      });
      ws.addEventListener('message', (ev) => {
        try {
          this.onMessage(String(ev.data ?? ''));
        } catch (err) {
          console.warn('[obs] message', err);
        }
      });
      ws.addEventListener('close', () => {
        this.setConnected(false);
        this.ws = null;
        if (!this.intentionalClose && this.enabled) this.scheduleReconnect();
      });
      ws.addEventListener('error', () => {
        console.warn('[obs] websocket error');
        try {
          ws.close();
        } catch {
          /* ignore */
        }
      });
    } catch (err) {
      console.warn('[obs] connect', err);
      this.setConnected(false);
      if (this.enabled) this.scheduleReconnect();
    }
  }

  private onMessage(raw: string): void {
    let msg: ObsMessage;
    try {
      msg = JSON.parse(raw) as ObsMessage;
    } catch {
      return;
    }
    const op = msg.op;
    // Hello → Identify
    if (op === 0) {
      const authInfo = msg.d?.authentication;
      const identify: ObsMessage = {
        op: 1,
        d: { rpcVersion: msg.d?.rpcVersion ?? 1 },
      };
      if (authInfo && typeof authInfo === 'object' && authInfo.salt && authInfo.challenge) {
        if (this.password) {
          identify.d!.authentication = obsAuthString(this.password, authInfo.salt, authInfo.challenge);
        } else {
          console.warn('[obs] server requires password but none configured');
        }
      }
      this.sendRaw(identify);
      return;
    }
    // Identified
    if (op === 2) {
      this.reconnectDelayMs = 10_000;
      this.setConnected(true);
      return;
    }
  }

  private async sendRequest(requestType: string): Promise<void> {
    try {
      if (!this.connected || !this.ws || this.ws.readyState !== WebSocket.OPEN) return;
      this.reqSeq += 1;
      this.sendRaw({
        op: 6,
        d: {
          requestType,
          requestId: `hm-${this.reqSeq}`,
        },
      });
    } catch (err) {
      console.warn('[obs] request', requestType, err);
    }
  }

  private sendRaw(msg: ObsMessage): void {
    try {
      if (!this.ws || this.ws.readyState !== WebSocket.OPEN) return;
      this.ws.send(JSON.stringify(msg));
    } catch (err) {
      console.warn('[obs] send', err);
    }
  }

  private setConnected(v: boolean): void {
    if (this.connected === v) return;
    this.connected = v;
    try {
      this.onStatusChange?.(v);
    } catch {
      /* ignore */
    }
  }

  private scheduleReconnect(): void {
    this.clearReconnect();
    const delay = this.reconnectDelayMs;
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      if (!this.enabled || this.intentionalClose) return;
      this.connect();
    }, delay);
    // 指数退避，上限 60s
    this.reconnectDelayMs = Math.min(60_000, Math.round(delay * 2));
  }

  private clearReconnect(): void {
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }
}
