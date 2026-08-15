import test from 'node:test';
import assert from 'node:assert/strict';
import {
  MAX_IPC_DECK_TEXT,
  MAX_IPC_FILTER_STR,
  MAX_IPC_NOTE,
  MAX_IPC_PAGE_LIMIT,
  MAX_SHARE_IMAGE_CHARS,
  SHARE_PNG_PREFIX,
  parseArenaModePayload,
  parseCardId,
  parseDeckLibSave,
  parseDeckLibUpdate,
  parseDeckText,
  parseMatchFilter,
  parseMatchNotePayload,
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
  assert.deepEqual(parseMatchFilter(undefined), { gameType: '', myClass: '', result: '' });
  assert.deepEqual(parseMatchFilter('GT_RANKED'), { gameType: '', myClass: '', result: '' });
  assert.deepEqual(parseMatchFilter({ gameType: 'GT_RANKED', myClass: 'MAGE', result: 'WON' }), {
    gameType: 'GT_RANKED',
    myClass: 'MAGE',
    result: 'WON',
  });
  assert.equal(parseMatchFilter({ result: 'DRAW' }).result, '');
  assert.equal(parseMatchFilter({ gameType: 'x'.repeat(200) }).gameType.length, MAX_IPC_FILTER_STR);
});

test('parseMatchPageQuery：缺省 offset/limit；非法数字回退', () => {
  assert.deepEqual(parseMatchPageQuery(null), {
    gameType: '',
    myClass: '',
    result: '',
    offset: 0,
    limit: 500,
  });
  const q = parseMatchPageQuery({ offset: 20, limit: 50, result: 'LOST' });
  assert.equal(q.offset, 20);
  assert.equal(q.limit, 50);
  assert.equal(q.result, 'LOST');
  assert.equal(parseMatchPageQuery({ offset: 'nope' }).offset, 0);
  assert.equal(parseMatchPageQuery({ offset: -8, limit: 0 }).offset, 0);
  assert.equal(parseMatchPageQuery({ offset: -8, limit: 0 }).limit, 1);
  assert.equal(parseMatchPageQuery({ limit: 1e9 }).limit, MAX_IPC_PAGE_LIMIT);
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
  assert.equal(parseShareImageDataUrl(`${SHARE_PNG_PREFIX}${'a'.repeat(MAX_SHARE_IMAGE_CHARS)}`), null);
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
  assert.equal(shareImageRejectReason({ parsed: null, empty: true, width: 1, height: 1 }), 'baddata');
  assert.equal(shareImageRejectReason({ parsed: 'x', empty: true, width: 1, height: 1 }), 'baddata');
  assert.equal(shareImageRejectReason({ parsed: 'x', empty: false, width: 0, height: 1 }), 'baddata');
  assert.equal(shareImageRejectReason({ parsed: 'x', empty: false, width: 10, height: 10 }), undefined);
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
});
