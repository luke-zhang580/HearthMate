/**
 * r7-ui-b 的纯函数 / 文案 / 源码口径用例（不起入口）。
 *
 * 覆盖：IR2-E-35（宿主错误原文 → 短因）、IR2-G-17（手动代理地址形状，与 Rust `sanitize_proxy_url` 同口径）、
 * IR2-G-20（设置行说明 ≤60 字、确认框 / 状态行不露内部文件名、带「实验」角标的标签不再写「实验性」、
 * 锁定说明按字数停留）、IR2-E-34（两个复盘入口可区分）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { EN, ZH } from './fixtures/entry';
import { proxyUrlShapeValid, SETTING_ROWS } from '../shared/settingsMeta';
import { readingMs } from '../shared/format';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), 'utf8');
/** 按码点计字数（中文一个字算一个） */
const chars = (s: string): number => [...s].length;

interface ErrTextModule {
  userErrText(raw: string, t: (key: string) => string): string;
  cnFallbackErrText(raw: string, t: (key: string) => string): string;
}

test('IR2-E-35：宿主错误原文按原因换成短因；认不出的系统串给通用说法；已本地化的原样', async () => {
  const { userErrText } = await importRenderer<ErrTextModule>('ui/errText.js');
  const t = (key: string): string => `<${key}>`;
  const cases: [string, string][] = [
    [
      "Configuration failed: EPERM: operation not permitted, open 'C:\\Users\\me\\log.config'",
      '<err.kind.perm>',
    ],
    ['EACCES: permission denied', '<err.kind.perm>'],
    ['EBUSY: resource busy or locked, rename matches.json', '<err.kind.busy>'],
    ['disk full', '<err.kind.disk>'],
    ['getaddrinfo ENOTFOUND api.hearthstonejson.com', '<err.kind.net>'],
    [
      'error sending request for url (https://x.example): operation timed out',
      '<err.kind.timeout>',
    ],
    ['ENOENT: no such file or directory', '<err.kind.missing>'],
    // 认不出、但带 EXXXX: 码或 Windows 路径：不上屏原文
    ['EXDEV: cross-device link, rename', '<err.kind.other>'],
    ['failed to open D:\\Games\\Hearthstone\\x', '<err.kind.other>'],
    // 短码与宿主已本地化的中文原样留着
    ['HTTP 503', 'HTTP 503'],
    ['数据源返回空表', '数据源返回空表'],
    ['', ''],
  ];
  for (const [raw, want] of cases) assert.equal(userErrText(raw, t), want, raw);
  // 七个短因两种语言都有
  for (const kind of ['perm', 'busy', 'disk', 'timeout', 'net', 'missing', 'other']) {
    assert.ok(ZH[`err.kind.${kind}`], `zh-CN 缺 err.kind.${kind}`);
    assert.ok(EN[`err.kind.${kind}`], `en-US 缺 err.kind.${kind}`);
  }
});

test('IR2-E-35 残留（r8）：国服官网卡库兜底失败的宿主英文 Display 串换成短因，认不出的英文句子不上屏', async () => {
  const { cnFallbackErrText, userErrText } = await importRenderer<ErrTextModule>('ui/errText.js');
  const t = (key: string): string => `<${key}>`;
  // reqwest 的传输失败（无超时字样）按网络不可达认；带超时字样的仍是超时
  assert.equal(
    userErrText('error sending request for url (https://hs.blizzard.cn/action/cards/query)', t),
    '<err.kind.net>',
  );
  // hm_data::cards::cn_official::CnCardsError 的四种 Display
  const cases: [string, string][] = [
    [
      'cn cards request failed: error sending request for url (https://hs.blizzard.cn/action/cards/query)',
      '<err.kind.net>',
    ],
    [
      'cn cards request failed: error sending request for url (https://hs.blizzard.cn/x): operation timed out',
      '<err.kind.timeout>',
    ],
    ['cn cards request failed: HTTP 503', 'HTTP 503'],
    ['cn cards api returned code 1001: invalid params', '<status.net.cnReason.api>'],
    ['unexpected cn cards payload (missing data.list)', '<status.net.cnReason.payload>'],
    ['cn cards fallback paused after repeated failures', '<status.net.cnReason.paused>'],
    // 认不出的英文句子：通用说法，不上屏原文
    ['cn cards request failed: builder error: relative URL without a base', '<err.kind.other>'],
    // 宿主将来给了本地化文字：原样
    ['国服接口维护中', '国服接口维护中'],
    ['', ''],
  ];
  for (const [raw, want] of cases) assert.equal(cnFallbackErrText(raw, t), want, raw);
  for (const reason of ['paused', 'api', 'payload']) {
    const key = `status.net.cnReason.${reason}`;
    assert.ok(ZH[key] && EN[key], `缺 ${key}`);
  }
});

