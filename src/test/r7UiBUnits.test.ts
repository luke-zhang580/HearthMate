/**
 * r7-ui-b 的纯函数 / 文案 / 源码口径用例（不起入口）。
 *
 * 覆盖：IR2-G-17（代理地址行的依赖）、IR2-G-20（设置行说明 ≤60 字、确认框 / 状态行不露内部文件名、带「实验」
 * 角标的标签不再写「实验性」、锁定说明按字数停留）、IR2-E-34（两个复盘入口的文案可区分）。
 *
 * r15（删 TS 主窗）：主窗专用的 IR2-E-35 / b2-09（`ui/errText.ts` 短因映射，4 例）随主窗删除——口径在宿主
 * （`hm_app::status_page` 的短因键、`ipc/{cards,data}.rs` 失败信封）与 hm-ui 读点的用例里；IR2-G-17 的地址形状改由
 * hm-ui `pages::settings::actions::tests::proxy_url_shape` 锁；设置行改读宿主行表（`settings_ui_schema().rows`，
 * 经 ts_contract 生成的对拍向量）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { EN, ZH } from './fixtures/entry';
import { CONTRACT_VECTORS } from '../shared/contract/vectors.js';
import type { SettingRowSchema } from '../shared/contract/index.js';
import { readingMs } from '../shared/format';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), 'utf8');
/** 按码点计字数（中文一个字算一个） */
const chars = (s: string): number => [...s].length;
/** 设置页行表：r15 起唯一来源是宿主 `settings_ui_schema().rows`（TS `settingsMeta.SETTING_ROWS` 随主窗删除） */
const SETTING_ROWS = (CONTRACT_VECTORS as unknown as { settingsUiRows: SettingRowSchema[] })
  .settingsUiRows;

test('IR2-G-17：代理地址行挂「手动指定」依赖（地址形状的口径锁在 hm-ui settings::actions::tests::proxy_url_shape）', () => {
  // 代理地址行挂「手动指定」依赖类（跟随系统 / 不使用代理时灰掉禁用）
  const row = SETTING_ROWS.find((r) => r.id === 'set-proxy-url');
  assert.ok(
    row?.deps.includes('dep-proxy-manual'),
    `#set-proxy-url 的依赖：${row?.deps.join(', ')}`,
  );
});

test('IR2-G-20：设置行说明 ≤60 字（宿主行表全部 76 行）；超出的细节有「更多说明」键且两种语言都在', () => {
  const long: string[] = [];
  const check = (key: string, where: string): void => {
    const zh = ZH[key] ?? '';
    assert.ok(zh, `zh-CN 缺 ${key}`);
    assert.ok(EN[key], `en-US 缺 ${key}`);
    if (chars(zh) > 60) long.push(`${key}（${where}，${chars(zh)} 字）`);
  };
  const keys: string[] = [];
  for (const row of SETTING_ROWS) {
    if (!row.hintKey) continue;
    keys.push(row.hintKey);
    check(row.hintKey, row.id);
    if (row.hintTipKey) {
      assert.ok(ZH[row.hintTipKey], `zh-CN 缺 ${row.hintTipKey}`);
      assert.ok(EN[row.hintTipKey], `en-US 缺 ${row.hintTipKey}`);
    }
  }
  // NEW-ui-flow-02：TS 时代 index.html 手写的设置行（专家模式开关、数据与备份）曾不在扫描面——settings.uiModeHint
  // 70 字就是从这个盲区漏过门禁的。r15 起行表只有宿主一份（含这两行），这里点名它们在扫描面内
  assert.ok(
    keys.includes('settings.uiModeHint') && keys.includes('settings.dataBackupHint'),
    `宿主行表扫描不全（${keys.join(', ')}），扫描不作数`,
  );
  // 专家模式开关那一行的细节进了「更多说明」ⓘ
  assert.equal(
    SETTING_ROWS.find((r) => r.id === 'set-ui-mode')?.hintTipKey,
    'settings.uiModeHintMore',
    '专家模式开关的细节没有进「更多说明」',
  );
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
  // 两个入口的图标锁原读 TS 主窗 appMatches/{boardReplay,replay}.ts，r15 随 TS 主窗删除；hm-ui 战绩页同样分图标
  // （pages/matches/{board_replay,replay}.rs），由 D2 截图对拍承接
});
