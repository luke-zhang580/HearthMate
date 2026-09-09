import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import {
  applyReconnectJitter,
  isLoopbackObsUrl,
  OBS_SETTLE_QUIT_MS,
  OBS_STOP_DELAY_MS,
  ObsClient,
  obsAuthString,
  obsEffectiveInGame,
  obsForeignRecordingFlag,
  obsProcessAllowsRecording,
  obsClientConfigFromSettings,
  obsRecordTransition,
  obsRecordShouldStart,
  obsRecordShouldStop,
  obsRecordShouldStopDelayed,
  obsHoldQuitShouldBlock,
  obsShouldClearAwaitingFresh,
  obsRecordClientReady,
  obsClientConnected,
  obsShouldHoldQuit,
  obsCloseIsFatalAuth,
  OBS_CLOSE_ALREADY_IDENTIFIED,
  OBS_CLOSE_AUTHENTICATION_FAILED,
  OBS_AUTH_FAILED_I18N,
  OBS_HANDSHAKE_TIMEOUT_MS,
} from '../obs';

/** 用 node:crypto 独立计算期望值（与实现对照） */
function expectedAuth(password: string, salt: string, challenge: string): string {
  const secret = createHash('sha256')
    .update(password + salt, 'utf8')
    .digest('base64');
  return createHash('sha256')
    .update(secret + challenge, 'utf8')
    .digest('base64');
}

test('obsAuthString: 简单向量（写死期望值）', () => {
  // password=test, salt=salt, challenge=challenge — 由 node:crypto 预计算
  assert.equal(
    obsAuthString('test', 'salt', 'challenge'),
    'e8+6Scly80/OsQGEYK6+RY6JrukPbvA3qve+QIjpdno=',
  );
  assert.equal(
    obsAuthString('test', 'salt', 'challenge'),
    expectedAuth('test', 'salt', 'challenge'),
  );
});

test('obsAuthString: 协议文档示例盐/挑战（写死期望值）', () => {
  const password = 'supersecretpassword';
  const salt = 'lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=';
  const challenge = '+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=';
  assert.equal(
    obsAuthString(password, salt, challenge),
    '1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4=',
  );
  assert.equal(obsAuthString(password, salt, challenge), expectedAuth(password, salt, challenge));
});

test('obsAuthString: 空密码仍按规范哈希（写死期望值）', () => {
  // password='', salt=s, challenge=c — 由 node:crypto 预计算
  assert.equal(obsAuthString('', 's', 'c'), 'kmEaZ9AUg7cRF07bRxvHT8JbwCU8B7877A/FP6woVNY=');
  assert.equal(obsAuthString('', 's', 'c'), expectedAuth('', 's', 'c'));
});

test('applyReconnectJitter: 在 ±15% 范围内', () => {
  assert.equal(applyReconnectJitter(10_000, 0), 8500);
  assert.equal(applyReconnectJitter(10_000, 1), 11500);
  assert.equal(applyReconnectJitter(10_000, 0.5), 10000);
});

test('ObsClient: disable/disconnect 可重复调用且不抛', async () => {
  const c = new ObsClient();
  c.configure({ enabled: true, url: 'ws://127.0.0.1:1', password: '' });
  c.configure({ enabled: false, url: 'ws://127.0.0.1:1', password: '' });
  c.disconnect();
  c.disconnect();
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(c.isConnected, false);
});

test('ObsClient: 瞬时重连后仍停止由本应用启动且仍在录制的任务', async () => {
  const client = new ObsClient();
  const raw = client as unknown as {
    connected: boolean;
    desiredRecording: boolean;
    recordingOwned: boolean;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    reconcileRecordingOnce: () => Promise<void>;
  };
  raw.connected = true;
  raw.desiredRecording = false;
  raw.recordingOwned = true;
  const calls: string[] = [];
  raw.sendRequest = async (type) => {
    calls.push(type);
    return type === 'GetRecordStatus'
      ? { ok: true, received: true, data: { outputActive: true } }
      : { ok: true, received: true };
  };
  await raw.reconcileRecordingOnce();
  assert.deepEqual(calls, ['GetRecordStatus', 'StopRecord']);
  assert.equal(raw.recordingOwned, false);
});

