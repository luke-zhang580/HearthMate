import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  clipLogConfigError,
  editLogConfigText,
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

test('L-04 ensureLogConfig：行内替换——注释 / 空行 / 未知 section / 孤儿键原样保留，只改需要的行', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-logcfg-'));
  const file = logConfigPath(dir);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const original = [
    '; 用户自己的注释',
    'OrphanKey=1', // 首个 section 之前的孤儿键：不得并入任何 section
    '',
    '[Zone]',
    'LogLevel=1',
    'FilePrinting=true',
    '',
    '[Power]',
    'LogLevel=1',
    'FilePrinting=false', // 需要改的行
    '# Power 段内注释',
    'ConsolePrinting=false',
    'ScreenPrinting=false',
    '',
    '[FullScreenFX]',
    'LogLevel=1',
    '',
  ].join('\r\n');
  fs.writeFileSync(file, original);
  const res = ensureLogConfig(dir);
  assert.equal(res.changed, true);
  const text = fs.readFileSync(file, 'utf8');
  const lines = text.split('\r\n');
  assert.equal(lines[0], '; 用户自己的注释');
  assert.equal(lines[1], 'OrphanKey=1', '孤儿键留在原位');
  assert.ok(text.includes('[Zone]\r\nLogLevel=1\r\nFilePrinting=true\r\n'), '用户 section 原样');
  assert.ok(text.includes('[FullScreenFX]\r\nLogLevel=1'), '用户 section 原样');
  assert.ok(text.includes('# Power 段内注释'), 'section 内注释保留');
  const power = sectionOf(text, 'Power');
  assert.equal(power.get('FilePrinting'), 'true', '只把需要的行改掉');
  assert.equal(power.get('Verbose'), 'true', '缺键补在该 section 内');
  const powerIdx = lines.indexOf('[Power]');
  const verboseIdx = lines.indexOf('Verbose=true');
  const fxIdx = lines.indexOf('[FullScreenFX]');
  assert.ok(powerIdx < verboseIdx && verboseIdx < fxIdx, '补的键落在 Power 段内');
  assert.equal(sectionOf(text, 'Zone').has('Verbose'), false, '不污染其它 section');
  for (const sec of ['Decks', 'LoadingScreen', 'Arena']) {
    assert.equal(sectionOf(text, sec).get('FilePrinting'), 'true', `${sec} 追加到文件尾`);
  }
  // 第二遍无改动、文本逐字不变
  assert.equal(ensureLogConfig(dir).changed, false);
  assert.equal(fs.readFileSync(file, 'utf8'), text);
});

test('editLogConfigText：行尾风格与末尾换行跟随原文；空文本用 CRLF', () => {
  const lf = editLogConfigText(
    '[Power]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n[Decks]\nLogLevel=1\n',
  );
  assert.equal(lf.changed, true);
  assert.ok(!lf.text.includes('\r\n'), 'LF 原文保持 LF');
  assert.ok(lf.text.endsWith('\n'));
  assert.equal(sectionOf(lf.text, 'Decks').get('FilePrinting'), 'true');
  const noTrailing = editLogConfigText('[Power]\r\nLogLevel=1');
  assert.ok(!noTrailing.text.endsWith('\n'), '原文无末尾换行则不加');
  const empty = editLogConfigText('');
  assert.ok(empty.text.startsWith('[Power]\r\n'));
  assert.ok(empty.text.endsWith('\r\n'));
  const fine = editLogConfigText(empty.text);
  assert.equal(fine.changed, false);
  assert.equal(fine.text, empty.text);
});

test('L-05 ensureLogConfig：读失败（非 ENOENT）中止并抛出，绝不把读不到当空文件覆盖用户配置', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-logcfg-'));
  const file = logConfigPath(dir);
  // 把 log.config 位置做成目录：readFileSync 抛 EISDIR（非 ENOENT）
  fs.mkdirSync(file, { recursive: true });
  assert.throws(
    () => ensureLogConfig(dir),
    (err: NodeJS.ErrnoException) => err.code === 'EISDIR',
  );
  assert.ok(fs.statSync(file).isDirectory(), '未做任何写入');
  assert.equal(
    fs.readdirSync(path.dirname(file)).some((n) => n.includes('.tmp')),
    false,
  );
});
