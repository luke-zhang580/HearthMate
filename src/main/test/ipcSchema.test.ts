import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  IPC_CHANNEL_POLICY,
  applyIpcChannelArgs,
  applyIpcValidators,
  ipcForbidden,
  ipcOkApplied,
  ipcSenderAllowed,
  ipcSenderIsMain,
  MAX_IPC_DECK_TEXT,
  MAX_IPC_FILTER_STR,
  MAX_IPC_NAME,
  MAX_IPC_NOTE,
  MAX_IPC_PAGE_LIMIT,
  MAX_SHARE_IMAGE_CHARS,
  SHARE_PNG_PREFIX,
  parseArenaModePayload,
  parseCardId,
  parseDeckLibSave,
  parseDeckLibUpdate,
  parseDeckText,
  parseCsvExportOpts,
  parseMatchFilter,
  parseCardSearch,
  parseDeckStatsQuery,
  parseHeroClass,
  parseMatchKey,
  parseReplayExportOpts,
  parseMatchNotePayload,
  MAX_IPC_MATCH_KEY,
  parseMatchPageQuery,
  parseOverlayIgnore,
  parsePremium,
  parseShareImageDataUrl,
  shareImageSizeOk,
  sharePngDefaultName,
  sharePngSaveDialogOpts,
  MATCHES_CSV_DEFAULT_NAME,
  matchesCsvSaveDialogOpts,
  saveDialogFilePath,
  openDialogDir,
  ipcCaughtError,
  ipcOk,
  ipcErr,
  ipcImportResult,
  ipcCanceled,
  ipcSavedPath,
  ipcBadData,
  ipcOkFlag,
  ipcOkOrNotFound,
  ipcOpenDirResult,
  ipcBadCode,
  ipcNoDeck,
  ipcInvalid,
  ipcNotFound,
  ipcUnavailable,
  ipcWrite,
  ipcPayloadParsed,
  ipcNonEmpty,
  ipcHasDeckCode,
  shareImageRejectReason,
} from '../ipcSchema';

test('parseMatchFilter：只放行 WON/LOST/TIED，超长截断，非对象回空', () => {
  assert.deepEqual(parseMatchFilter(undefined), {
    gameType: '',
    myClass: '',
    result: '',
    oppName: '',
    formatType: '',
    month: '',
    oppClass: '',
    note: '',
    coinPlay: '',
    duration: '',
  });
  assert.deepEqual(parseMatchFilter('GT_RANKED'), {
    gameType: '',
    myClass: '',
    result: '',
    oppName: '',
    formatType: '',
    month: '',
    oppClass: '',
    note: '',
    coinPlay: '',
    duration: '',
  });
  assert.deepEqual(parseMatchFilter({ gameType: 'GT_RANKED', myClass: 'MAGE', result: 'WON' }), {
    gameType: 'GT_RANKED',
    myClass: 'MAGE',
    result: 'WON',
    oppName: '',
    formatType: '',
    month: '',
    oppClass: '',
    note: '',
    coinPlay: '',
    duration: '',
  });
  assert.equal(parseMatchFilter({ result: 'DRAW' }).result, '');
  assert.equal(parseMatchFilter({ gameType: 'x'.repeat(200) }).gameType.length, MAX_IPC_FILTER_STR);
  assert.equal(parseMatchFilter({ oppName: '  Foo#1  ' }).oppName, 'Foo#1');
});