test('ObsClient: 切换端点前停止旧端点拥有的录像', async () => {
  const client = new ObsClient();
  const raw = client as unknown as {
    connected: boolean;
    enabled: boolean;
    url: string;
    desiredRecording: boolean;
    recordingOwned: boolean;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    connect: () => void;
    applyConfiguration: (opts: {
      enabled: boolean;
      url: string;
      password: string;
      allowRemote: boolean;
    }) => Promise<void>;
  };
  raw.connected = true;
  raw.enabled = true;
  raw.url = 'ws://127.0.0.1:4455';
  raw.desiredRecording = true;
  raw.recordingOwned = true;
  const calls: string[] = [];
  raw.sendRequest = async (type) => {
    calls.push(type);
    return type === 'GetRecordStatus'
      ? { ok: true, received: true, data: { outputActive: true } }
      : { ok: true, received: true };
  };
  raw.connect = () => {};
  await raw.applyConfiguration({
    enabled: true,
    url: 'ws://127.0.0.1:4456',
    password: '',
    allowRemote: false,
  });
  assert.deepEqual(calls, ['GetRecordStatus', 'StopRecord']);
  assert.equal(raw.url, 'ws://127.0.0.1:4456');
  assert.equal(raw.desiredRecording, true);
  assert.equal(raw.recordingOwned, false);
});

test('ObsClient: StartRecord 响应丢失后按重连实际状态认领录像', async () => {
  const client = new ObsClient();
  const raw = client as unknown as {
    connected: boolean;
    url: string;
    desiredRecording: boolean;
    recordingOwned: boolean;
    recordingStarting: boolean;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    reconcileRecordingOnce: () => Promise<void>;
  };
  raw.connected = true;
  raw.url = 'ws://127.0.0.1:4455';
  raw.desiredRecording = true;
  let active = false;
  raw.sendRequest = async (type) => {
    if (type === 'GetRecordStatus') {
      return { ok: true, received: true, data: { outputActive: active } };
    }
    active = true;
    return { ok: false, received: false };
  };
  await raw.reconcileRecordingOnce();
  assert.equal(raw.recordingStarting, true);
  assert.equal(raw.recordingOwned, false);
  await raw.reconcileRecordingOnce();
  assert.equal(raw.recordingStarting, false);
  assert.equal(raw.recordingOwned, true);
});

test('ObsClient: StartRecord 仍在途且状态未 active 时先发 Stop 并保留所有权线索', async () => {
  const client = new ObsClient();
  const raw = client as unknown as {
    connected: boolean;
    url: string;
    desiredRecording: boolean;
    recordingOwned: boolean;
    recordingStarting: boolean;
    recordingEndpoint: string;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    reconcileRecordingOnce: () => Promise<void>;
  };
  raw.connected = true;
  raw.url = 'ws://127.0.0.1:4455';
  raw.desiredRecording = false;
  raw.recordingStarting = true;
  raw.recordingEndpoint = raw.url;
  let active = false;
  let stopSucceeds = false;
  const calls: string[] = [];
  raw.sendRequest = async (type) => {
    calls.push(type);
    if (type === 'GetRecordStatus') {
      return { ok: true, received: true, data: { outputActive: active } };
    }
    return { ok: stopSucceeds, received: true };
  };

  await raw.reconcileRecordingOnce();
  assert.deepEqual(calls, ['GetRecordStatus', 'StopRecord']);
  assert.equal(raw.recordingStarting, true, 'Stop 尚未确认时不得遗弃 in-flight Start');

  active = true;
  stopSucceeds = true;
  await raw.reconcileRecordingOnce();
  assert.equal(raw.recordingStarting, false);
  assert.equal(raw.recordingOwned, false);
  assert.equal(raw.recordingEndpoint, '');
  client.disconnect();
});

