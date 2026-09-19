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
import { hsProcessAllowsAction } from './hsPath';

/** 按 obs-websocket v5 计算 Identify.authentication 字符串 */
export function obsAuthString(password: string, salt: string, challenge: string): string {
  const secret = createHash('sha256')
    .update(password + salt, 'utf8')
    .digest('base64');
  return createHash('sha256')
    .update(secret + challenge, 'utf8')
    .digest('base64');
}

export type ObsStatusListener = (connected: boolean) => void;

export type ObsAuthError = 'auth-required' | 'auth-failed';

/**
 * obs-websocket v5 WebSocketCloseCode（官方 protocol.md）：
 * 4007 NotIdentified、4008 AlreadyIdentified、4009 AuthenticationFailed。
 * 4008/4009 按认证类熔断（错密码 / 未配认证被踢）；4007 同属握手失败，一并停重连。
 */
export const OBS_CLOSE_NOT_IDENTIFIED = 4007;
export const OBS_CLOSE_ALREADY_IDENTIFIED = 4008;
export const OBS_CLOSE_AUTHENTICATION_FAILED = 4009;

/** 状态页 / i18n：认证失败请检查密码 */
export const OBS_AUTH_FAILED_I18N = 'status.obsAuthFailed';

/** 认证类关闭码不可重连；1006 等异常断开仍可重连。 */
export function obsCloseIsFatalAuth(code: number | undefined): boolean {
  return (
    code === OBS_CLOSE_NOT_IDENTIFIED ||
    code === OBS_CLOSE_ALREADY_IDENTIFIED ||
    code === OBS_CLOSE_AUTHENTICATION_FAILED
  );
}

const RECONNECT_MIN_MS = 10_000;
const RECONNECT_MAX_MS = 60_000;
const REQUEST_TIMEOUT_MS = 5_000;
const SETTLE_TIMEOUT_MS = REQUEST_TIMEOUT_MS + 500;
/** 从发起连接到收到 Identified 的统一握手超时；超时后 teardown 并走重连退避 */
export const OBS_HANDSHAKE_TIMEOUT_MS = 15_000;

/** 给重连延迟加 ±15% 抖动，避免多客户端同时打满 */
export function applyReconnectJitter(delayMs: number, rand = Math.random()): number {
  const jittered = Math.round(delayMs * (0.85 + rand * 0.3));
  return Math.max(1, jittered);
}

/**
 * 是否为本机 obs-websocket 地址：仅 ws/wss + 127.0.0.0/8、localhost、::1。
 * 基于密码派生的鉴权材料不应发往远端，除非调用方显式 opt-in。
 */