test('parseMatchPageQuery：缺省 offset/limit；非法数字回退', () => {
  assert.deepEqual(parseMatchPageQuery(null), {
    gameType: '',
    myClass: '',
    result: '',
    oppName: '',
    formatType: '',
    month: '',
    oppClass: '',
    note: '',
    coinPlay: '',
    duration: '',
    offset: 0,
    limit: 500,
    before: '',
  });
  assert.equal(parseMatchFilter({ month: '2026-08', formatType: 'FT_STANDARD' }).month, '2026-08');
  assert.equal(parseMatchFilter({ month: 'nope' }).month, '');
  const q = parseMatchPageQuery({ offset: 20, limit: 50, result: 'LOST' });
  assert.equal(q.offset, 20);
  assert.equal(q.limit, 50);
  assert.equal(q.result, 'LOST');
  assert.equal(parseMatchPageQuery({ offset: 'nope' }).offset, 0);
  assert.equal(parseMatchPageQuery({ offset: -8, limit: 0 }).offset, 0);
  assert.equal(parseMatchPageQuery({ offset: -8, limit: 0 }).limit, 1);
  assert.equal(parseMatchPageQuery({ limit: 1e9 }).limit, MAX_IPC_PAGE_LIMIT);
  // R-28 游标：字符串 trim + 长度上限，非字符串回退空串（= 只按 offset）
  assert.equal(parseMatchPageQuery({ before: ' source:abc ' }).before, 'source:abc');
  assert.equal(parseMatchPageQuery({ before: 42 }).before, '');
  assert.equal(parseMatchPageQuery({ before: 'k'.repeat(1000) }).before.length, 128);
});

test('parseCardSearch：字符串与对象；非法职业/费用丢弃', () => {
  assert.deepEqual(parseCardSearch('  fire  '), {
    query: 'fire',
    cardClass: '',
    rarity: '',
    type: '',
    cost: '',
    format: 0,
  });
  assert.deepEqual(
    parseCardSearch({ query: 'bolt', cardClass: 'mage', rarity: 'rare', type: 'spell', cost: '3' }),
    { query: 'bolt', cardClass: 'MAGE', rarity: 'RARE', type: 'SPELL', cost: '3', format: 0 },
  );
  assert.equal(parseCardSearch({ cardClass: 'pirate', cost: '9', rarity: 'gold' }).cardClass, '');
  assert.equal(parseCardSearch({ cost: '7+' }).cost, '7+');
  assert.equal(parseMatchFilter({ coinPlay: 'play' }).coinPlay, 'play');
  assert.equal(parseMatchFilter({ coinPlay: 'first' }).coinPlay, '');
  assert.equal(parseMatchFilter({ duration: 'short' }).duration, 'short');
  assert.equal(parseMatchFilter({ duration: 'hour' }).duration, '');
});

test('parseArenaModePayload / parseMatchNotePayload / parseCardId / parsePremium', () => {
  assert.equal(parseArenaModePayload({ runId: 'abc', mode: 'wild' }), null);
  assert.deepEqual(parseArenaModePayload({ runId: 'abc', mode: 'underground' }), {
    runId: 'abc',
    mode: 'underground',
  });
  assert.equal(parseMatchNotePayload({ key: '', note: 'hi' }), null);
  const note = parseMatchNotePayload({ key: 'source:x', note: 'n'.repeat(MAX_IPC_NOTE + 10) });
  assert.equal(note?.key, 'source:x');
  assert.equal(note?.note.length, MAX_IPC_NOTE);
  assert.equal(parseCardId('  CORE_CS2_029  '), 'CORE_CS2_029');
  assert.equal(parseCardId(12), '');
  assert.equal(parsePremium(1), 1);
  assert.equal(parsePremium(0), undefined);
  assert.equal(parsePremium('1'), undefined);
});

test('parseDeckLibSave / parseDeckLibUpdate：白名单字段，拒绝非对象', () => {
  assert.equal(parseDeckLibSave(null), null);
  assert.equal(parseDeckLibSave({ name: 'x' }), null);
  const saved = parseDeckLibSave({
    name: '  快攻  ',
    code: 'AAEB',
    tags: ['a', 1, 'b'.repeat(200)],
    notes: 'memo',
    extra: true,
  });
  assert.equal(saved?.name, '快攻');
  assert.equal(saved?.code, 'AAEB');
  assert.deepEqual(saved?.tags, ['a', 'b'.repeat(100)]);
  assert.equal(saved?.notes, 'memo');

  assert.equal(parseDeckLibUpdate({ patch: { name: 'x' } }), null);
  const upd = parseDeckLibUpdate({
    id: 'id1',
    patch: { name: 'n', createdAt: 1, tags: ['t'] },
  });
  assert.deepEqual(upd, { id: 'id1', patch: { name: 'n', tags: ['t'] } });
});