test('ObsClient: settle 超时前已把 StopRecord 排在 in-flight StartRecord 之后', async () => {
  const client = new ObsClient();
  let resolveStart!: (value: { ok: boolean; received: boolean }) => void;
  const delayedStart = new Promise<{ ok: boolean; received: boolean }>((resolve) => {
    resolveStart = resolve;
  });
  const raw = client as unknown as {
    connected: boolean;
    url: string;
    desiredRecording: boolean;
    recordingOwned: boolean;
    recordingStarting: boolean;
    recordingEndpoint: string;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    reconcileRecording: () => Promise<void>;
    settleAndDisconnectNow: (timeoutMs: number) => Promise<void>;
  };
  raw.connected = true;
  raw.url = 'ws://127.0.0.1:4455';
  raw.desiredRecording = true;
  const calls: string[] = [];
  raw.sendRequest = async (type) => {
    calls.push(type);
    if (type === 'GetRecordStatus') {
      return { ok: true, received: true, data: { outputActive: false } };
    }
    if (type === 'StartRecord') return delayedStart;
    return { ok: true, received: true };
  };

  const starting = raw.reconcileRecording();
  await new Promise<void>((resolve) => setImmediate(resolve));
  assert.deepEqual(calls, ['GetRecordStatus', 'StartRecord']);
  const settle = raw.settleAndDisconnectNow(5);
  const keepAlive = setTimeout(() => undefined, 50);
  await settle;
  clearTimeout(keepAlive);
  assert.ok(calls.includes('StopRecord'), '断线前必须已实际发送 StopRecord');
  assert.equal(raw.connected, false);

  resolveStart({ ok: true, received: true });
  await starting;
  assert.equal(raw.recordingOwned, false, '断线后的迟到 Start 响应不得重新认领录像');
  assert.equal(raw.recordingStarting, false);
});

test('ObsClient: 新配置会取消旧端点的延迟重试', async () => {
  const client = new ObsClient();
  const raw = client as unknown as {
    configureGeneration: number;
    deferConfiguration: (
      opts: { enabled: boolean; url: string; password: string; allowRemote: boolean },
      generation: number,
      delayMs: number,
    ) => void;
    applyConfiguration: (
      opts: {
        enabled: boolean;
        url: string;
        password: string;
        allowRemote: boolean;
      },
      generation?: number,
    ) => Promise<void>;
  };
  raw.configureGeneration = 1;
  const applied: string[] = [];
  raw.applyConfiguration = async (opts) => {
    applied.push(opts.url);
  };
  raw.deferConfiguration(
    {
      enabled: true,
      url: 'ws://127.0.0.1:4456',
      password: '',
      allowRemote: false,
    },
    1,
    5,
  );
  client.configure({
    enabled: true,
    url: 'ws://127.0.0.1:4457',
    password: '',
  });
  await new Promise((resolve) => setTimeout(resolve, 15));
  assert.deepEqual(applied, ['ws://127.0.0.1:4457']);
  client.disconnect();
});

test('ObsClient: GetRecordStatus 超时时仍为自有/目标录像安排重试', async () => {
  const client = new ObsClient();
  const raw = client as unknown as {
    connected: boolean;
    desiredRecording: boolean;
    recordingOwned: boolean;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    scheduleRecordingReconcile: (delayMs?: number) => void;
    reconcileRecordingOnce: () => Promise<void>;
  };
  raw.connected = true;
  raw.desiredRecording = false;
  raw.recordingOwned = true;
  raw.sendRequest = async () => ({ ok: false, received: false });
  const retries: number[] = [];
  raw.scheduleRecordingReconcile = (delayMs) => {
    retries.push(delayMs ?? 500);
  };
  await raw.reconcileRecordingOnce();
  assert.deepEqual(retries, [1000]);
  client.disconnect();
});