test('IR2-G-17：手动代理地址形状与 Rust sanitize_proxy_url 同口径', () => {
  for (const ok of [
    'http://127.0.0.1:7890',
    '127.0.0.1:7890 ',
    'socks5://127.0.0.1:1080',
    'socks4://proxy.lan:1080',
    'https://proxy.example.com',
    'http://user:pass@host:8080',
    'http://[::1]:8080',
  ])
    assert.equal(proxyUrlShapeValid(ok), true, ok);
  for (const bad of [
    '',
    '   ',
    'ftp://h',
    'socks6://h',
    'http://',
    'http://host:99999',
    'http://bad host:80',
    `http://${'x'.repeat(600)}`,
  ])
    assert.equal(proxyUrlShapeValid(bad), false, bad);
  // 代理地址行挂「手动指定」依赖类（跟随系统 / 不使用代理时灰掉禁用）
  const row = SETTING_ROWS.find((r) => r.id === 'set-proxy-url');
  assert.match(row?.rowClass ?? '', /\bdep-proxy-manual\b/);
});

test('IR2-G-20：设置行说明 ≤60 字（生成行 + index.html 手写行）；超出的细节有「更多说明」键且两种语言都在', async () => {
  const long: string[] = [];
  const check = (key: string, where: string): void => {
    const zh = ZH[key] ?? '';
    assert.ok(zh, `zh-CN 缺 ${key}`);
    assert.ok(EN[key], `en-US 缺 ${key}`);
    if (chars(zh) > 60) long.push(`${key}（${where}，${chars(zh)} 字）`);
  };
  for (const row of SETTING_ROWS) {
    if (!row.hintKey) continue;
    check(row.hintKey, 'settingsMeta');
    if (row.hintTipKey) {
      assert.ok(ZH[row.hintTipKey], `zh-CN 缺 ${row.hintTipKey}`);
      assert.ok(EN[row.hintTipKey], `en-US 缺 ${row.hintTipKey}`);
    }
  }
  // NEW-ui-flow-02：此前只扫 SETTING_ROWS，index.html 手写的设置行（专家模式开关、数据与备份）不在范围——
  // settings.uiModeHint 70 字就是从这个盲区漏过门禁的。生成器宿主在 hostBodyHtml 里是空的，这里扫到的只有手写行
  await withDom(hostBodyHtml('index'), ({ document }) => {
    const hints = [...document.querySelectorAll('#tab-settings .setting-row .hnt[data-i18n]')];
    const keys = hints.map((h) => h.getAttribute('data-i18n') ?? '');
    assert.ok(
      keys.includes('settings.uiModeHint') && keys.includes('settings.dataBackupHint'),
      `手写设置行扫描不全（${keys.join(', ')}），扫描不作数`,
    );
    for (const key of keys) check(key, 'index.html');
    // 手写行的「更多说明」ⓘ：键两种语言都在；专家模式开关那一行的细节进了 ⓘ
    const more = [...document.querySelectorAll('#tab-settings .setting-row .hnt-more')];
    for (const btn of more) {
      const key = btn.getAttribute('data-i18n-tip') ?? '';
      assert.ok(ZH[key] && EN[key], `手写行 ⓘ 的键缺文案：${key || '(空)'}`);
      assert.equal(btn.getAttribute('data-i18n-aria'), key, `${key}：读屏读不到同一段说明`);
    }
    assert.equal(
      document.querySelector('[data-ui-mode-row] .hnt-more')?.getAttribute('data-i18n-tip'),
      'settings.uiModeHintMore',
      '专家模式开关的细节没有进「更多说明」',
    );
  });
  assert.deepEqual(long, [], '这些设置行说明超过 60 字：');
});