test('parseShareImageDataUrl：仅 PNG data URL 且有上限；parseDeckText 截断', () => {
  assert.equal(parseShareImageDataUrl('data:image/jpeg;base64,xx'), null);
  const ok = `${SHARE_PNG_PREFIX}AAAA`;
  assert.equal(parseShareImageDataUrl(ok), ok);
  assert.equal(
    parseShareImageDataUrl(`${SHARE_PNG_PREFIX}${'a'.repeat(MAX_SHARE_IMAGE_CHARS)}`),
    null,
  );
  assert.equal(parseDeckText('x'.repeat(MAX_IPC_DECK_TEXT + 8)).length, 256 * 1024);
});

test('shareImageSizeOk / sharePngDefaultName：边长与像素上限；非法日期无后缀', () => {
  assert.equal(shareImageSizeOk(1, 1), true);
  assert.equal(shareImageSizeOk(8192, 8192), false);
  assert.equal(shareImageSizeOk(8000, 4000), true);
  assert.equal(shareImageSizeOk(8001, 4000), false);
  assert.equal(shareImageSizeOk(0, 10), false);
  assert.equal(shareImageSizeOk(8193, 1), false);
  assert.equal(sharePngDefaultName('2026-08-15T06:13:00.000Z'), 'hearthmate-share-2026-08-15.png');
  assert.equal(sharePngDefaultName('nope'), 'hearthmate-share.png');
  assert.deepEqual(sharePngSaveDialogOpts('2026-08-15T06:13:00.000Z'), {
    defaultPath: 'hearthmate-share-2026-08-15.png',
    filters: [{ name: 'PNG', extensions: ['png'] }],
  });
  assert.equal(
    shareImageRejectReason({ parsed: null, empty: true, width: 1, height: 1 }),
    'baddata',
  );
  assert.equal(
    shareImageRejectReason({ parsed: 'x', empty: true, width: 1, height: 1 }),
    'baddata',
  );
  assert.equal(
    shareImageRejectReason({ parsed: 'x', empty: false, width: 0, height: 1 }),
    'baddata',
  );
  assert.equal(
    shareImageRejectReason({ parsed: 'x', empty: false, width: 10, height: 10 }),
    undefined,
  );
});

test('parseOverlayIgnore：仅严格 true 开启，字符串/1 不误开', () => {
  assert.equal(parseOverlayIgnore(true), true);
  assert.equal(parseOverlayIgnore(false), false);
  assert.equal(parseOverlayIgnore(undefined), false);
  assert.equal(parseOverlayIgnore('false'), false);
  assert.equal(parseOverlayIgnore('true'), false);
  assert.equal(parseOverlayIgnore(1), false);
});