test('ObsClient: settle 不停止非自有录像且冻结期间拒绝迟发 Start', async () => {
  const client = new ObsClient();
  let resolveStatus!: (value: {
    ok: boolean;
    received: boolean;
    data?: Record<string, unknown>;
  }) => void;
  const delayedStatus = new Promise<{
    ok: boolean;
    received: boolean;
    data?: Record<string, unknown>;
  }>((resolve) => {
    resolveStatus = resolve;
  });
  const raw = client as unknown as {
    connected: boolean;
    desiredRecording: boolean;
    recordingOwned: boolean;
    recordingStarting: boolean;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    reconcileRecording: () => Promise<void>;
    settleAndDisconnectNow: (timeoutMs: number) => Promise<void>;
  };
  raw.connected = true;
  raw.desiredRecording = false;
  raw.recordingOwned = false;
  raw.recordingStarting = false;
  const calls: string[] = [];
  raw.sendRequest = async (type) => {
    calls.push(type);
    return type === 'GetRecordStatus' ? delayedStatus : { ok: true, received: true };
  };

  void raw.reconcileRecording();
  await new Promise<void>((resolve) => setImmediate(resolve));
  const settle = raw.settleAndDisconnectNow(50);
  client.startRecord();
  resolveStatus({ ok: true, received: true, data: { outputActive: true } });
  await settle;
  assert.ok(calls.length >= 1 && calls.every((type) => type === 'GetRecordStatus'));
  assert.equal(raw.desiredRecording, false);
  assert.equal(raw.recordingOwned, false);
});

test('ObsClient: 端点切换等待 Stop 时不覆盖较新的停止意图', async () => {
  const client = new ObsClient();
  let resolveStop!: (value: { ok: boolean; received: boolean }) => void;
  const delayedStop = new Promise<{ ok: boolean; received: boolean }>((resolve) => {
    resolveStop = resolve;
  });
  let active = true;
  const raw = client as unknown as {
    connected: boolean;
    enabled: boolean;
    url: string;
    desiredRecording: boolean;
    recordingOwned: boolean;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    connect: () => void;
    applyConfiguration: (opts: {
      enabled: boolean;
      url: string;
      password: string;
      allowRemote: boolean;
    }) => Promise<void>;
  };
  raw.connected = true;
  raw.enabled = true;
  raw.url = 'ws://127.0.0.1:4455';
  raw.desiredRecording = true;
  raw.recordingOwned = true;
  const calls: string[] = [];
  raw.sendRequest = async (type) => {
    calls.push(type);
    if (type === 'GetRecordStatus') {
      return { ok: true, received: true, data: { outputActive: active } };
    }
    if (type === 'StopRecord') {
      const result = await delayedStop;
      active = false;
      return result;
    }
    return { ok: true, received: true };
  };
  raw.connect = () => {};

  const switching = raw.applyConfiguration({
    enabled: true,
    url: 'ws://127.0.0.1:4456',
    password: '',
    allowRemote: false,
  });
  await new Promise<void>((resolve) => setImmediate(resolve));
  client.stopRecord();
  resolveStop({ ok: true, received: true });
  await switching;
  assert.ok(calls.includes('StopRecord'));
  assert.equal(raw.desiredRecording, false);
  assert.equal(raw.url, 'ws://127.0.0.1:4456');
  client.disconnect();
});

test('ObsClient: 端点迁移期间的新 Start 只保留意图，不在旧端点重新开录', async () => {
  const client = new ObsClient();
  let resolveStop!: (value: { ok: boolean; received: boolean }) => void;
  const delayedStop = new Promise<{ ok: boolean; received: boolean }>((resolve) => {
    resolveStop = resolve;
  });
  let active = true;
  const raw = client as unknown as {
    connected: boolean;
    enabled: boolean;
    url: string;
    desiredRecording: boolean;
    recordingOwned: boolean;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    connect: () => void;
    applyConfiguration: (opts: {
      enabled: boolean;
      url: string;
      password: string;
      allowRemote: boolean;
    }) => Promise<void>;
  };
  raw.connected = true;
  raw.enabled = true;
  raw.url = 'ws://127.0.0.1:4455';
  raw.desiredRecording = true;
  raw.recordingOwned = true;
  const calls: string[] = [];
  raw.sendRequest = async (type) => {
    calls.push(type);
    if (type === 'GetRecordStatus') {
      return { ok: true, received: true, data: { outputActive: active } };
    }
    if (type === 'StopRecord') {
      const result = await delayedStop;
      active = false;
      return result;
    }
    return { ok: true, received: true };
  };
  raw.connect = () => {};
  const switching = raw.applyConfiguration({
    enabled: true,
    url: 'ws://127.0.0.1:4456',
    password: '',
    allowRemote: false,
  });
  await new Promise<void>((resolve) => setImmediate(resolve));
  client.startRecord();
  resolveStop({ ok: true, received: true });
  await switching;
  assert.equal(calls.includes('StartRecord'), false);
  assert.equal(raw.desiredRecording, true);
  assert.equal(raw.url, 'ws://127.0.0.1:4456');
  client.disconnect();
});

