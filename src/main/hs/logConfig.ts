import * as fs from 'node:fs';
import * as path from 'node:path';

/**
 * 确保 %LOCALAPPDATA%\Blizzard\Hearthstone\log.config 打开了我们需要的日志开关。
 * 该文件被修改后需要重启炉石客户端才会生效。
 */

const REQUIRED: Record<string, Record<string, string>> = {
  Power: { LogLevel: '1', FilePrinting: 'true', ConsolePrinting: 'false', ScreenPrinting: 'false', Verbose: 'true' },
  Decks: { LogLevel: '1', FilePrinting: 'true', ConsolePrinting: 'false', ScreenPrinting: 'false', Verbose: 'false' },
  LoadingScreen: {
    LogLevel: '1',
    FilePrinting: 'true',
    ConsolePrinting: 'false',
    ScreenPrinting: 'false',
    Verbose: 'true',
  },
  Arena: { LogLevel: '1', FilePrinting: 'true', ConsolePrinting: 'false', ScreenPrinting: 'false', Verbose: 'true' },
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
      if (existing === undefined || existing.toLowerCase() !== v.toLowerCase()) {
        if (k === 'LogLevel' && existing !== undefined) continue; // 保留用户已有的 LogLevel
        sec.set(k, v);
        changed = true;
      }
    }
  }

  if (changed) {
    const out: string[] = [];
    for (const [section, keys] of sections) {
      out.push(`[${section}]`);
      for (const [k, v] of keys) out.push(`${k}=${v}`);
      out.push('');
    }
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, out.join('\r\n'));
  }
  return { path: file, changed };
}
