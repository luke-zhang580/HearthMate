import test from 'node:test';
import assert from 'node:assert/strict';
import * as http from 'node:http';
import * as net from 'node:net';
import {
  buildDeckHtml,
  HttpOverlayServer,
  deckToOverlayJson,
  overlayDeckFromTracker,
  decodeHttpOverlayTokenFromDisk,
  encodeHttpOverlayTokenForDisk,
  HTTP_OVERLAY_READY_POLL_MS,
  httpOverlayCanRotate,
  httpOverlayFailedFromListenEvent,
  httpOverlayListenLooksFailed,
  httpOverlayListenPort,
  httpOverlayListenReady,
  httpOverlayPersistedToken,
  httpOverlayRotateOk,
  httpOverlayShouldListen,
  httpOverlayTokenFileBody,
  httpOverlayTokenFileReadable,
  httpOverlayTokenNeedsEncryptMigration,
  httpOverlayTokenNeedsPersist,
  httpOverlayUrlIfReady,
  isAllowedHostHeader,
  maskedHttpOverlayUrl,
  escapeHtml,
} from '../httpOverlay';
import { ENCRYPTED_SECRET_PREFIX, unwrapEncryptedSecret, wrapEncryptedSecret } from '../settings';
import { SECRET_PLACEHOLDER } from '../settingsSchema';
import {
  MAX_IRC_BUF,
  MAX_PRIVMSG_LEN,
  normalizeIrcName,
  normalizeOauthToken,
  parseIrcLine,
  sanitizeOutboundMessage,
  takeIrcLines,
  TwitchBot,
  twitchDeckShare,
  twitchBotSyncArgs,
  twitchBotConnected,
} from '../twitchBot';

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