test('ObsClient: inactive 且 Stop 明确失败三次后清除陈旧 starting 线索', async () => {
  const client = new ObsClient();
  const raw = client as unknown as {
    connected: boolean;
    url: string;
    desiredRecording: boolean;
    recordingOwned: boolean;
    recordingStarting: boolean;
    recordingEndpoint: string;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    scheduleRecordingReconcile: (delayMs?: number) => void;
    reconcileRecordingOnce: () => Promise<void>;
  };
  raw.connected = true;
  raw.url = 'ws://127.0.0.1:4455';
  raw.desiredRecording = false;
  raw.recordingOwned = false;
  raw.recordingStarting = true;
  raw.recordingEndpoint = raw.url;
  raw.sendRequest = async (type) =>
    type === 'GetRecordStatus'
      ? { ok: true, received: true, data: { outputActive: false } }
      : { ok: false, received: true };
  raw.scheduleRecordingReconcile = () => {};
  await raw.reconcileRecordingOnce();
  await raw.reconcileRecordingOnce();
  assert.equal(raw.recordingStarting, true);
  await raw.reconcileRecordingOnce();
  assert.equal(raw.recordingStarting, false);
  assert.equal(raw.recordingEndpoint, '');
  client.disconnect();
});

test('isLoopbackObsUrl: 仅放行本机 ws/wss 地址', () => {
  assert.equal(isLoopbackObsUrl('ws://127.0.0.1:4455'), true);
  assert.equal(isLoopbackObsUrl('wss://127.0.0.1:4455'), true);
  assert.equal(isLoopbackObsUrl('ws://localhost:4455'), true);
  assert.equal(isLoopbackObsUrl('ws://LOCALHOST:4455'), true);
  assert.equal(isLoopbackObsUrl('ws://[::1]:4455'), true);
  assert.equal(isLoopbackObsUrl('ws://127.8.9.10:4455'), true);
  assert.equal(isLoopbackObsUrl('ws://192.168.1.10:4455'), false);
  assert.equal(isLoopbackObsUrl('ws://obs.example.com:4455'), false);
  assert.equal(isLoopbackObsUrl('http://127.0.0.1:4455'), false);
  assert.equal(isLoopbackObsUrl('ws://127.0.0.999:4455'), false);
  assert.equal(isLoopbackObsUrl('not a url'), false);
  assert.equal(isLoopbackObsUrl(''), false);
});

test('ObsClient: 非本机地址默认拒连（不产生网络尝试）', async () => {
  const c = new ObsClient();
  c.configure({ enabled: true, url: 'ws://192.168.1.50:4455', password: 'secret' });
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(c.isConnected, false);
  c.disconnect();
});

test('obsRecordTransition：开局开录；有结果延迟停；无结果立刻停', () => {
  assert.equal(OBS_STOP_DELAY_MS, 3000);
  assert.equal(obsRecordTransition(false, true, false), 'start');
  assert.equal(obsRecordTransition(true, false, true), 'stopDelayed');
  assert.equal(obsRecordTransition(true, false, false), 'stopNow');
  assert.equal(obsRecordTransition(true, true, true), 'none');
  assert.equal(obsRecordTransition(false, false, true), 'none');
  assert.equal(obsRecordShouldStart('start'), true);
  assert.equal(obsRecordShouldStart('none'), false);
  assert.equal(obsRecordShouldStop('stopNow'), true);
  assert.equal(obsRecordShouldStop('stopDelayed'), true);
  assert.equal(obsRecordShouldStop('start'), false);
  assert.equal(obsRecordShouldStopDelayed('stopDelayed'), true);
  assert.equal(obsRecordShouldStopDelayed('stopNow'), false);
  assert.equal(obsHoldQuitShouldBlock({}, false), true);
  assert.equal(obsHoldQuitShouldBlock({}, true), false);
  assert.equal(obsHoldQuitShouldBlock(null, false), false);
  assert.equal(obsClientConnected(true), true);
  assert.equal(obsClientConnected(false), false);
  assert.equal(obsClientConnected(undefined), false);
});