test('IR2-G-20：确认框 / 状态行 / 设置说明不再列内部文件名（.json / WAL / journal）', () => {
  // 状态行一律不露内部文件名（r8：status.net.slow 仍写 cloud-endpoints.json，按「状态行不含 .json」扫全部 status.* 键）
  const statusKeys = Object.keys(ZH).filter((k) => k.startsWith('status.'));
  assert.ok(statusKeys.length > 50, `只扫到 ${statusKeys.length} 个 status.* 键，扫描不作数`);
  assert.ok(statusKeys.includes('status.net.slow'));
  for (const key of [
    'modal.clearMatches.body',
    'settings.clearMatchesHint1',
    'settings.clearMatchesHint2',
    'status.pendingMatchesDetail',
    'settings.streamer.twitchOauthHint',
    'settings.cloudStatsHint',
    ...statusKeys,
  ]) {
    for (const [lang, dict] of [
      ['zh-CN', ZH],
      ['en-US', EN],
    ] as const) {
      const text = dict[key] ?? '';
      assert.ok(text, `${lang} 缺 ${key}`);
      assert.doesNotMatch(text, /\.json|\bWAL\b|journal/i, `${lang} ${key}：${text}`);
    }
  }
  // 清除确认仍要说清「先备份、失败回滚」（domI18n 的既有口径）
  assert.match(ZH['modal.clearMatches.body']!, /备份/);
  assert.match(ZH['modal.clearMatches.body']!, /回滚/);
});

test('IR2-G-20：带「实验」角标的行，标签里不再重复「实验性」', () => {
  const rows = SETTING_ROWS.filter((r) => r.badgeKey && r.labelKey);
  assert.ok(rows.length > 0, '前提：至少一行带角标');
  for (const row of rows) {
    for (const dict of [ZH, EN]) {
      const lbl = dict[row.labelKey!] ?? '';
      const badge = dict[row.badgeKey!] ?? '';
      assert.ok(lbl && badge);
      assert.ok(
        !lbl.toLowerCase().includes(badge.toLowerCase()),
        `标签「${lbl}」又写了「${badge}」`,
      );
    }
  }
});

test('IR2-G-20：一次性提示按字数停留（≥ 字数 × 60 ms），悬浮层锁定说明走它', () => {
  assert.equal(readingMs('短句', 2600), 2600);
  assert.equal(readingMs('字'.repeat(89), 2600), 89 * 60);
  const hint = ZH['tools.lockHint']!;
  assert.ok(readingMs(hint, 2600) >= chars(hint) * 60);
  const src = read('src/renderer/src/overlay.ts');
  assert.match(src, /readingMs\(hint, 2600\)/, '锁定说明仍固定停 2.6 s');
  assert.doesNotMatch(src, /t\('tools\.lockHint'\), 2600\)/);
});

test('IR2-E-34：「逐条显示出牌」与「场面复盘（日志重放）」命名与图标可区分', () => {
  assert.match(ZH['matches.replay']!, /出牌/);
  assert.match(ZH['matches.boardReplay.open']!, /日志/);
  assert.match(EN['matches.replay']!, /play/i);
  assert.match(EN['matches.boardReplay.open']!, /log/i);
  const board = read('src/renderer/src/appMatches/boardReplay.ts');
  assert.doesNotMatch(board, /icon:\s*'i-play'/, '场面复盘仍与出牌回放同用 ▷ 图标');
  assert.match(read('src/renderer/src/appMatches/replay.ts'), /replayButton\('i-play'/);
});

test('r13 b2-09：refresh-cards / restore-data 失败信封里的宿主短因与 TS userErrText 同口径（Rust 用例的同一组原文）', async () => {
  const { userErrText } = await importRenderer<ErrTextModule>('ui/errText.js');
  const t = (key: string): string => `<${key}>`;
  // 左列逐字取自 hm-app `ipc/cards.rs` `refresh_reply_carries_the_short_reason_of_a_failed_download` 与
  // `ipc/data.rs` `restore_write_failure_carries_the_short_reason`（后者是 FsError 的 Display：`{op} {path} 失败：{io}`）
  const cases: [string, string][] = [
    [
      'error sending request for url (https://api.hearthstonejson.com/v1/latest/zhCN/cards.json): dns error',
      '<err.kind.net>',
    ],
    ['HTTP 503', 'HTTP 503'],
    ['weird failure at C:\\cards\\x.json', '<err.kind.other>'],
    ['rename /ud/.restore-staging/matches.json 失败：permission denied', '<err.kind.perm>'],
    ['rename /ud/backup/arena.json 失败：timed out', '<err.kind.timeout>'],
    ['rename C:\\Users\\x\\AppData\\matches.json 失败：other error', '<err.kind.other>'],
  ];
  for (const [raw, want] of cases) assert.equal(userErrText(raw, t), want, raw);
});