export function isLoopbackObsUrl(raw: string): boolean {
  let u: URL;
  try {
    u = new URL(String(raw ?? ''));
  } catch {
    return false;
  }
  if (u.protocol !== 'ws:' && u.protocol !== 'wss:') return false;
  const host = u.hostname.toLowerCase();
  if (host === 'localhost' || host === '::1' || host === '[::1]') return true;
  const m = host.match(/^127\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  return !!m && m.slice(1).every((part) => Number(part) <= 255);
}

export type ObsRecordAction = 'start' | 'stopNow' | 'stopDelayed' | 'none';

/** 对局结束有结果时再等一会儿停录，给结算画面留时间 */
export const OBS_STOP_DELAY_MS = 3000;
/** 退出时先等 OBS 停录再真正 quit */
export const OBS_SETTLE_QUIT_MS = 5500;

/** Windows 上炉石进程必须在跑才允许录像；其它平台不拦 */
export function obsProcessAllowsRecording(platform: string, hsProcessRunning: boolean): boolean {
  return hsProcessAllowsAction(platform, hsProcessRunning);
}

/**
 * 设置 → ObsClient.configure 参数。allowRemote 已接通设置项 obsAllowRemote（A-18，默认 false）：
 * 未 opt-in 时非本机地址仍被拒连，并由 isRemoteBlocked → hs.obsRemoteBlocked 明确提示。
 * 参数保持可选，兼容只传三个 obs 字段的旧调用点与测试。
 */
export function obsClientConfigFromSettings(s: {
  obsEnabled?: boolean;
  obsUrl: string;
  obsPassword: string;
  obsAllowRemote?: boolean;
}): { enabled: boolean; url: string; password: string; allowRemote: boolean } {
  return {
    enabled: !!s.obsEnabled,
    url: s.obsUrl,
    password: s.obsPassword,
    allowRemote: s.obsAllowRemote === true,
  };
}

export function obsEffectiveInGame(opts: {
  trackerInGame: boolean;
  processAllowsRecording: boolean;
  awaitingFreshGameState: boolean;
}): boolean {
  return opts.trackerInGame && opts.processAllowsRecording && !opts.awaitingFreshGameState;
}

/** 炉石已退出后清掉「等新对局」闩，避免残留状态误触发开录 */
export function obsShouldClearAwaitingFresh(awaiting: boolean, trackerInGame: boolean): boolean {
  return awaiting && !trackerInGame;
}

export function obsRecordClientReady<T extends object>(
  enabled: boolean,
  client: T | null | undefined,
): client is T {
  return !!enabled && !!client;
}

export function obsClientConnected(connected: boolean | undefined): boolean {
  return !!connected;
}

/** buildState 挂点用：client 缺席（未启用/未创建）视为无他人录像 */
export function obsForeignRecordingFlag(foreign: boolean | undefined): boolean {
  return !!foreign;
}

export function obsRecordTransition(
  lastInGame: boolean,
  inGame: boolean,
  hasResult: boolean,
): ObsRecordAction {
  if (!lastInGame && inGame) return 'start';
  if (lastInGame && !inGame) return hasResult ? 'stopDelayed' : 'stopNow';
  return 'none';
}

export function obsRecordShouldStart(action: ObsRecordAction): boolean {
  return action === 'start';
}

export function obsRecordShouldStop(action: ObsRecordAction): boolean {
  return action === 'stopNow' || action === 'stopDelayed';
}

export function obsRecordShouldStopDelayed(action: ObsRecordAction): boolean {
  return action === 'stopDelayed';
}

export function obsHoldQuitShouldBlock<T extends object>(
  client: T | null | undefined,
  alreadySettled: boolean,
): client is T {
  return !!client && obsShouldHoldQuit(alreadySettled, true);
}

/** 退出时先等 OBS 停录；已 settle 过则不再 preventDefault */
export function obsShouldHoldQuit(alreadySettled: boolean, hasClient: boolean): boolean {
  return !alreadySettled && hasClient;
}

interface ObsHelloAuth {
  challenge?: string;
  salt?: string;
}

/**
 * Identify 的事件订阅掩码（M11）。
 *
 * 不设这个字段时 obs-websocket v5 按默认订阅推送 General/Config/Scenes/Inputs/
 * Transitions/Filters/Outputs/SceneItems/MediaInputs/Vendors/Ui 全部事件，而本应用
 * 一条都不处理——每次场景切换、每个输入音量变化都要过一次 JSON.parse 再丢掉。
 * 本应用只靠请求-响应对账录制状态，不消费任何事件，所以订阅 0。
 */
export const OBS_EVENT_SUBSCRIPTIONS = 0;

interface ObsMessage {
  op?: number;
  d?: {
    /** Hello 里为 {challenge,salt}；Identify 里为认证字符串 */
    authentication?: ObsHelloAuth | string;
    rpcVersion?: number;
    /** Identify：事件订阅掩码（0 = 一条事件都不要，M11） */
    eventSubscriptions?: number;
    requestType?: string;
    requestId?: string;
    requestData?: Record<string, unknown>;
    requestStatus?: { result?: boolean; code?: number; comment?: string };
    responseData?: Record<string, unknown>;
  };
}

interface ObsRequestResult {
  ok: boolean;
  received: boolean;
  data?: Record<string, unknown>;
}

export class ObsClient {
  private ws: WebSocket | null = null;
  private url = 'ws://127.0.0.1:4455';
  private password = '';
  private enabled = false;
  /** 允许连接非本机地址（默认 false：仅 127.0.0.1/localhost/::1） */
  private allowRemote = false;
  /** 已配置非本机地址且未 opt-in 而被拒连（A-18）：状态页据此提示，而非只在控制台 warn */
  private remoteBlocked = false;
  private intentionalClose = false;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private reconnectDelayMs = RECONNECT_MIN_MS;
  private connected = false;
  /** 认证失败熔断：设置变更 / configure 前必须清掉才能再连 */
  private authError: ObsAuthError | undefined;
  /**
   * OBS 端存在录像但非本端启动（P3-28）：所有权对账有意不认领也不打断他人录像，
   * 但用户此时可能误以为本应用在录——置位后随 onStatusChange 广播链路透出提示。
   */
  private foreignRecording = false;
  private reqSeq = 0;
  private desiredRecording = false;
  /** 外部 start/stop 意图版本；内部端点迁移不得覆盖更新的用户/对局意图。 */
  private recordingIntentGeneration = 0;
  /** 退出/禁用收尾期间拒绝新的 StartRecord，直到显式重新启用。 */
  private recordingIntentBlocked = false;
  /** 本应用启动的同一 OBS 端点录像；瞬时断线重连后仍保留所有权。 */
  private recordingOwned = false;
  /** StartRecord 已发出但响应可能随断线丢失；重连后据实际状态收敛所有权。 */
  private recordingStarting = false;
  /** inactive + Stop 已明确返回失败的次数；有界收敛，避免永久误认 ownership。 */
  private recordingStartingStopAttempts = 0;
  private recordingEndpoint = '';
  /** 正在把应用拥有的录像从旧端点迁走；期间只记录新 start 意图，不在旧端点执行。 */
  private endpointMigration = false;
  private pendingRequests = new Map<
    string,
    {
      resolve: (value: ObsRequestResult) => void;
      timer: ReturnType<typeof setTimeout>;
    }
  >();
  private reconcilePromise: Promise<void> | null = null;
  private reconcileRequested = false;
  private recordingReconcileTimer: ReturnType<typeof setTimeout> | null = null;
  private configureChain: Promise<void> = Promise.resolve();
  private configureGeneration = 0;
  private deferredConfigureTimer: ReturnType<typeof setTimeout> | null = null;
  private handshakeTimer: ReturnType<typeof setTimeout> | null = null;
  /** 测试可缩短；生产保持 OBS_HANDSHAKE_TIMEOUT_MS */
  private handshakeTimeoutMs = OBS_HANDSHAKE_TIMEOUT_MS;
  private webSocketFn = (url: string): WebSocket => new WebSocket(url);
  onStatusChange: ObsStatusListener | null = null;

  get isConnected(): boolean {
    return this.connected;
  }

  get isForeignRecording(): boolean {
    return this.foreignRecording;
  }

  get authErrorReason(): ObsAuthError | undefined {
    return this.authError;
  }

  get authErrorI18nKey(): string | undefined {
    return this.authError ? OBS_AUTH_FAILED_I18N : undefined;
  }

  get isRemoteBlocked(): boolean {
    return this.remoteBlocked;
  }

  /**
   * 按设置启用/禁用；启用时连接，禁用时断开。
   * url 默认仅允许本机（127.0.0.0/8、localhost、::1）；连接局域网 OBS 需显式
   * 传 allowRemote: true（opt-in），否则拒连以免密码派生鉴权材料发往远端。
   */
  configure(opts: {
    enabled: boolean;
    url: string;
    password: string;
    allowRemote?: boolean;
  }): void {
    if (this.deferredConfigureTimer) {
      clearTimeout(this.deferredConfigureTimer);
      this.deferredConfigureTimer = null;
    }
    const normalized = {
      enabled: !!opts.enabled,
      url: (opts.url || 'ws://127.0.0.1:4455').trim() || 'ws://127.0.0.1:4455',
      password: opts.password ?? '',
      allowRemote: !!opts.allowRemote,
    };
    const generation = ++this.configureGeneration;
    this.configureChain = this.configureChain
      .then(() =>
        generation === this.configureGeneration
          ? this.applyConfiguration(normalized, generation)
          : undefined,
      )
      .catch((err) => console.warn('[obs] configure', err));
  }

  private async applyConfiguration(
    opts: {
      enabled: boolean;
      url: string;
      password: string;
      allowRemote: boolean;
    },
    generation = this.configureGeneration,
  ): Promise<void> {
    const endpointChanged = opts.url !== this.url;
    const changed =
      opts.enabled !== this.enabled ||
      endpointChanged ||
      opts.password !== this.password ||
      opts.allowRemote !== this.allowRemote;

    this.clearAuthError();
    const wasRemoteBlocked = this.remoteBlocked;
    this.remoteBlocked = false;
    if (!opts.enabled) {
      if (wasRemoteBlocked) this.onStatusChange?.(this.connected);
      await this.settleAndDisconnectNow();
      if (generation !== this.configureGeneration) return;
      this.enabled = false;
      this.url = opts.url;
      this.password = opts.password;
      this.allowRemote = opts.allowRemote;
      return;
    }
    this.recordingIntentBlocked = false;
    if (!endpointChanged) this.endpointMigration = false;

    if (endpointChanged && (this.recordingOwned || this.recordingStarting)) {
      this.endpointMigration = true;
      const resumeDesired = this.desiredRecording;
      const resumeIntentGeneration = this.recordingIntentGeneration;
      this.desiredRecording = false;
      await this.reconcileRecording();
      if (resumeIntentGeneration === this.recordingIntentGeneration) {
        this.desiredRecording = resumeDesired;
      }
      if (generation !== this.configureGeneration) {
        return;
      }
      if (this.recordingOwned || this.recordingStarting) {
        console.warn('[obs] endpoint change deferred until owned recording stops');
        this.deferConfiguration(opts, generation);
        return;
      }
    }

    if (endpointChanged) {
      const resumeDesired = this.desiredRecording;
      this.disconnectNow();
      this.desiredRecording = resumeDesired;
    }
    this.enabled = true;
    this.url = opts.url;
    this.password = opts.password;
    this.allowRemote = opts.allowRemote;
    if (!this.allowRemote && !isLoopbackObsUrl(opts.url)) {
      console.warn('[obs] non-loopback url blocked (pass allowRemote to opt in):', opts.url);
      this.remoteBlocked = true;
      this.disconnectNow();
      this.endpointMigration = false;
      this.onStatusChange?.(this.connected);
      return;
    }
    if (wasRemoteBlocked) this.onStatusChange?.(this.connected);
    this.endpointMigration = false;
    if (changed || !this.connected) this.connect();
  }

  private deferConfiguration(
    opts: { enabled: boolean; url: string; password: string; allowRemote: boolean },
    expectedGeneration: number,
    delayMs = RECONNECT_MIN_MS,
  ): void {
    if (this.deferredConfigureTimer) clearTimeout(this.deferredConfigureTimer);
    this.deferredConfigureTimer = setTimeout(
      () => {
        this.deferredConfigureTimer = null;
        if (expectedGeneration !== this.configureGeneration) return;
        this.configure(opts);
      },
      Math.max(1, delayMs),
    );
    this.deferredConfigureTimer.unref?.();
  }

  startRecord(): void {
    if (this.recordingIntentBlocked) return;
    this.recordingIntentGeneration++;
    this.desiredRecording = true;
    if (this.endpointMigration) return;
    void this.reconcileRecording();
  }

  stopRecord(): void {
    this.recordingIntentGeneration++;
    this.desiredRecording = false;
    void this.reconcileRecording();
  }

  disconnect(): void {
    this.configureGeneration++;
    this.recordingIntentGeneration++;
    this.recordingIntentBlocked = true;
    this.disconnectNow();
  }

  private disconnectNow(): void {
    try {
      this.intentionalClose = true;
      this.clearReconnect();
      this.reconnectDelayMs = RECONNECT_MIN_MS;
      this.desiredRecording = false;
      this.recordingOwned = false;
      this.recordingStarting = false;
      this.recordingStartingStopAttempts = 0;
      this.recordingEndpoint = '';
      if (this.recordingReconcileTimer) {
        clearTimeout(this.recordingReconcileTimer);
        this.recordingReconcileTimer = null;
      }
      if (this.deferredConfigureTimer) {
        clearTimeout(this.deferredConfigureTimer);
        this.deferredConfigureTimer = null;
      }
      this.teardownSocket();
      this.setConnected(false);
      this.rejectPendingRequests();
    } catch (err) {
      console.warn('[obs] disconnect', err);
    }
  }

  /** 退出/禁用：先停止本连接上由本应用启动的录像，再断线；超时后强制收尾。 */
  async settleAndDisconnect(timeoutMs = SETTLE_TIMEOUT_MS): Promise<void> {
    this.configureGeneration++;
    await this.settleAndDisconnectNow(timeoutMs);
  }

  private async settleAndDisconnectNow(timeoutMs = SETTLE_TIMEOUT_MS): Promise<void> {
    this.recordingIntentGeneration++;
    this.recordingIntentBlocked = true;
    this.desiredRecording = false;
    // reconcile 可能正阻塞在 StartRecord 的 5s 响应等待中；直接排入 StopRecord，
    // 让 OBS 按同一 WebSocket 的消息顺序在 Start 之后执行 Stop，而不是等超时后才发送。
    const orderedStop =
      this.connected && (this.recordingStarting || this.recordingOwned)
        ? this.sendRequest('StopRecord').then((stopped) => {
            if (!stopped.ok) return;
            this.recordingOwned = false;
            this.recordingStarting = false;
            this.recordingStartingStopAttempts = 0;
            this.recordingEndpoint = '';
          })
        : Promise.resolve();
    const settle = this.reconcileRecording();
    await Promise.race([
      Promise.allSettled([orderedStop, settle]).then(() => undefined),
      new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, Math.max(1, timeoutMs));
        timer.unref?.();
      }),
    ]);
    this.disconnectNow();
  }

  private clearHandshakeTimer(): void {
    if (this.handshakeTimer) {
      clearTimeout(this.handshakeTimer);
      this.handshakeTimer = null;
    }
  }

  /** 关掉当前 socket；close 回调用身份校验，避免误清新连接 */
  private teardownSocket(): void {
    this.clearHandshakeTimer();
    const ws = this.ws;
    this.ws = null;
    if (!ws) return;
    try {
      ws.close();
    } catch {
      /* ignore */
    }
  }

  private connect(): void {
    try {
      // 双保险：重连路径也不得放行非本机地址
      if (!this.allowRemote && !isLoopbackObsUrl(this.url)) {
        console.warn('[obs] non-loopback url blocked (pass allowRemote to opt in):', this.url);
        this.setConnected(false);
        return;
      }
      this.intentionalClose = false;
      this.clearReconnect();
      this.teardownSocket();
      const ws = this.webSocketFn(this.url);
      this.ws = ws;
      this.armHandshakeTimer(ws);
      ws.addEventListener('open', () => {
        /* 等待 Hello；整体握手由 armHandshakeTimer 罩住 */
      });
      ws.addEventListener('message', (ev) => {
        if (this.ws !== ws) return;
        try {
          this.onMessage(String(ev.data ?? ''));
        } catch (err) {
          console.warn('[obs] message', err);
        }
      });
      ws.addEventListener('close', (event) => {
        // 旧 socket 的延迟 close 不得清掉后建的新连接
        if (this.ws !== ws) return;
        this.clearHandshakeTimer();
        this.setConnected(false);
        this.rejectPendingRequests();
        this.ws = null;
        if (this.intentionalClose || !this.enabled) return;
        const code = typeof event.code === 'number' ? event.code : undefined;
        if (obsCloseIsFatalAuth(code)) {
          // 错密码 / 缺认证被踢：无限重连只会 10/20/40/60s 循环打服务端
          this.setAuthError('auth-failed');
          return;
        }
        this.scheduleReconnect();
      });
      ws.addEventListener('error', () => {
        if (this.ws !== ws) return;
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
        d: { rpcVersion: msg.d?.rpcVersion ?? 1, eventSubscriptions: OBS_EVENT_SUBSCRIPTIONS },
      };
      if (authInfo && typeof authInfo === 'object' && authInfo.salt && authInfo.challenge) {
        if (this.password) {
          identify.d!.authentication = obsAuthString(
            this.password,
            authInfo.salt,
            authInfo.challenge,
          );
        } else {
          // 无密码硬发 Identify 会被 4009 踢后按普通断网重连；直接熔断让用户去填密码
          this.setAuthError('auth-required');
          this.intentionalClose = true;
          this.clearReconnect();
          this.teardownSocket();
          return;
        }
      }
      this.sendRaw(identify);
      return;
    }
    // Identified
    if (op === 2) {
      this.clearHandshakeTimer();
      this.reconnectDelayMs = RECONNECT_MIN_MS;
      this.setConnected(true);
      void this.reconcileRecording();
      return;
    }
    // RequestResponse
    if (op === 7) {
      const id = msg.d?.requestId;
      if (!id) return;
      const pending = this.pendingRequests.get(id);
      if (!pending) return;
      this.pendingRequests.delete(id);
      clearTimeout(pending.timer);
      pending.resolve({
        ok: msg.d?.requestStatus?.result === true,
        received: true,
        data: msg.d?.responseData,
      });
      return;
    }
  }

  private async reconcileRecording(): Promise<void> {
    this.reconcileRequested = true;
    if (this.reconcilePromise) return this.reconcilePromise;
    this.reconcilePromise = (async () => {
      do {
        this.reconcileRequested = false;
        await this.reconcileRecordingOnce();
      } while (this.reconcileRequested);
    })().finally(() => {
      this.reconcilePromise = null;
    });
    return this.reconcilePromise;
  }

  private scheduleRecordingReconcile(delayMs = 500): void {
    if (this.recordingReconcileTimer) return;
    this.recordingReconcileTimer = setTimeout(() => {
      this.recordingReconcileTimer = null;
      void this.reconcileRecording();
    }, delayMs);
    this.recordingReconcileTimer.unref?.();
  }

  private async reconcileRecordingOnce(): Promise<void> {
    if (!this.connected) return;
    const endpoint = this.url;
    const status = await this.sendRequest('GetRecordStatus');
    if (!this.connected || endpoint !== this.url) return;
    if (!status.ok) {
      if (this.desiredRecording || this.recordingOwned || this.recordingStarting) {
        this.scheduleRecordingReconcile(1000);
      }
      return;
    }
    const active = status.data?.outputActive === true;
    if (this.desiredRecording) {
      if (active) {
        if (this.recordingStarting && this.recordingEndpoint === this.url) {
          this.recordingOwned = true;
          this.recordingStarting = false;
          this.recordingStartingStopAttempts = 0;
        }
        // 想录但正在跑的录像不是本端启动的：维持不认领/不打断，仅置位提示（P3-28）
        this.setForeignRecording(!this.recordingOwned);
        return;
      }
      this.setForeignRecording(false);
      this.recordingStarting = false;
      this.recordingEndpoint = this.url;
      this.recordingStarting = true;
      this.recordingStartingStopAttempts = 0;
      const started = await this.sendRequest('StartRecord');
      if (!this.connected || endpoint !== this.url) return;
      if (started.ok) {
        this.recordingOwned = true;
        this.recordingStarting = false;
        this.recordingStartingStopAttempts = 0;
      } else if (started.received) {
        this.recordingStarting = false;
        this.recordingStartingStopAttempts = 0;
        this.recordingEndpoint = '';
      } else {
        this.scheduleRecordingReconcile(1000);
      }
      return;
    }
    // 本端已不求录：他人录像与提示无关，撤销
    this.setForeignRecording(false);
    if (
      (active && this.recordingOwned) ||
      (this.recordingStarting && this.recordingEndpoint === this.url)
    ) {
      // StartRecord 仍在途时也发送有序的 StopRecord，避免状态查询暂未 active 就遗弃录像。
      const stopped = await this.sendRequest('StopRecord');
      if (!this.connected || endpoint !== this.url) return;
      if (stopped.ok) {
        this.recordingOwned = false;
        this.recordingStarting = false;
        this.recordingStartingStopAttempts = 0;
        this.recordingEndpoint = '';
      } else if (this.recordingStarting || this.recordingOwned) {
        if (!active && this.recordingStarting && stopped.received && !this.recordingOwned) {
          this.recordingStartingStopAttempts++;
          if (this.recordingStartingStopAttempts >= 3) {
            this.recordingStarting = false;
            this.recordingStartingStopAttempts = 0;
            this.recordingEndpoint = '';
            return;
          }
        }
        this.scheduleRecordingReconcile(1000);
      }
    } else if (!active) {
      this.recordingOwned = false;
      this.recordingStarting = false;
      this.recordingStartingStopAttempts = 0;
      this.recordingEndpoint = '';
    }
  }

  private async sendRequest(requestType: string): Promise<ObsRequestResult> {
    try {
      if (!this.connected || !this.ws || this.ws.readyState !== WebSocket.OPEN) {
        return { ok: false, received: false };
      }
      this.reqSeq += 1;
      const requestId = `hm-${this.reqSeq}`;
      const response = new Promise<ObsRequestResult>((resolve) => {
        const timer = setTimeout(() => {
          this.pendingRequests.delete(requestId);
          resolve({ ok: false, received: false });
        }, REQUEST_TIMEOUT_MS);
        timer.unref?.();
        this.pendingRequests.set(requestId, { resolve, timer });
      });
      this.sendRaw({
        op: 6,
        d: {
          requestType,
          requestId,
        },
      });
      return await response;
    } catch (err) {
      console.warn('[obs] request', requestType, err);
      return { ok: false, received: false };
    }
  }

  private rejectPendingRequests(): void {
    for (const pending of this.pendingRequests.values()) {
      clearTimeout(pending.timer);
      pending.resolve({ ok: false, received: false });
    }
    this.pendingRequests.clear();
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
    // 断线后无法观察对端录像状态：不保留可能过时的他人录像提示（直接赋值，通知随本次一并发出）
    if (!v) this.foreignRecording = false;
    this.notifyStatus();
  }

  private notifyStatus(): void {
    try {
      this.onStatusChange?.(this.connected);
    } catch {
      /* ignore */
    }
  }

  private armHandshakeTimer(ws: WebSocket): void {
    this.clearHandshakeTimer();
    this.handshakeTimer = setTimeout(() => {
      this.handshakeTimer = null;
      // 熔断优先：不得因超时清掉 authError 或抢着重连
      if (this.ws !== ws || this.connected || this.authError || this.intentionalClose) return;
      console.warn('[obs] handshake timeout');
      this.teardownSocket();
      this.setConnected(false);
      if (this.enabled && !this.authError) this.scheduleReconnect();
    }, this.handshakeTimeoutMs);
    this.handshakeTimer.unref?.();
  }

  private setAuthError(reason: ObsAuthError): void {
    this.clearHandshakeTimer();
    this.authError = reason;
    this.notifyStatus();
  }

  private clearAuthError(): void {
    this.authError = undefined;
  }

  /** 他人录像提示位；变化时复用 onStatusChange 广播链路（与连接状态同链） */
  private setForeignRecording(v: boolean): void {
    if (this.foreignRecording === v) return;
    this.foreignRecording = v;
    try {
      this.onStatusChange?.(this.connected);
    } catch {
      /* ignore */
    }
  }

  private scheduleReconnect(): void {
    this.clearReconnect();
    const delay = applyReconnectJitter(this.reconnectDelayMs);
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      if (!this.enabled || this.intentionalClose) return;
      this.connect();
    }, delay);
    this.reconnectTimer.unref?.();
    // 指数退避，上限 60s（抖动只作用于本次等待，不抬高上限）
    this.reconnectDelayMs = Math.min(RECONNECT_MAX_MS, Math.round(this.reconnectDelayMs * 2));
  }

  private clearReconnect(): void {
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }
}