test('obsEffectiveInGame：Windows 无进程 / 等新对局都不算可录', () => {
  assert.equal(obsProcessAllowsRecording('win32', false), false);
  assert.equal(obsProcessAllowsRecording('win32', true), true);
  assert.equal(obsProcessAllowsRecording('linux', false), true);
  assert.deepEqual(
    obsClientConfigFromSettings({
      obsEnabled: true,
      obsUrl: 'ws://127.0.0.1:4455',
      obsPassword: 'p',
    }),
    { enabled: true, url: 'ws://127.0.0.1:4455', password: 'p', allowRemote: false },
  );
  assert.deepEqual(
    obsClientConfigFromSettings({ obsUrl: 'ws://127.0.0.1:4455', obsPassword: '' }),
    { enabled: false, url: 'ws://127.0.0.1:4455', password: '', allowRemote: false },
  );
  assert.equal(
    obsEffectiveInGame({
      trackerInGame: true,
      processAllowsRecording: true,
      awaitingFreshGameState: false,
    }),
    true,
  );
  assert.equal(
    obsEffectiveInGame({
      trackerInGame: true,
      processAllowsRecording: false,
      awaitingFreshGameState: false,
    }),
    false,
  );
  assert.equal(
    obsEffectiveInGame({
      trackerInGame: true,
      processAllowsRecording: true,
      awaitingFreshGameState: true,
    }),
    false,
  );
  assert.equal(obsShouldClearAwaitingFresh(true, false), true);
  assert.equal(obsShouldClearAwaitingFresh(true, true), false);
  assert.equal(obsShouldClearAwaitingFresh(false, false), false);
  assert.equal(obsRecordClientReady(true, {}), true);
  assert.equal(obsRecordClientReady(true, null), false);
  assert.equal(obsRecordClientReady(false, {}), false);
});

test('obsCloseIsFatalAuth: 4009/4008 熔断，1006 可重连', () => {
  assert.equal(obsCloseIsFatalAuth(OBS_CLOSE_AUTHENTICATION_FAILED), true);
  assert.equal(obsCloseIsFatalAuth(OBS_CLOSE_ALREADY_IDENTIFIED), true);
  assert.equal(obsCloseIsFatalAuth(4009), true);
  assert.equal(obsCloseIsFatalAuth(4008), true);
  assert.equal(obsCloseIsFatalAuth(1006), false);
  assert.equal(obsCloseIsFatalAuth(1000), false);
  assert.equal(obsCloseIsFatalAuth(undefined), false);
});

test('ObsClient: Hello 要求认证但未配密码 → 不发 Identify 且置错误', () => {
  const client = new ObsClient();
  const raw = client as unknown as {
    password: string;
    enabled: boolean;
    ws: { readyState: number; close: () => void } | null;
    onMessage: (s: string) => void;
    sendRaw: (msg: unknown) => void;
    intentionalClose: boolean;
  };
  const sent: unknown[] = [];
  raw.password = '';
  raw.enabled = true;
  let closed = false;
  raw.ws = {
    readyState: WebSocket.OPEN,
    close: () => {
      closed = true;
    },
  };
  raw.sendRaw = (msg) => {
    sent.push(msg);
  };
  raw.onMessage(
    JSON.stringify({
      op: 0,
      d: { rpcVersion: 1, authentication: { salt: 's', challenge: 'c' } },
    }),
  );
  assert.equal(sent.length, 0, '缺密码不得发无认证 Identify');
  assert.equal(client.authErrorReason, 'auth-required');
  assert.equal(client.authErrorI18nKey, OBS_AUTH_FAILED_I18N);
  assert.equal(closed, true);
  assert.equal(raw.intentionalClose, true);
  client.disconnect();
});