test('saveDialogFilePath / openDialogDir / ipcCaughtError', () => {
  assert.equal(MATCHES_CSV_DEFAULT_NAME, 'hearthmate-matches.csv');
  assert.deepEqual(matchesCsvSaveDialogOpts(), {
    defaultPath: 'hearthmate-matches.csv',
    filters: [{ name: 'CSV', extensions: ['csv'] }],
  });
  assert.equal(saveDialogFilePath({ canceled: true, filePath: 'a.csv' }), undefined);
  assert.equal(saveDialogFilePath({ canceled: false, filePath: '' }), undefined);
  assert.equal(saveDialogFilePath({ canceled: false, filePath: 'a.csv' }), 'a.csv');
  assert.equal(openDialogDir({ canceled: true, filePaths: ['D:\\b'] }), undefined);
  assert.equal(openDialogDir({ canceled: false, filePaths: [] }), undefined);
  assert.equal(openDialogDir({ canceled: false, filePaths: ['D:\\b'] }), 'D:\\b');
  assert.equal(ipcCaughtError(new Error('boom')), 'boom');
  assert.equal(ipcCaughtError('nope'), 'error');
  assert.deepEqual(ipcOk(), { ok: true, error: null });
  assert.deepEqual(ipcOkApplied(), { ok: true, error: null });
  assert.deepEqual(ipcOkApplied(['syncTray']), {
    ok: true,
    error: null,
    applyErrors: ['syncTray'],
  });
  assert.deepEqual(ipcErr('invalid'), { ok: false, error: 'invalid' });
  assert.deepEqual(ipcErr('write'), { ok: false, error: 'write' });
  assert.deepEqual(ipcImportResult(undefined), { ok: true, error: undefined });
  assert.deepEqual(ipcImportResult('badcode'), { ok: false, error: 'badcode' });
  assert.deepEqual(ipcImportResult(null), { ok: true, error: null });
  assert.deepEqual(ipcCanceled(), { ok: false, error: 'cancel' });
  assert.deepEqual(ipcSavedPath('a.csv'), { ok: true, path: 'a.csv' });
  assert.deepEqual(ipcBadData(), { ok: false, error: 'baddata' });
  assert.deepEqual(ipcOkFlag(false), { ok: false, error: null });
  assert.deepEqual(ipcOkOrNotFound({ id: 'd1' }), { ok: true, error: null });
  assert.deepEqual(ipcOkOrNotFound(null), { ok: false, error: 'notfound' });
  assert.deepEqual(ipcOkOrNotFound(undefined), { ok: false, error: 'notfound' });
  assert.deepEqual(ipcBadCode(), { ok: false, error: 'badcode' });
  assert.deepEqual(ipcNoDeck(), { ok: false, error: 'nodeck' });
  assert.deepEqual(ipcInvalid(), { ok: false, error: 'invalid' });
  assert.deepEqual(ipcNotFound(), { ok: false, error: 'notfound' });
  assert.deepEqual(ipcUnavailable(), { ok: false, error: 'unavailable' });
  assert.deepEqual(ipcWrite(), { ok: false, error: 'write' });
  assert.equal(ipcPayloadParsed({ runId: 'a' }), true);
  assert.equal(ipcPayloadParsed(null), false);
  assert.equal(ipcNonEmpty('x'), true);
  assert.equal(ipcNonEmpty(''), false);
  assert.equal(ipcHasDeckCode({ code: 'AAE' }), true);
  assert.equal(ipcHasDeckCode({ code: '' }), false);
  assert.equal(ipcHasDeckCode(null), false);
  assert.deepEqual(ipcOpenDirResult(true), { ok: true });
  assert.deepEqual(ipcOpenDirResult(false), { ok: false });
  assert.deepEqual(ipcOpenDirResult(false, 'Failed to open'), {
    ok: false,
    error: 'Failed to open',
  });
});

/* ---------------- IPC 通道策略表（P1-7 sender ACL / P1-11 校验器登记） ---------------- */

/** 编译产物在 .test-dist/main/test 下，回溯三层到仓库根读源码 */
const REPO_ROOT = path.join(__dirname, '..', '..', '..');

/** 宽化后的表视图：测试按 string 键遍历（源类型是字面量键的冻结表） */
const POLICY: Record<
  string,
  { kind: 'handle' | 'on'; roles: readonly string[]; validators: 'none' | readonly unknown[] }
> = IPC_CHANNEL_POLICY;

function extractChannels(source: string, fnName: string): string[] {
  const re = new RegExp(`\\b${fnName}\\(\\s*'([^']+)'`, 'g');
  return [...source.matchAll(re)].map((m) => m[1]);
}

