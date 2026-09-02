import * as fs from 'node:fs';
import * as path from 'node:path';
import { writeFileAtomic } from '../fsSafe';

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

export function ensureLogConfig(localAppData: string): { path: string; changed: boolean } {
  const file = logConfigPath(localAppData);
  let text = '';
  try {
    text = fs.readFileSync(file, 'utf8');
  } catch {
    text = '';
  }

  // 解析为 section -> key -> value
  const sections = new Map<string, Map<string, string>>();
  let cur: Map<string, string> | null = null;
  for (const line of text.split(/\r?\n/)) {
    const s = line.trim();
    const sm = /^\[(.+)\]$/.exec(s);
    if (sm) {
      cur = sections.get(sm[1]) ?? new Map();
      sections.set(sm[1], cur);
      continue;
    }
    const kv = /^(\w+)\s*=\s*(.+)$/.exec(s);
    if (kv && cur) cur.set(kv[1], kv[2]);
  }

  let changed = false;
  for (const [section, keys] of Object.entries(REQUIRED)) {
    let sec = sections.get(section);
    if (!sec) {
      sec = new Map();
      sections.set(section, sec);
      changed = true;
    }
    for (const [k, v] of Object.entries(keys)) {
      const existing = sec.get(k);
      // 大小写不敏感比较（true/True 均可）
      if (existing !== undefined && existing.toLowerCase() === v.toLowerCase()) continue;
      if (k === 'LogLevel' && existing !== undefined) {
        // 保留用户配置的更高 LogLevel；但低于所需最小值（如 0=静默无日志）或非数字时强制提升
        const cur = Number(existing);
        if (Number.isFinite(cur) && cur >= Number(v)) continue;
      }
      sec.set(k, v);
      changed = true;
    }
  }

  if (changed) {
    const out: string[] = [];
    for (const [section, keys] of sections) {
      out.push(`[${section}]`);
      for (const [k, v] of keys) out.push(`${k}=${v}`);
      out.push('');
    }
    writeFileAtomic(file, out.join('\r\n'));
  }
  return { path: file, changed };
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
