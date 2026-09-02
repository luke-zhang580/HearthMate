import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import type * as tls from 'node:tls';
import { TwitchBot, TWITCH_LOGIN_TIMEOUT_MS, TWITCH_TLS_TIMEOUT_MS } from '../twitchBot';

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
    tlsConnectFn: (
      options: tls.ConnectionOptions,
      cb?: () => void,
    ) => tls.TLSSocket;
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