/** 用自定义 Host 头请求（fetch 禁改 Host，走原生 http） */
async function statusWithHost(port: number, reqPath: string, host: string): Promise<number> {
  return await new Promise((resolve, reject) => {
    const req = http.request(
      { host: '127.0.0.1', port, path: reqPath, method: 'GET', headers: { Host: host } },
      (res) => {
        res.resume();
        resolve(res.statusCode ?? 0);
      },
    );
    req.on('error', reject);
    req.end();
  });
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

test('HttpOverlayServer: /deck.json + /deck HTML（携带 token；含费用与备牌区）', async () => {
  const port = await freePort();
  const srv = new HttpOverlayServer();
  srv.start(port, () => ({
    name: '测试卡组',
    totalRemaining: 28,
    cards: [
      { name: '火球术', cost: 4, remaining: 2 },
      { name: '冰枪术', cost: 1, remaining: 1 },
    ],
    sideboards: [
      {
        owner: '乐队经理精英牛头人酋长',
        cards: [
          { name: '乐队成员甲', count: 1 },
          { name: '乐队成员乙', count: 1 },
        ],
      },
    ],
  }));

  try {
    const base = await waitUrl(srv);
    assert.match(base, new RegExp(`^http://127\\.0\\.0\\.1:${port}/deck\\?token=[0-9a-f]{32}$`));
    const token = new URL(base).searchParams.get('token')!;

    const jsonRes = await fetch(`http://127.0.0.1:${port}/deck.json?token=${token}`);
    assert.equal(jsonRes.status, 200);
    // 不得再对任意来源开放 CORS
    assert.equal(jsonRes.headers.get('access-control-allow-origin'), null);
    const data = (await jsonRes.json()) as {
      name: string;
      totalRemaining: number;
      cards: { name: string; cost?: number; remaining: number }[];
      sideboards?: { owner: string; cards: { name: string; count: number }[] }[];
    };
    assert.equal(data.name, '测试卡组');
    assert.equal(data.totalRemaining, 28);
    assert.equal(data.cards.length, 2);
    assert.equal(data.cards[0].name, '火球术');
    assert.equal(data.cards[0].remaining, 2);
    // deck.json 透传费用与备牌区
    assert.equal(data.cards[0].cost, 4);
    assert.equal(data.sideboards?.length, 1);
    assert.equal(data.sideboards![0].owner, '乐队经理精英牛头人酋长');
    assert.deepEqual(data.sideboards![0].cards[0], { name: '乐队成员甲', count: 1 });

    // header 携带 token 亦可
    const viaHeader = await fetch(`http://127.0.0.1:${port}/deck.json`, {
      headers: { 'x-overlay-token': token },
    });
    assert.equal(viaHeader.status, 200);
    await viaHeader.text();

    const htmlRes = await fetch(base);
    assert.equal(htmlRes.status, 200);
    const html = await htmlRes.text();
    assert.match(html, /火球术/);
    assert.match(html, /deck\.json/);
    assert.match(html, /transparent/i);
    // 卡行左侧渲染费用宝石数字
    assert.match(html, /<span class="gem">4<\/span><span class="name">火球术<\/span>/);
    assert.match(html, /<span class="gem">1<\/span><span class="name">冰枪术<\/span>/);
    // 列表底部渲染备牌区分组（按设置语言，默认中文）
    assert.match(html, /备牌 · 乐队经理精英牛头人酋长/);
    assert.match(html, /乐队成员甲/);
    assert.match(html, /乐队成员乙/);
    // 页面内嵌 token 供自身轮询 deck.json
    assert.ok(html.includes(token));
  } finally {
    srv.stop();
  }
});

test('HttpOverlayServer: 持久 token 跨 stop/start 与新实例保持稳定', async () => {
  const token = 'ab'.repeat(16);
  const first = new HttpOverlayServer(token);
  const port1 = await freePort();
  first.start(port1, () => null);
  try {
    assert.equal(new URL(await waitUrl(first)).searchParams.get('token'), token);
  } finally {
    first.stop();
  }

  const port2 = await freePort();
  first.start(port2, () => null);
  try {
    assert.equal(new URL(await waitUrl(first)).searchParams.get('token'), token);
  } finally {
    first.stop();
  }
  assert.equal(new HttpOverlayServer(first.accessToken).accessToken, token);
});

test('HttpOverlayServer: 轮换 token 后旧地址立即失效，新地址可用', async () => {
  const port = await freePort();
  const srv = new HttpOverlayServer('ab'.repeat(16));
  srv.start(port, () => null);
  try {
    const oldUrl = await waitUrl(srv);
    const next = srv.rotateToken();
    assert.notEqual(next, 'ab'.repeat(16));
    const newUrl = srv.url!;
    assert.equal((await fetch(oldUrl)).status, 401);
    assert.equal((await fetch(newUrl)).status, 200);
  } finally {
    srv.stop();
  }
});

test('buildDeckHtml: 无 cost/sideboards 的旧形态数据兼容渲染 + 新字段转义', () => {
  // 旧数据：卡行无 cost、无 sideboards → 不渲染宝石，备牌容器为空（CSS :empty 隐藏）
  const html = buildDeckHtml({
    name: '旧卡组',
    totalRemaining: 3,
    cards: [{ name: '某张牌', remaining: 3 }],
  });
  // 缺省 cost 时行内不渲染宝石（name 直接是行首；页面脚本源码里含 gem 字面量，
  // 不能用全局 includes 判断）
  assert.ok(html.includes('<div class="row"><span class="name">某张牌</span>'));
  assert.match(html, /<div id="sb"><\/div>/);

  // 新字段（卡名 / 备牌 owner / 备牌卡名）注入 HTML 时逐一转义
  const evil = buildDeckHtml({
    name: 'x',
    totalRemaining: 1,
    cards: [{ name: '<img src=x onerror=1>', cost: 2, remaining: 1 }],
    sideboards: [{ owner: '<script>', cards: [{ name: '<b>粗</b>', count: 1 }] }],
  });
  assert.ok(!evil.includes('<img src=x'), '卡名转义');
  assert.match(
    evil,
    /<span class="gem">2<\/span><span class="name">&lt;img src=x onerror=1&gt;<\/span>/,
  );
  assert.match(evil, /备牌 · &lt;script&gt;/);
  assert.ok(!evil.includes('<b>粗</b>'), '备牌卡名转义');
  assert.ok(evil.includes('&lt;b&gt;粗&lt;/b&gt;'));
});

test('buildDeckHtml: CSP meta（default-src none 基线；仅放行内联样式/脚本与同源接口）', () => {
  const html = buildDeckHtml(null);
  assert.match(html, /<meta http-equiv="Content-Security-Policy"/);
  assert.ok(html.includes("default-src 'none'"));
  assert.ok(html.includes("script-src 'unsafe-inline'"));
  assert.ok(html.includes("style-src 'unsafe-inline'"));
  assert.ok(html.includes("connect-src 'self'"));
  assert.ok(html.includes("base-uri 'none'"));
  assert.ok(html.includes("form-action 'none'"));
  // 不放行任何外部资源域（img/font/frame 均落在 default-src 'none'）
  assert.ok(!html.includes('img-src http'));
  // 带数据的页面同样携带 CSP（模板共用，防回归拆分）
  assert.match(
    buildDeckHtml({ name: 'x', totalRemaining: 1, cards: [{ name: 'y', remaining: 1 }] }),
    /Content-Security-Policy/,
  );
});

test('httpOverlay token 落盘编解码：safeStorage 可用走密文，不可用保留明文；坏密文触发重置', () => {
  const encryptOk = (v: string) => wrapEncryptedSecret(Buffer.from(v, 'utf8').toString('base64'));
  const decryptOk = (v: string) => {
    const payload = unwrapEncryptedSecret(v);
    return payload === undefined ? undefined : Buffer.from(payload, 'base64').toString('utf8');
  };
  const unavailable = () => undefined;
  const token = 'ab'.repeat(16);

  const encoded = encodeHttpOverlayTokenForDisk(token, encryptOk);
  assert.ok(encoded.startsWith(ENCRYPTED_SECRET_PREFIX), '可用时密文落盘');
  assert.equal(decodeHttpOverlayTokenFromDisk(encoded, decryptOk), token, '密文可往返');
  // 加密不可用：保留现状明文（拒写会让 token 每次重启漂移，OBS 源地址随之失效）
  assert.equal(encodeHttpOverlayTokenForDisk(token, unavailable), token);
  // 旧明文原样读回（升级前的文件）
  assert.equal(decodeHttpOverlayTokenFromDisk(token, decryptOk), token);
  // 密文解不开（换机器 / DPAPI 失效）→ 空串 → 上层按无 token 重新生成
  assert.equal(decodeHttpOverlayTokenFromDisk(`${ENCRYPTED_SECRET_PREFIX}broken`, unavailable), '');

  // 迁移判定：仅「加密可用 + 磁盘是明文」需要重写为密文（对齐 settings.ts 加载即迁移）
  assert.equal(httpOverlayTokenNeedsEncryptMigration(token, true), true);
  assert.equal(httpOverlayTokenNeedsEncryptMigration(token, false), false);
  assert.equal(httpOverlayTokenNeedsEncryptMigration(encoded, true), false);
  assert.equal(httpOverlayTokenNeedsEncryptMigration('', true), false);
});

test('HttpOverlayServer: 无 token/错 token → 401；伪造 Host → 403', async () => {
  const port = await freePort();
  const srv = new HttpOverlayServer();
  srv.start(port, () => null);
  try {
    const base = await waitUrl(srv);
    const token = new URL(base).searchParams.get('token')!;

    const noToken = await fetch(`http://127.0.0.1:${port}/deck.json`);
    assert.equal(noToken.status, 401);
    assert.equal(await noToken.text(), 'unauthorized');

    const badToken = await fetch(`http://127.0.0.1:${port}/deck.json?token=${'0'.repeat(32)}`);
    assert.equal(badToken.status, 401);
    await badToken.text();

    const htmlNoToken = await fetch(`http://127.0.0.1:${port}/deck`);
    assert.equal(htmlNoToken.status, 401);
    await htmlNoToken.text();

    // DNS rebinding 场景：Host 非本机即拒绝，token 正确也不放行
    assert.equal(await statusWithHost(port, `/deck.json?token=${token}`, 'evil.example'), 403);
  } finally {
    srv.stop();
  }
});

test('isAllowedHostHeader: 仅本机 Host', () => {
  assert.equal(isAllowedHostHeader('127.0.0.1:9666'), true);
  assert.equal(isAllowedHostHeader('127.0.0.1'), true);
  assert.equal(isAllowedHostHeader('localhost:9666'), true);
  assert.equal(isAllowedHostHeader('LOCALHOST'), true);
  assert.equal(isAllowedHostHeader('[::1]:9666'), true);
  assert.equal(isAllowedHostHeader('evil.example'), false);
  assert.equal(isAllowedHostHeader('192.168.1.4:9666'), false);
  assert.equal(isAllowedHostHeader(undefined), false);
});

test('httpOverlayListenPort：非法与越界回退 9666', () => {
  assert.equal(httpOverlayListenPort(8080), 8080);
  assert.equal(httpOverlayListenPort(9666), 9666);
  assert.equal(httpOverlayListenPort(0), 9666);
  assert.equal(httpOverlayListenPort(70000), 9666);
  assert.equal(httpOverlayListenPort('nope'), 9666);
  assert.equal(httpOverlayListenPort(1.9), 1);
});

test('httpOverlayTokenNeedsPersist：有文件且内容变了才写盘', () => {
  assert.equal(httpOverlayTokenNeedsPersist('', 'a', 'b'), false);
  assert.equal(httpOverlayTokenNeedsPersist('t', 'same', 'same'), false);
  assert.equal(httpOverlayTokenNeedsPersist('t', '', 'new'), true);
  assert.equal(httpOverlayTokenNeedsPersist('t', 'old', 'new'), true);
});

test('httpOverlayUrlIfReady：未启用或失败不下发', () => {
  assert.equal(httpOverlayUrlIfReady(false, false, 'http://127.0.0.1:9666'), null);
  assert.equal(httpOverlayUrlIfReady(true, true, 'http://127.0.0.1:9666'), null);
  assert.equal(httpOverlayUrlIfReady(true, false, undefined), null);
  assert.equal(
    httpOverlayUrlIfReady(true, false, 'http://127.0.0.1:9666/?t=abc'),
    'http://127.0.0.1:9666/?t=abc',
  );
  assert.equal(maskedHttpOverlayUrl('not-a-url'), SECRET_PLACEHOLDER);
  const masked = maskedHttpOverlayUrl('http://127.0.0.1:9666/?token=abcdefghij');
  assert.ok(masked.includes('efghij'));
  assert.ok(!masked.includes('abcdefghij'));
  assert.ok(!maskedHttpOverlayUrl('http://127.0.0.1:9666/deck').includes('token='));
});

test('httpOverlayListenReady：失败或尚无 URL 都未就绪', () => {
  assert.equal(httpOverlayListenReady(true, 'http://127.0.0.1:9666'), false);
  assert.equal(httpOverlayListenReady(false, undefined), false);
  assert.equal(httpOverlayListenReady(false, ''), false);
  assert.equal(httpOverlayListenReady(false, 'http://127.0.0.1:9666'), true);
});

test('httpOverlayListenLooksFailed：失败或尚无 URL 都算未就绪', () => {
  assert.equal(HTTP_OVERLAY_READY_POLL_MS, 150);
  assert.equal(httpOverlayListenLooksFailed(true, 'http://127.0.0.1:9666'), true);
  assert.equal(httpOverlayListenLooksFailed(false, undefined), true);
  assert.equal(httpOverlayListenLooksFailed(false, ''), true);
  assert.equal(httpOverlayListenLooksFailed(false, 'http://127.0.0.1:9666'), false);
  assert.equal(httpOverlayShouldListen(true), true);
  assert.equal(httpOverlayShouldListen(false), false);
});

test('晚到的成功回调清除失败位', async () => {
  const ctx = { httpOverlayFailed: true };
  ctx.httpOverlayFailed = httpOverlayFailedFromListenEvent('error');
  assert.equal(ctx.httpOverlayFailed, true);
  // 轮询已标失败后，晚到的 ready 必须翻回 false
  ctx.httpOverlayFailed = httpOverlayFailedFromListenEvent('ready');
  assert.equal(ctx.httpOverlayFailed, false);

  const srv = new HttpOverlayServer();
  let failed = true;
  srv.onReady = () => {
    failed = httpOverlayFailedFromListenEvent('ready');
  };
  srv.onError = () => {
    failed = httpOverlayFailedFromListenEvent('error');
  };
  assert.equal(httpOverlayListenLooksFailed(srv.failed, srv.url), true);
  const port = await freePort();
  srv.start(port, () => null);
  try {
    await waitUrl(srv);
    assert.equal(failed, false);
    assert.equal(srv.failed, false);
  } finally {
    srv.stop();
  }
});

test('httpOverlayCanRotate / httpOverlayRotateOk', () => {
  assert.equal(httpOverlayCanRotate(null, 't'), false);
  assert.equal(httpOverlayCanRotate({}, ''), false);
  assert.equal(httpOverlayCanRotate({}, 'token.json'), true);
  assert.deepEqual(httpOverlayRotateOk(undefined), { ok: true, url: null, error: null });
  assert.deepEqual(httpOverlayRotateOk('http://127.0.0.1:9666/?t=x'), {
    ok: true,
    url: 'http://127.0.0.1:9666/?t=x',
    error: null,
  });
  assert.equal(httpOverlayTokenFileBody('abc'), 'abc\n');
  assert.equal(httpOverlayPersistedToken('  tok  \n'), 'tok');
  assert.equal(httpOverlayPersistedToken(''), '');
  assert.equal(httpOverlayPersistedToken(undefined), '');
  assert.equal(httpOverlayTokenFileReadable('token.json'), true);
  assert.equal(httpOverlayTokenFileReadable(''), false);
  assert.equal(httpOverlayTokenFileReadable(undefined), false);
});

test('deckToOverlayJson：无卡组返回 null；费用与备牌区映射', () => {
  assert.equal(deckToOverlayJson(null), null);
  assert.equal(overlayDeckFromTracker(null), null);
  assert.equal(overlayDeckFromTracker(undefined), null);
  const deck = { name: 'x', totalRemaining: 0, cards: [], sideboards: [] };
  assert.equal(overlayDeckFromTracker({ deckVM: () => deck }), deck);
  assert.deepEqual(
    deckToOverlayJson({
      name: '测试卡组',
      totalRemaining: 12,
      cards: [
        { name: '火球术', cost: 4, remaining: 2 },
        { name: '奥术智慧', cost: 3, remaining: 1 },
      ],
      sideboards: [{ ownerName: '乐队经理', cards: [{ name: '备牌', remaining: 2, initial: 3 }] }],
    }),
    {
      name: '测试卡组',
      totalRemaining: 12,
      cards: [
        { name: '火球术', cost: 4, remaining: 2 },
        { name: '奥术智慧', cost: 3, remaining: 1 },
      ],
      sideboards: [{ owner: '乐队经理', cards: [{ name: '备牌', count: 2 }] }],
    },
  );
});

test('HttpOverlayServer: 404 结束响应；stop 后无法再连', async () => {
  const port = await freePort();
  const srv = new HttpOverlayServer();
  srv.start(port, () => null);
  try {
    await waitUrl(srv);
    const miss = await fetch(`http://127.0.0.1:${port}/nope`);
    assert.equal(miss.status, 404);
    assert.equal(await miss.text(), 'not found');
  } finally {
    srv.stop();
  }
  await assert.rejects(
    fetch(`http://127.0.0.1:${port}/deck.json`, { signal: AbortSignal.timeout(1000) }),
  );
});

test('takeIrcLines: 完整行切分 + 超长无换行截断', () => {
  const a = takeIrcLines('', 'PING :tmi\nPRIVMSG x\npartial');
  assert.deepEqual(a.lines, ['PING :tmi', 'PRIVMSG x']);
  assert.equal(a.buf, 'partial');

  const huge = 'x'.repeat(MAX_IRC_BUF + 100);
  const b = takeIrcLines('', huge);
  assert.equal(b.lines.length, 0);
  assert.ok(b.buf.length <= MAX_IRC_BUF);

  const c = takeIrcLines('', `${huge}\nPING :ok\n`);
  assert.ok(c.lines.some((l) => l.includes('PING :ok')));
  assert.equal(c.buf, '');
});

test('normalizeIrcName: 白名单 + 控制字符/前导 # 处理', () => {
  assert.equal(normalizeIrcName(' #MyChan '), 'mychan');
  assert.equal(normalizeIrcName('abc_123'), 'abc_123');
  // CRLF 注入被剥离后残留 # → 拒绝
  assert.equal(normalizeIrcName('bad\r\nJOIN #evil'), null);
  assert.equal(normalizeIrcName('name-with-dash'), null);
  assert.equal(normalizeIrcName('名字'), null);
  assert.equal(normalizeIrcName(''), null);
  assert.equal(normalizeIrcName('x'.repeat(26)), null);
});

test('normalizeOauthToken: 统一 oauth: 前缀 + 注入拒绝', () => {
  assert.equal(normalizeOauthToken('abc123DEF'), 'oauth:abc123DEF');
  assert.equal(normalizeOauthToken('oauth:abc123'), 'oauth:abc123');
  assert.equal(normalizeOauthToken(' oauth:abc123 \r\n'), 'oauth:abc123');
  assert.equal(normalizeOauthToken('oauth:abc\r\nJOIN #evil'), null);
  assert.equal(normalizeOauthToken('oauth:'), null);
  assert.equal(normalizeOauthToken(''), null);
});

test('sanitizeOutboundMessage: 剥 CR/LF 控制符 + 截断', () => {
  assert.equal(sanitizeOutboundMessage('deck\r\nPRIVMSG #other :pwn'), 'deck PRIVMSG #other :pwn');
  assert.equal(sanitizeOutboundMessage('a\u0000b\u0007c'), 'a b c');
  const long = 'x'.repeat(MAX_PRIVMSG_LEN + 50);
  assert.equal(sanitizeOutboundMessage(long).length, MAX_PRIVMSG_LEN);
  assert.equal(sanitizeOutboundMessage('  普通消息 ok  '), '普通消息 ok');
});

test('parseIrcLine: 001 / JOIN / 登录失败 NOTICE', () => {
  assert.deepEqual(parseIrcLine(':tmi.twitch.tv 001 mybot :Welcome, GLHF!'), { type: 'welcome' });
  assert.deepEqual(parseIrcLine(':mybot!mybot@mybot.tmi.twitch.tv JOIN #mychan\r'), {
    type: 'joined',
    nick: 'mybot',
    channel: '#mychan',
  });
  const fail = parseIrcLine(':tmi.twitch.tv NOTICE * :Login authentication failed');
  assert.equal(fail.type, 'authfail');
  const badAuth = parseIrcLine(':tmi.twitch.tv NOTICE * :Improperly formatted auth');
  assert.equal(badAuth.type, 'authfail');
  assert.deepEqual(parseIrcLine(':tmi.twitch.tv NOTICE * :Some other notice'), { type: 'other' });
});

test('TwitchBot: 非法 channel/oauth 时保持停机不连接', () => {
  const bot = new TwitchBot(
    () => null,
    () => ({ w: 0, l: 0 }),
  );
  bot.sync(true, 'bad channel!!', 'not a token!!');
  assert.equal(bot.connected, false);
  bot.sync(true, '#ok_chan', 'inject\r\nPASS oauth:steal');
  assert.equal(bot.connected, false);
  bot.stop();
});

test('twitchDeckShare：无卡组返回 null，只带出名字和卡组码', () => {
  assert.equal(twitchDeckShare(null), null);
  assert.equal(twitchDeckShare(undefined), null);
  assert.deepEqual(twitchDeckShare({ name: 'Tempo Mage', code: 'AAEBAQc=' }), {
    name: 'Tempo Mage',
    code: 'AAEBAQc=',
  });
  assert.deepEqual(twitchDeckShare({ name: 'Empty' }), { name: 'Empty', code: undefined });
  assert.deepEqual(
    twitchBotSyncArgs({
      twitchEnabled: true,
      twitchChannel: '#mage',
      twitchOauth: 'oauth:x',
      twitchNick: '',
    }),
    { enabled: true, channel: '#mage', oauth: 'oauth:x', nick: undefined },
  );
  assert.deepEqual(twitchBotSyncArgs({}), {
    enabled: false,
    channel: '',
    oauth: '',
    nick: undefined,
  });
  assert.equal(twitchBotConnected(true), true);
  assert.equal(twitchBotConnected(false), false);
  assert.equal(twitchBotConnected(undefined), false);
});

test('escapeHtml：五个 HTML 特殊字符全部转义，含单引号（A-27）', () => {
  assert.equal(
    escapeHtml(`<a href='x' title="y">&</a>`),
    '&lt;a href=&#39;x&#39; title=&quot;y&quot;&gt;&amp;&lt;/a&gt;',
  );
  assert.equal(escapeHtml('plain'), 'plain');
});
