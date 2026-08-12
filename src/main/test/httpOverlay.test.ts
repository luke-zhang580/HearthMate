import test from 'node:test';
import assert from 'node:assert/strict';
import * as net from 'node:net';
import { HttpOverlayServer } from '../httpOverlay';
import { parseIrcLine } from '../twitchBot';

/** 找一个可用的本机高位端口 */
async function freePort(): Promise<number> {
  return await new Promise((resolve, reject) => {
    const s = net.createServer();
    s.listen(0, '127.0.0.1', () => {
      const addr = s.address();
      if (!addr || typeof addr === 'string') {
        s.close();
        reject(new Error('no port'));
        return;
      }
      const port = addr.port;
      s.close(() => resolve(port));
    });
    s.on('error', reject);
  });
}

/** 等待 HTTP 服务真正开始监听 */
async function waitUrl(srv: HttpOverlayServer, ms = 3000): Promise<string> {
  const start = Date.now();
  while (Date.now() - start < ms) {
    if (srv.url) return srv.url;
    if (srv.failed) throw new Error('http overlay failed to listen');
    await new Promise((r) => setTimeout(r, 20));
  }
  throw new Error('timeout waiting for http overlay');
}

test('parseIrcLine: PING → ping token', () => {
  assert.deepEqual(parseIrcLine('PING :tmi.twitch.tv'), {
    type: 'ping',
    token: ':tmi.twitch.tv',
  });
});

test('parseIrcLine: PRIVMSG !deck / !卡组 / !wr', () => {
  const deck = parseIrcLine(':alice!alice@alice.tmi.twitch.tv PRIVMSG #mychan :!deck');
  assert.equal(deck.type, 'command');
  if (deck.type === 'command') {
    assert.equal(deck.cmd, 'deck');
    assert.equal(deck.nick, 'alice');
    assert.equal(deck.channel, '#mychan');
  }

  const deckZh = parseIrcLine(':bob!bob@bob.tmi.twitch.tv PRIVMSG #mychan :!卡组');
  assert.equal(deckZh.type, 'command');
  if (deckZh.type === 'command') assert.equal(deckZh.cmd, 'deck');

  const wr = parseIrcLine(':carol!carol@carol.tmi.twitch.tv PRIVMSG #mychan :!wr');
  assert.equal(wr.type, 'command');
  if (wr.type === 'command') assert.equal(wr.cmd, 'wr');

  const other = parseIrcLine(':dave!dave@dave.tmi.twitch.tv PRIVMSG #mychan :hello');
  assert.equal(other.type, 'other');
});

test('HttpOverlayServer: /deck.json + /deck HTML', async () => {
  const port = await freePort();
  const srv = new HttpOverlayServer();
  srv.start(port, () => ({
    name: '测试卡组',
    totalRemaining: 28,
    cards: [
      { name: '火球术', remaining: 2 },
      { name: '冰枪术', remaining: 1 },
    ],
  }));

  try {
    const base = await waitUrl(srv);
    assert.equal(base, `http://127.0.0.1:${port}/deck`);

    const jsonRes = await fetch(`http://127.0.0.1:${port}/deck.json`);
    assert.equal(jsonRes.status, 200);
    const data = (await jsonRes.json()) as {
      name: string;
      totalRemaining: number;
      cards: { name: string; remaining: number }[];
    };
    assert.equal(data.name, '测试卡组');
    assert.equal(data.totalRemaining, 28);
    assert.equal(data.cards.length, 2);
    assert.equal(data.cards[0].name, '火球术');
    assert.equal(data.cards[0].remaining, 2);

    const htmlRes = await fetch(`http://127.0.0.1:${port}/deck`);
    assert.equal(htmlRes.status, 200);
    const html = await htmlRes.text();
    assert.match(html, /火球术/);
    assert.match(html, /deck\.json/);
    assert.match(html, /transparent/i);
  } finally {
    srv.stop();
  }
});
