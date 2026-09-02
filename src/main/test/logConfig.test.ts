import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  clipLogConfigError,
  ensureLogConfig,
  logConfigHasLocalAppData,
  logConfigPath,
  logConfigShouldEnsure,
  LOG_CONFIG_NO_LOCALAPPDATA,
} from '../hs/logConfig';

/** 取 log.config 文本中某 section 的键值表 */
function sectionOf(text: string, name: string): Map<string, string> {
  const out = new Map<string, string>();
  let inSection = false;
  for (const line of text.split(/\r?\n/)) {
    const s = line.trim();
    const sm = /^\[(.+)\]$/.exec(s);
    if (sm) {
      inSection = sm[1] === name;
      continue;
    }
    const kv = /^(\w+)\s*=\s*(.+)$/.exec(s);
    if (kv && inSection) out.set(kv[1], kv[2]);
  }
  return out;
}

test('ensureLogConfig: 空目录下创建完整配置', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-logcfg-'));
  const res = ensureLogConfig(dir);
  assert.equal(res.changed, true);
  const text = fs.readFileSync(logConfigPath(dir), 'utf8');
  for (const sec of ['Power', 'Decks', 'LoadingScreen', 'Arena']) {
    const kv = sectionOf(text, sec);
    assert.equal(kv.get('LogLevel'), '1', `${sec}.LogLevel`);
    assert.equal(kv.get('FilePrinting'), 'true', `${sec}.FilePrinting`);
  }
  // 已达标的配置再跑一遍不应改动
  assert.equal(ensureLogConfig(dir).changed, false);
});

test('ensureLogConfig: 保留用户更高的 LogLevel，强制提升低于最小值/非法值', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-logcfg-'));
  const file = logConfigPath(dir);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(
    file,
    [
      '[Power]',
      'LogLevel=0', // 用户误写为 0：静默无日志，必须强制提升
      'FilePrinting=true',
      'ConsolePrinting=false',
      'ScreenPrinting=false',
      'Verbose=true',
      '',
      '[Decks]',
      'LogLevel=4', // 用户主动调高：保留
      '',
      '[Arena]',
      'LogLevel=abc', // 非数字垃圾值：强制提升
      '',
    ].join('\r\n'),
  );

  const res = ensureLogConfig(dir);
  assert.equal(res.changed, true);
  const text = fs.readFileSync(file, 'utf8');
  assert.equal(sectionOf(text, 'Power').get('LogLevel'), '1', 'LogLevel=0 应被提升到 1');
  assert.equal(sectionOf(text, 'Decks').get('LogLevel'), '4', '更高的 LogLevel 应保留');
  assert.equal(sectionOf(text, 'Arena').get('LogLevel'), '1', '非法 LogLevel 应被修正');
  // 其余缺失键被补齐
  assert.equal(sectionOf(text, 'Decks').get('FilePrinting'), 'true');
  assert.equal(sectionOf(text, 'LoadingScreen').get('LogLevel'), '1');
});

test('clipLogConfigError：Error 与非 Error 都截到 300', () => {
  assert.equal(clipLogConfigError(new Error('boom')), 'boom');
  assert.equal(clipLogConfigError('plain'), 'plain');
  assert.equal(clipLogConfigError('x'.repeat(400)).length, 300);
  assert.equal(LOG_CONFIG_NO_LOCALAPPDATA, 'LOCALAPPDATA unavailable');
  assert.equal(logConfigHasLocalAppData(undefined), false);
  assert.equal(logConfigHasLocalAppData(''), false);
  assert.equal(logConfigHasLocalAppData('C:\\Users\\x\\AppData\\Local'), true);
  assert.equal(logConfigShouldEnsure(false), true);
  assert.equal(logConfigShouldEnsure(true), false);
});