test('ObsClient: configure 清除认证错误并允许再连', async () => {
  const client = new ObsClient();
  const raw = client as unknown as {
    authError: 'auth-required' | 'auth-failed' | undefined;
    password: string;
    enabled: boolean;
    ws: { readyState: number; close: () => void } | null;
    onMessage: (s: string) => void;
  };
  raw.password = '';
  raw.enabled = true;
  raw.ws = { readyState: WebSocket.OPEN, close: () => undefined };
  raw.onMessage(
    JSON.stringify({
      op: 0,
      d: { rpcVersion: 1, authentication: { salt: 's', challenge: 'c' } },
    }),
  );
  assert.equal(client.authErrorReason, 'auth-required');
  client.configure({ enabled: true, url: 'ws://127.0.0.1:4455', password: 'new' });
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(client.authErrorReason, undefined, '设置密码后须清掉认证错误以便重连');
  client.disconnect();
});

test('obsShouldHoldQuit：未 settle 且有客户端才拦住退出', () => {
  assert.equal(obsShouldHoldQuit(false, true), true);
  assert.equal(obsShouldHoldQuit(true, true), false);
  assert.equal(obsShouldHoldQuit(false, false), false);
  assert.equal(OBS_SETTLE_QUIT_MS, 5500);
});

test('ObsClient: 他人录像置位 foreignRecording，不认领也不打断（P3-28）', async () => {
  const client = new ObsClient();
  const raw = client as unknown as {
    connected: boolean;
    desiredRecording: boolean;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    reconcileRecordingOnce: () => Promise<void>;
  };
  raw.connected = true;
  raw.desiredRecording = true;
  let active = true;
  const calls: string[] = [];
  raw.sendRequest = async (type) => {
    calls.push(type);
    if (type === 'GetRecordStatus') {
      return { ok: true, received: true, data: { outputActive: active } };
    }
    return { ok: true, received: true };
  };
  let statusChanges = 0;
  client.onStatusChange = () => {
    statusChanges++;
  };

  await raw.reconcileRecordingOnce();
  assert.equal(client.isForeignRecording, true, '想录但录像非本端启动 → 置位提示');
  assert.deepEqual(calls, ['GetRecordStatus'], '他人录像：不发 StartRecord 也不发 StopRecord');
  assert.ok(statusChanges >= 1, '置位走 onStatusChange 广播链路');

  // 他人录像结束：撤销提示并恢复本端正常开录流程
  active = false;
  calls.length = 0;
  await raw.reconcileRecordingOnce();
  assert.equal(client.isForeignRecording, false);
  assert.deepEqual(calls, ['GetRecordStatus', 'StartRecord']);
  client.disconnect();
  assert.equal(obsForeignRecordingFlag(true), true);
  assert.equal(obsForeignRecordingFlag(false), false);
  assert.equal(obsForeignRecordingFlag(undefined), false);
});

test('ObsClient: 本端认领的录像不算他人录像；断线/停录求清除提示', async () => {
  const client = new ObsClient();
  const raw = client as unknown as {
    connected: boolean;
    url: string;
    desiredRecording: boolean;
    recordingStarting: boolean;
    recordingEndpoint: string;
    sendRequest: (
      type: string,
    ) => Promise<{ ok: boolean; received: boolean; data?: Record<string, unknown> }>;
    reconcileRecordingOnce: () => Promise<void>;
  };
  raw.connected = true;
  raw.url = 'ws://127.0.0.1:4455';
  raw.desiredRecording = true;
  raw.recordingStarting = true;
  raw.recordingEndpoint = raw.url;
  raw.sendRequest = async () => ({ ok: true, received: true, data: { outputActive: true } });
  await raw.reconcileRecordingOnce();
  assert.equal(
    client.isForeignRecording,
    false,
    'StartRecord 在途收敛为本端所有权，不误报他人录像',
  );
  client.disconnect();

  // foreign 态在停录意图（desiredRecording=false）下撤销：提示只在"想录却录不上"时有意义
  const idle = new ObsClient();
  const idleRaw = idle as unknown as typeof raw;
  idleRaw.connected = true;
  idleRaw.desiredRecording = true;
  idleRaw.sendRequest = async () => ({ ok: true, received: true, data: { outputActive: true } });
  await idleRaw.reconcileRecordingOnce();
  assert.equal(idle.isForeignRecording, true);
  idleRaw.desiredRecording = false;
  await idleRaw.reconcileRecordingOnce();
  assert.equal(idle.isForeignRecording, false, '不再求录后撤销提示');

  // 断线（无法观察对端）不保留可能过时的提示
  const dropped = new ObsClient();
  const droppedRaw = dropped as unknown as typeof raw;
  droppedRaw.connected = true;
  droppedRaw.desiredRecording = true;
  droppedRaw.sendRequest = async () => ({ ok: true, received: true, data: { outputActive: true } });
  await droppedRaw.reconcileRecordingOnce();
  assert.equal(dropped.isForeignRecording, true);
  dropped.disconnect();
  assert.equal(dropped.isForeignRecording, false);
});

