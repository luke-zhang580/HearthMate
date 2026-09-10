import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import type * as tls from 'node:tls';
import {
  TwitchBot,
  TWITCH_LOGIN_TIMEOUT_MS,
  TWITCH_TLS_TIMEOUT_MS,
  TWITCH_RECONNECT_MIN_MS,
  TWITCH_RECONNECT_MAX_MS,
  TWITCH_PING_INTERVAL_MS,
  TWITCH_IDLE_TIMEOUT_MS,
  twitchNextReconnectDelay,
  twitchReplyFormat,
} from '../twitchBot';

function fakeTlsSocket(): tls.TLSSocket {
  const ee = new EventEmitter();
  const sock = ee as unknown as tls.TLSSocket;
  (sock as unknown as { setEncoding: (enc: string) => tls.TLSSocket }).setEncoding = () => sock;
  (sock as unknown as { write: () => boolean }).write = () => true;
  (sock as unknown as { destroy: () => void }).destroy = () => {
    ee.emit('close');
  };
  return sock;
}

test('TwitchBot: TLS 已连但不回 001 时登录超时并调度重连', async () => {
  assert.equal(TWITCH_TLS_TIMEOUT_MS, 10_000);
  assert.equal(TWITCH_LOGIN_TIMEOUT_MS, 15_000);
  const bot = new TwitchBot(
    () => null,
    () => ({ w: 0, l: 0 }),
  );
  const raw = bot as unknown as {
    loginTimeoutMs: number;
    tlsTimeoutMs: number;
    tlsConnectFn: (options: tls.ConnectionOptions, cb?: () => void) => tls.TLSSocket;
    scheduleReconnect: () => void;
  };
  let reconnects = 0;
  raw.scheduleReconnect = () => {
    reconnects += 1;
  };
  raw.loginTimeoutMs = 40;
  raw.tlsTimeoutMs = 10_000;
  raw.tlsConnectFn = (_opts, cb) => {
    const sock = fakeTlsSocket();
    if (cb) queueMicrotask(cb);
    return sock;
  };
  bot.sync(true, 'mychannel', 'oauth:abc123token', 'mynick');
  await new Promise((r) => setTimeout(r, 80));
  assert.ok(reconnects >= 1, '等不到 001/JOIN 须 destroy 并 scheduleReconnect');
  assert.equal(bot.connected, false);
  bot.stop();
});

type BotRaw = {
  loginTimeoutMs: number;
  tlsTimeoutMs: number;
  idleTimeoutMs: number;
  pingIntervalMs: number;
  reconnectDelayMs: number;
  wantRun: boolean;
  tlsConnectFn: (options: tls.ConnectionOptions, cb?: () => void) => tls.TLSSocket;
  scheduleReconnect: () => void;
};

function recordingSocket(writes: string[]): tls.TLSSocket {
  const ee = new EventEmitter();
  const sock = ee as unknown as tls.TLSSocket;
  (sock as unknown as { setEncoding: (enc: string) => tls.TLSSocket }).setEncoding = () => sock;
  (sock as unknown as { write: (s: string) => boolean }).write = (s: string) => {
    writes.push(s);
    return true;
  };
  (sock as unknown as { destroy: () => void }).destroy = () => undefined;
  return sock;
}

/** 走完 TLS → 001 → JOIN，返回可 emit('data') 的假 socket */
async function connectFakeBot(
  bot: TwitchBot,
  writes: string[],
  setup?: (raw: BotRaw) => void,
): Promise<tls.TLSSocket> {
  const raw = bot as unknown as BotRaw;
  raw.tlsTimeoutMs = 10_000;
  raw.loginTimeoutMs = 10_000;
  setup?.(raw);
  let sock!: tls.TLSSocket;
  raw.tlsConnectFn = (_opts, cb) => {
    sock = recordingSocket(writes);
    if (cb) queueMicrotask(cb);
    return sock;
  };
  bot.sync(true, 'mychannel', 'oauth:abc123token', 'mynick');
  await new Promise((r) => setTimeout(r, 5));
  sock.emit(
    'data',
    ':tmi.twitch.tv 001 mynick :Welcome, GLHF!\r\n:mynick!mynick@mynick.tmi.twitch.tv JOIN #mychannel\r\n',
  );
  return sock;
}

test('TwitchBot：静默断链——空闲超时后 connected 复位并调度重连（A-16）', async () => {
  assert.equal(TWITCH_IDLE_TIMEOUT_MS, 6 * 60_000);
  const bot = new TwitchBot(
    () => null,
    () => ({ w: 0, l: 0 }),
  );
  const writes: string[] = [];
  let reconnects = 0;
  const sock = await connectFakeBot(bot, writes, (raw) => {
    raw.idleTimeoutMs = 40;
    raw.pingIntervalMs = 10_000;
    raw.scheduleReconnect = () => {
      reconnects += 1;
    };
  });
  assert.equal(bot.connected, true);
  // 有流量就续期
  await new Promise((r) => setTimeout(r, 25));
  sock.emit('data', 'PING :tmi.twitch.tv\r\n');
  await new Promise((r) => setTimeout(r, 25));
  assert.equal(bot.connected, true, '25 ms 前刚收到数据，不得超时');
  await new Promise((r) => setTimeout(r, 60));
  assert.equal(bot.connected, false, '超过空闲上限无任何字节必须判定断链');
  assert.ok(reconnects >= 1);
  bot.stop();
});

