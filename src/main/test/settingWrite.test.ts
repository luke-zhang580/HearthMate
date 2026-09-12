import test from 'node:test';
import assert from 'node:assert/strict';
import {
  beginSettingWrite,
  createSettingWriteBook,
  finishSettingWrite,
  settingWriteFingerprint,
} from '../../shared/settingWrite.js';

test('设置写回：失败只回退最新请求，乱序旧失败不覆盖新值', () => {
  const book = createSettingWriteBook();
  const first = beginSettingWrite(book, 'autoDetect', false);
  assert.equal(book.pending.get('autoDetect'), false);
  const second = beginSettingWrite(book, 'autoDetect', true);
  assert.equal(book.pending.get('autoDetect'), true);
  assert.equal(finishSettingWrite(book, 'autoDetect', first, false, 'disk'), 'stale');
  assert.equal(book.pending.get('autoDetect'), true);
  assert.equal(book.errors.has('autoDetect'), false);
  assert.equal(finishSettingWrite(book, 'autoDetect', second, false, 'disk'), 'fail');
  assert.equal(book.pending.has('autoDetect'), false);
  assert.equal(book.errors.get('autoDetect'), 'disk');
  const ok = beginSettingWrite(book, 'autoDetect', true);
  assert.equal(book.errors.has('autoDetect'), false);
  assert.equal(finishSettingWrite(book, 'autoDetect', ok, true), 'ok');
  assert.equal(book.errors.has('autoDetect'), false);
  assert.match(settingWriteFingerprint(book), /"p":\[\]/);
});
