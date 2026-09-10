import * as path from 'node:path';
import { readTextFileWithRetry, writeFileAtomic } from '../fsSafe';

/**
 * 确保 %LOCALAPPDATA%\Blizzard\Hearthstone\log.config 打开了我们需要的日志开关。
 * 该文件被修改后需要重启炉石客户端才会生效。
 */

const REQUIRED: Record<string, Record<string, string>> = {
  Power: {
    LogLevel: '1',
    FilePrinting: 'true',
    ConsolePrinting: 'false',
    ScreenPrinting: 'false',
    Verbose: 'true',
  },
  Decks: {
    LogLevel: '1',
    FilePrinting: 'true',
    ConsolePrinting: 'false',
    ScreenPrinting: 'false',
    Verbose: 'false',
  },
  LoadingScreen: {
    LogLevel: '1',
    FilePrinting: 'true',
    ConsolePrinting: 'false',
    ScreenPrinting: 'false',
    Verbose: 'true',
  },
  Arena: {
    LogLevel: '1',
    FilePrinting: 'true',
    ConsolePrinting: 'false',
    ScreenPrinting: 'false',
    Verbose: 'true',
  },
};

export function logConfigPath(localAppData: string): string {
  return path.join(localAppData, 'Blizzard', 'Hearthstone', 'log.config');
}

/**
 * 行内编辑而非整档重生成（L-04）：注释、空行、未知 section / 键、文件前段的孤儿键原样保留，
 * 只改动需要修正的 `key=value` 行；缺失的键插到该 section 最后一个键行之后，缺失的 section 追加到文件尾。
 * 读取失败（非 ENOENT）直接抛出（L-05）：绝不能把读不到当空文件，否则用户原有的
 * `[Zone]` `[FullScreenFX]` 等 section 会被"补齐"成只剩我们需要的四个。调用方（bootEnv）
 * 捕获后写入 logConfigError 透出到状态页。
 */
export function ensureLogConfig(localAppData: string): { path: string; changed: boolean } {
  const file = logConfigPath(localAppData);
  let text: string;
  try {
    text = readTextFileWithRetry(file);
  } catch (err) {
    // ENOENT = 首次生成；其它错误（EACCES / EIO / EISDIR）必须中止
    if ((err as NodeJS.ErrnoException).code !== 'ENOENT') throw err;
    text = '';
  }
  const edited = editLogConfigText(text);
  if (edited.changed) writeFileAtomic(file, edited.text);
  return { path: file, changed: edited.changed };
}

interface ConfigLine {
  text: string;
  section: string | null;
  key: string | null;
}

/**
 * 纯函数：对 log.config 文本做最小行内修正，返回新文本与是否有改动。
 * 行尾风格跟随原文（首个换行是 CRLF 则全用 CRLF，否则 LF；空文件用 CRLF），
 * 末尾换行的有无也保持原样。
 */
export function editLogConfigText(text: string): { text: string; changed: boolean } {
  const eol = text.includes('\r\n') || !text.includes('\n') ? '\r\n' : '\n';
  const hadTrailingNewline = /\r?\n$/.test(text);
  const rawLines = text === '' ? [] : text.split(/\r?\n/);
  if (hadTrailingNewline) rawLines.pop();

  const lines: ConfigLine[] = [];
  let section: string | null = null;
  for (const raw of rawLines) {
    const s = raw.trim();
    const sm = /^\[(.+)\]$/.exec(s);
    if (sm) {
      section = sm[1];
      lines.push({ text: raw, section, key: null });
      continue;
    }
    const kv = /^(\w+)\s*=\s*(.+)$/.exec(s);
    lines.push({ text: raw, section, key: kv && section !== null ? kv[1] : null });
  }

  let changed = false;
  for (const [name, keys] of Object.entries(REQUIRED)) {
    const headerIdx = lines.findIndex(
      (l) => l.key === null && l.section === name && /^\s*\[/.test(l.text),
    );
    if (headerIdx < 0) {
      // 缺整个 section：追加到文件尾（前面留一个空行分隔）
      if (lines.length && lines[lines.length - 1].text.trim() !== '') {
        lines.push({ text: '', section: null, key: null });
      }
      lines.push({ text: `[${name}]`, section: name, key: null });
      for (const [k, v] of Object.entries(keys))
        lines.push({ text: `${k}=${v}`, section: name, key: k });
      changed = true;
      continue;
    }
    for (const [k, v] of Object.entries(keys)) {
      const idx = lines.findIndex((l) => l.section === name && l.key === k);
      if (idx >= 0) {
        const existing = /^\s*\w+\s*=\s*(.+)$/.exec(lines[idx].text.trim())?.[1] ?? '';
        // 大小写不敏感比较（true/True 均可）
        if (existing.toLowerCase() === v.toLowerCase()) continue;
        if (k === 'LogLevel') {
          // 保留用户配置的更高 LogLevel；低于所需最小值（如 0=静默无日志）或非数字时强制提升
          const level = Number(existing);
          if (Number.isFinite(level) && level >= Number(v)) continue;
        }
        lines[idx] = { text: `${k}=${v}`, section: name, key: k };
        changed = true;
        continue;
      }
      // 缺键：插到该 section（最后一次出现）最后一个键行之后；无键行则紧跟 section 头
      let insertAt = -1;
      for (let i = lines.length - 1; i >= 0; i--) {
        const l = lines[i];
        if (l.section !== name) continue;
        if (l.key !== null || /^\s*\[/.test(l.text)) {
          insertAt = i + 1;
          break;
        }
      }
      if (insertAt < 0) insertAt = headerIdx + 1;
      lines.splice(insertAt, 0, { text: `${k}=${v}`, section: name, key: k });
      changed = true;
    }
  }

  if (!changed) return { text, changed: false };
  const out = lines.map((l) => l.text).join(eol) + (hadTrailingNewline || text === '' ? eol : '');
  return { text: out, changed: true };
}

/** 日志配置失败文案截断后下发，避免超长异常塞进 AppState */
export function clipLogConfigError(err: unknown, max = 300): string {
  const msg = err instanceof Error ? err.message : String(err);
  return msg.slice(0, max);
}

export const LOG_CONFIG_NO_LOCALAPPDATA = 'LOCALAPPDATA unavailable';

export function logConfigHasLocalAppData(localAppData: string | undefined): localAppData is string {
  return !!localAppData;
}

export function logConfigShouldEnsure(smoke: boolean): boolean {
  return !smoke;
}