function channelsWithRole(role: string): string[] {
  return Object.entries(POLICY)
    .filter(([, p]) => p.roles.includes(role))
    .map(([c]) => c)
    .sort();
}

test('IPC_CHANNEL_POLICY：每通道有角色声明、校验器登记或显式 none（54 handle + 1 on）', () => {
  const entries = Object.entries(POLICY);
  for (const [channel, policy] of entries) {
    assert.ok(policy.kind === 'handle' || policy.kind === 'on', `${channel} kind 非法`);
    assert.ok(Array.isArray(policy.roles) && policy.roles.length > 0, `${channel} 缺角色声明`);
    for (const role of policy.roles) {
      assert.ok(
        role === 'main' || role === 'overlay' || role === 'extra',
        `${channel} 非法角色 ${role}`,
      );
    }
    if (policy.validators !== 'none') {
      assert.ok(
        Array.isArray(policy.validators) && policy.validators.length > 0,
        `${channel} 校验器登记为空（无入参请显式 'none'）`,
      );
      for (const v of policy.validators) {
        assert.equal(typeof v, 'function', `${channel} 校验器必须是函数`);
      }
    }
  }
  // 与 REVIEW 2.3 核实口径一致；新增通道时更新计数并补齐登记（防拍脑袋绕过）
  // UI 升级（FINAL-SPEC v1.1）新增 7 条：皮肤文件面 4 + 悬浮层桥 3
  // D4 归档可查 +1（get-archive-summary）；M1/M8 +2（export-diagnostics、restore-data）；U4/U7 +2（recheck-log-config、decode-deck）
  assert.equal(entries.filter(([, p]) => p.kind === 'handle').length, 54);
  assert.equal(entries.filter(([, p]) => p.kind === 'on').length, 1);
});