test('TwitchBot：连接后周期性主动 PING（A-16）', async () => {
  assert.equal(TWITCH_PING_INTERVAL_MS, 3 * 60_000);
  const bot = new TwitchBot(
    () => null,
    () => ({ w: 0, l: 0 }),
  );
  const writes: string[] = [];
  await connectFakeBot(bot, writes, (raw) => {
    raw.pingIntervalMs = 15;
    raw.idleTimeoutMs = 10_000;
  });
  await new Promise((r) => setTimeout(r, 50));
  assert.ok(
    writes.some((w) => w.startsWith('PING ')),
    '必须有客户端 PING 出站',
  );
  bot.stop();
  const before = writes.length;
  await new Promise((r) => setTimeout(r, 40));
  assert.equal(writes.length, before, 'stop 后不再 PING');
});

test('TwitchBot：重连指数退避 10 s → 5 min，成功入房后复位（A-17）', async () => {
  assert.equal(TWITCH_RECONNECT_MIN_MS, 10_000);
  assert.equal(TWITCH_RECONNECT_MAX_MS, 5 * 60_000);
  assert.deepEqual(twitchNextReconnectDelay(10_000, 0.5), { delayMs: 10_000, nextMs: 20_000 });
  assert.deepEqual(twitchNextReconnectDelay(20_000, 0), { delayMs: 17_000, nextMs: 40_000 });
  assert.deepEqual(twitchNextReconnectDelay(1_000_000, 1), {
    delayMs: Math.round(300_000 * 1.15),
    nextMs: 300_000,
  });
  const bot = new TwitchBot(
    () => null,
    () => ({ w: 0, l: 0 }),
  );
  const raw = bot as unknown as BotRaw & { clearReconnect: () => void };
  raw.reconnectDelayMs = 80_000;
  await connectFakeBot(bot, [], (r) => {
    r.idleTimeoutMs = 10_000;
    r.pingIntervalMs = 10_000;
  });
  assert.equal(bot.connected, true);
  assert.equal(raw.reconnectDelayMs, TWITCH_RECONNECT_MIN_MS, '入房成功复位退避');
  // 连续两次调度：档位翻倍
  raw.scheduleReconnect();
  assert.equal(raw.reconnectDelayMs, 20_000);
  raw.clearReconnect();
  raw.scheduleReconnect();
  assert.equal(raw.reconnectDelayMs, 40_000);
  bot.stop();
});

test('TwitchBot：登录失败原文透出 authError 并通知状态监听；换凭据后清空（A-17）', async () => {
  const bot = new TwitchBot(
    () => null,
    () => ({ w: 0, l: 0 }),
  );
  let statusCalls = 0;
  bot.setStatusListener(() => {
    statusCalls += 1;
  });
  const raw = bot as unknown as BotRaw;
  raw.tlsTimeoutMs = 10_000;
  raw.loginTimeoutMs = 10_000;
  let sock!: tls.TLSSocket;
  raw.tlsConnectFn = (_opts, cb) => {
    sock = recordingSocket([]);
    if (cb) queueMicrotask(cb);
    return sock;
  };
  bot.sync(true, 'mychannel', 'oauth:abc123token', 'mynick');
  await new Promise((r) => setTimeout(r, 5));
  assert.equal(bot.authError, undefined);
  const before = statusCalls;
  sock.emit('data', ':tmi.twitch.tv NOTICE * :Login authentication failed\r\n');
  assert.equal(bot.authError, 'Login authentication failed');
  assert.equal(bot.connected, false);
  assert.ok(statusCalls > before, '未连接→未连接也要广播一次，状态页才能看到失败原因');
  // 换令牌重启：失败态清空
  bot.sync(true, 'mychannel', 'oauth:newtoken999', 'mynick');
  assert.equal(bot.authError, undefined);
  bot.stop();
});

test('TwitchBot：!deck / !wr 回复走 locales 文案（A-29）', async () => {
  assert.equal(twitchReplyFormat('Today: {w}W-{l}L', { w: 3, l: 1 }), 'Today: 3W-1L');
  assert.equal(twitchReplyFormat('{x} {y}', { x: 'a' }), 'a {y}');
  const dict: Record<string, string> = {
    'twitch.reply.noDeck': '暂无卡组',
    'twitch.reply.record': '今日战绩：{w}胜 {l}负',
  };
  const bot = new TwitchBot(
    () => null,
    () => ({ w: 3, l: 1 }),
    { text: (key, fallback) => dict[key] ?? fallback },
  );
  const writes: string[] = [];
  const sock = await connectFakeBot(bot, writes, (raw) => {
    raw.idleTimeoutMs = 10_000;
    raw.pingIntervalMs = 10_000;
  });
  sock.emit('data', ':viewer!viewer@viewer.tmi.twitch.tv PRIVMSG #mychannel :!deck\r\n');
  sock.emit('data', ':viewer!viewer@viewer.tmi.twitch.tv PRIVMSG #mychannel :!wr\r\n');
  assert.ok(writes.includes('PRIVMSG #mychannel :暂无卡组\r\n'));
  assert.ok(writes.includes('PRIVMSG #mychannel :今日战绩：3胜 1负\r\n'));
  bot.stop();
  // 无 i18n 时英文兜底
  const plain = new TwitchBot(
    () => null,
    () => ({ w: 0, l: 2 }),
  );
  const plainWrites: string[] = [];
  const plainSock = await connectFakeBot(plain, plainWrites, (raw) => {
    raw.idleTimeoutMs = 10_000;
    raw.pingIntervalMs = 10_000;
  });
  plainSock.emit('data', ':viewer!viewer@viewer.tmi.twitch.tv PRIVMSG #mychannel :!wr\r\n');
  assert.ok(plainWrites.includes('PRIVMSG #mychannel :Today: 0W-2L\r\n'));
  plain.stop();
});