test('ObsClient: 握手超时（无 Hello）后 teardown 并调度重连', async () => {
  assert.equal(OBS_HANDSHAKE_TIMEOUT_MS, 15_000);
  class SilentWs {
    readyState = 1;
    private listeners = new Map<string, Array<(ev?: unknown) => void>>();
    addEventListener(type: string, fn: (ev?: unknown) => void): void {
      const list = this.listeners.get(type) ?? [];
      list.push(fn);
      this.listeners.set(type, list);
      if (type === 'open') queueMicrotask(() => fn({}));
    }
    close(): void {
      for (const fn of this.listeners.get('close') ?? []) fn({ code: 1000 });
    }
    send(): void {}
  }
  const client = new ObsClient();
  const raw = client as unknown as {
    handshakeTimeoutMs: number;
    enabled: boolean;
    url: string;
    allowRemote: boolean;
    connect: () => void;
    scheduleReconnect: () => void;
    webSocketFn: (url: string) => WebSocket;
  };
  let reconnects = 0;
  raw.scheduleReconnect = () => {
    reconnects += 1;
  };
  raw.webSocketFn = () => new SilentWs() as unknown as WebSocket;
  raw.handshakeTimeoutMs = 40;
  raw.enabled = true;
  raw.url = 'ws://127.0.0.1:4455';
  raw.allowRemote = false;
  raw.connect();
  await new Promise((r) => setTimeout(r, 80));
  assert.ok(reconnects >= 1, '静默 socket 超时后须走 scheduleReconnect');
  assert.equal(client.isConnected, false);
  assert.equal(client.authErrorReason, undefined);
  client.disconnect();
});

test('obsClientConfigFromSettings：allowRemote 只在设置显式 opt-in 时接通（A-18）', () => {
  assert.deepEqual(
    obsClientConfigFromSettings({
      obsEnabled: true,
      obsUrl: 'ws://10.0.0.2:4455',
      obsPassword: 'p',
    }),
    { enabled: true, url: 'ws://10.0.0.2:4455', password: 'p', allowRemote: false },
  );
  assert.equal(
    obsClientConfigFromSettings({
      obsEnabled: true,
      obsUrl: 'ws://10.0.0.2:4455',
      obsPassword: 'p',
      obsAllowRemote: true,
    }).allowRemote,
    true,
  );
});

test('ObsClient：非本机地址未 opt-in 被拒连时 isRemoteBlocked 置位并广播；禁用后清除（A-18）', async () => {
  const client = new ObsClient();
  let statusCalls = 0;
  client.onStatusChange = () => {
    statusCalls += 1;
  };
  assert.equal(client.isRemoteBlocked, false);
  client.configure({ enabled: true, url: 'ws://192.168.1.20:4455', password: 'x' });
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(client.isRemoteBlocked, true);
  assert.equal(client.isConnected, false);
  assert.ok(statusCalls >= 1, '拒连必须走状态广播链路，状态页才能提示');
  client.configure({ enabled: false, url: 'ws://192.168.1.20:4455', password: 'x' });
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(client.isRemoteBlocked, false);
});