test('main.ts：IPC 注册全部走 handleIpc/onIpc，且通道集合与策略表一致（防新增漏登记）', () => {
  const mainSrc = fs.readFileSync(path.join(REPO_ROOT, 'src', 'main', 'main.ts'), 'utf8');
  const handlersSrc = fs.readFileSync(
    path.join(REPO_ROOT, 'src', 'main', 'mainIpcHandlers.ts'),
    'utf8',
  );
  const src = `${mainSrc}\n${handlersSrc}`;
  assert.match(mainSrc, /from '\.\/mainIpcHandlers'/);
  assert.match(mainSrc, /registerAppIpc\(/);
  assert.doesNotMatch(mainSrc, /handleIpc\(/);
  // 不允许绕过包装函数用字面量通道名直接注册（包装函数内部以变量注册，不会命中本正则）
  assert.equal(
    /ipcMain\.(handle|on)\(\s*['"`]/.test(src),
    false,
    '发现绕过 handleIpc/onIpc 的直接 ipcMain 注册',
  );
  const handles = extractChannels(src, 'handleIpc');
  const ons = extractChannels(src, 'onIpc');
  assert.equal(new Set(handles).size, handles.length, 'handleIpc 重复注册同一通道');
  const tableHandles = Object.entries(POLICY)
    .filter(([, p]) => p.kind === 'handle')
    .map(([c]) => c);
  const tableOns = Object.entries(POLICY)
    .filter(([, p]) => p.kind === 'on')
    .map(([c]) => c);
  assert.deepEqual([...handles].sort(), [...tableHandles].sort());
  assert.deepEqual([...ons].sort(), [...tableOns].sort());
});

test('preload 暴露面与角色授权一致：overlay/extra 仅拿到 preload-overlay 的最小通道集', () => {
  const invokeRe = /ipcRenderer\.(?:invoke|send)\(\s*'([^']+)'/g;
  const overlaySrc = fs.readFileSync(
    path.join(REPO_ROOT, 'src', 'main', 'preload-overlay.ts'),
    'utf8',
  );
  const mainSrc = fs.readFileSync(path.join(REPO_ROOT, 'src', 'main', 'preload.ts'), 'utf8');
  const overlayChannels = [...new Set([...overlaySrc.matchAll(invokeRe)].map((m) => m[1]))].sort();
  const mainChannels = [...new Set([...mainSrc.matchAll(invokeRe)].map((m) => m[1]))].sort();

  // preload 调用的每个通道都必须已登记且授权对应角色（extra 面板复用 preload-overlay.ts）
  for (const ch of overlayChannels) {
    const policy = POLICY[ch];
    assert.ok(policy, `preload-overlay 通道 ${ch} 未在策略表登记`);
    assert.ok(policy.roles.includes('overlay'), `${ch} 未授权 overlay`);
    assert.ok(policy.roles.includes('extra'), `${ch} 未授权 extra`);
  }
  for (const ch of mainChannels) {
    const policy = POLICY[ch];
    assert.ok(policy, `preload 通道 ${ch} 未在策略表登记`);
    assert.ok(policy.roles.includes('main'), `${ch} 未授权 main`);
  }

  // 反向锁定（白名单最小化）：授权 overlay/extra 的通道不得超出 preload-overlay 实际暴露面
  assert.deepEqual(channelsWithRole('overlay'), overlayChannels);
  assert.deepEqual(channelsWithRole('extra'), overlayChannels);

  // 特权面（密钥 / 文件对话框 / 导出备份 / 库 CRUD / 语言）永远只有主窗口
  for (const ch of [
    'get-http-overlay-url',
    'rotate-http-overlay-token',
    'backup-data',
    'clear-matches',
    'export-matches-csv',
    'save-share-image',
    'set-lang',
    'deck-lib-save',
    'deck-lib-update',
    'deck-lib-delete',
    'open-logs-dir',
    'open-backups-dir',
  ]) {
    assert.deepEqual([...POLICY[ch].roles], ['main'], ch);
  }
});

test('applyIpcChannelArgs：登记了 validator 的通道即使 handler 不自调也会净化/拒绝', () => {
  // 模拟 handler 完全不调 validator，只回传入参——包装层必须先净化
  const passThrough = (payload: unknown) => payload;
  const dirtySetting = {
    overlayEnabled: 'yes',
    overlayScale: 1.2,
    nosuchkey: true,
    settingsVersion: 99,
  };
  const cleaned = applyIpcChannelArgs('set-setting', [dirtySetting]);
  assert.deepEqual(passThrough(cleaned[0]), { overlayScale: 1.2 });
  const twice = applyIpcChannelArgs('set-setting', cleaned);
  assert.deepEqual(twice[0], cleaned[0]);

  const rejected = applyIpcChannelArgs('set-arena-mode', [{ runId: 'abc', mode: 'wild' }]);
  assert.equal(passThrough(rejected[0]), null);

  const details = applyIpcChannelArgs('get-card-details', ['  CORE_CS2_029  ', '1']);
  assert.deepEqual(details, ['CORE_CS2_029', undefined]);
});

test('applyIpcChannelArgs：未登记 validator 的通道入参原样（浅拷贝数组）', () => {
  const dirty = { evil: 1, keep: 'x' };
  const out = applyIpcChannelArgs('get-state', [dirty, 42]);
  assert.equal(out.length, 2);
  assert.equal(out[0], dirty);
  assert.equal(out[1], 42);
  assert.notEqual(out, [dirty, 42]);
  assert.deepEqual(applyIpcValidators('none', [dirty]), [dirty]);
});

test('mainIpc.ts：handleIpc/onIpc ACL 通过后强制 applyIpcChannelArgs', () => {
  const ipcSrc = fs.readFileSync(path.join(REPO_ROOT, 'src', 'main', 'mainIpc.ts'), 'utf8');
  assert.match(ipcSrc, /applyIpcChannelArgs\(channel,\s*args\)/);
  assert.match(ipcSrc, /return handler\(event, \.\.\.applyIpcChannelArgs/);
  assert.match(ipcSrc, /listener\(event, \.\.\.applyIpcChannelArgs/);
});

test('ipcSenderAllowed / ipcSenderIsMain / ipcForbidden：未登记角色一律拒绝', () => {
  assert.equal(ipcSenderAllowed('main', ['main']), true);
  assert.equal(ipcSenderAllowed('overlay', ['main']), false);
  assert.equal(ipcSenderAllowed('extra', ['overlay', 'extra']), true);
  assert.equal(ipcSenderAllowed(undefined, ['main', 'overlay', 'extra']), false);
  assert.equal(ipcSenderIsMain('main'), true);
  assert.equal(ipcSenderIsMain('overlay'), false);
  assert.equal(ipcSenderIsMain('extra'), false);
  assert.equal(ipcSenderIsMain(undefined), false);
  assert.deepEqual(ipcForbidden(), { ok: false, error: 'forbidden' });
});

test('parseMatchKey：三条对局键通道共用 128 上限与 trim（M-21）', () => {
  assert.equal(MAX_IPC_MATCH_KEY, 128);
  assert.equal(
    parseMatchKey('  1700000000000:GT_RANKED:MAGE:ROGUE:WON  '),
    '1700000000000:GT_RANKED:MAGE:ROGUE:WON',
  );
  assert.equal(parseMatchKey(42), '');
  assert.equal(parseMatchKey('k'.repeat(300)).length, MAX_IPC_MATCH_KEY);
  assert.equal(parseMatchNotePayload({ key: ' k ', note: 'n' })?.key, 'k');
  assert.deepEqual(POLICY['import-opp-from-match'].validators, [parseMatchKey]);
  assert.deepEqual(POLICY['export-match-replay'].validators, [parseReplayExportOpts]);
  assert.deepEqual(POLICY['set-match-note'].validators, [parseMatchNotePayload]);
});

test('导出隐私选项只接受显式 true，缺省一律不保留真实名称', () => {
  assert.deepEqual(parseCsvExportOpts(undefined), {
    includeArchived: false,
    preserveRealNames: false,
  });
  assert.equal(parseCsvExportOpts({ preserveRealNames: 'true' }).preserveRealNames, false);
  assert.equal(parseCsvExportOpts({ preserveRealNames: true }).preserveRealNames, true);
  assert.deepEqual(parseReplayExportOpts(' legacy '), {
    key: 'legacy',
    preserveRealNames: false,
  });
  assert.deepEqual(parseReplayExportOpts({ key: ' k ', preserveRealNames: true }), {
    key: 'k',
    preserveRealNames: true,
  });
});

test('mainIpcHandlers：语言只有一条路（set-lang 与 set-setting{lang} 共用）；分享图先存后覆盖剪贴板；浮动 Promise 有 catch（源码锁）', () => {
  const src = fs.readFileSync(path.join(REPO_ROOT, 'src', 'main', 'mainIpcHandlers.ts'), 'utf8');
  // M-06 / M-07
  assert.match(
    src,
    /handleIpc\('set-lang'[\s\S]*?try \{[\s\S]*?host\.ctx\.settings\.set\(\{ lang: safe \}\)[\s\S]*?return ipcOkApplied\(/,
  );
  assert.match(src, /settingsPatchHasKey\(patch, 'lang'\)[\s\S]*?applyLanguage\(host, safe\)/);
  assert.match(
    src,
    /const persist = host\.ctx\.tracker\.flushPersistence\(\);[\s\S]*?if \(!persist\.ok\)/,
  );
  assert.match(src, /runClearMatchesAfterFlush\(/);
  assert.match(src, /flush: \(\) => host\.ctx\.tracker\.flushPersistence\(\)/);
  assert.match(src, /skinBgUniqueDest\(/);
  assert.match(src, /BACKUP_USER_DATA_TREES/);
  assert.equal(
    (src.match(/host\.ctx\.i18n\.load\(/g) ?? []).length,
    1,
    'i18n.load 只在 applyLanguage 内',
  );
  const applyFn = src.slice(
    src.indexOf('function applyLanguage'),
    src.indexOf("handleIpc('import-deck'"),
  );
  assert.doesNotMatch(applyFn, /settings\.set/, '语言副作用不再二次写盘');
  // M-15：save-share-image 里 showSaveDialog 必须先于 clipboard.writeImage
  const share = src.slice(src.indexOf("handleIpc('save-share-image'"));
  assert.ok(share.indexOf('showSaveDialog') < share.indexOf('clipboard.writeImage'));
  // M-20：不再有 `void x.then(...)` 无 catch 的浮动 Promise
  assert.doesNotMatch(src, /void host\.ctx\.cardsDb[\s\S]*?\.then\(/);
  assert.match(src, /refreshRelated\([\s\S]*?\.catch\(/);
  // M-17：按所有权拆分的注册函数（registerBgIpc 只读 tracker 快照注入模拟内核）
  for (const fn of [
    'registerCoreIpc',
    'registerDeckIpc',
    'registerMatchIpc',
    'registerArenaIpc',
    'registerCardIpc',
    'registerShellIpc',
    'registerExportIpc',
  ]) {
    assert.match(src, new RegExp(`function ${fn}\\(host: MainIpcHost\\): void`), fn);
    assert.match(src, new RegExp(`  ${fn}\\(host\\);`), `${fn} 未被 registerAppIpc 调用`);
  }
  assert.match(src, /function registerBgIpc\(host: MainIpcHost\): void/);
  assert.match(src, / {2}registerBgIpc\(host\);/, 'registerBgIpc 未被 registerAppIpc 调用');
  // M-08：读接口不再暗写赛季缓存
  assert.doesNotMatch(src, /arenaSeasonCache/);
});

test('parseHeroClass / parseDeckStatsQuery：组卡职业与卡组统计入参', () => {
  assert.equal(parseHeroClass('mage'), 'MAGE');
  assert.equal(parseHeroClass({ cardClass: 'WARRIOR' }), 'WARRIOR');
  assert.equal(parseHeroClass('NEUTRAL'), '');
  assert.equal(parseHeroClass(''), '');
  assert.equal(parseHeroClass({ klass: 'PRIEST' }), 'PRIEST');
  assert.deepEqual(parseDeckStatsQuery({ deckCode: '  AAEB  ' }), {
    deckCode: 'AAEB',
    deckName: '',
  });
  // U8：卡组名进入入参，与 deckCode 同样 trim + 截断；字符串写法仍只给卡组码
  assert.deepEqual(parseDeckStatsQuery({ deckCode: 'AAEB', deckName: '  快攻猎  ' }), {
    deckCode: 'AAEB',
    deckName: '快攻猎',
  });
  assert.equal(
    parseDeckStatsQuery({ deckCode: 'AAEB', deckName: 'x'.repeat(MAX_IPC_NAME + 50) }).deckName
      .length,
    MAX_IPC_NAME,
  );
  assert.deepEqual(parseDeckStatsQuery({ deckCode: 'AAEB', deckName: { evil: 1 } }), {
    deckCode: 'AAEB',
    deckName: '',
  });
  assert.deepEqual(parseDeckStatsQuery('AAEB'), { deckCode: 'AAEB', deckName: '' });
  assert.deepEqual(parseDeckStatsQuery(null), { deckCode: '', deckName: '' });
  assert.equal(applyIpcChannelArgs('hero-dbf-for-class', ['mage'])[0], 'MAGE');
  assert.deepEqual(applyIpcChannelArgs('get-deck-stats', [{ deckCode: ' X ' }])[0], {
    deckCode: 'X',
    deckName: '',
  });
});
