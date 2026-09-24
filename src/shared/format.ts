/**
 * 渲染层共用的纯函数（无 node / 宿主 API / DOM 依赖）。
 * 本目录以 ESM 单独编译到 dist/shared（测试树为 .test-dist/shared）：渲染层原生
 * import；CommonJS 的主进程经 Node ≥22.12 的 require(esm) 同步加载。
 */

/** overlay 回合计时：满小时用 h:mm:ss，否则 m:ss（分钟不补零） */
export function formatMmSs(totalSec: number): string {
  const sec = Math.max(0, Math.floor(totalSec));
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  if (h > 0) return `${h}:${m.toString().padStart(2, '0')}:${s.toString().padStart(2, '0')}`;
  return `${m}:${s.toString().padStart(2, '0')}`;
}

/** 大样本压缩成 1.2k / 3.4M：舞台格 / 行内格子只有一两个字的余量（U9） */
export function compactCount(n: number): string {
  if (!Number.isFinite(n)) return '';
  const abs = Math.abs(n);
  if (abs >= 1_000_000) return `${(n / 1_000_000).toFixed(1).replace(/\.0$/, '')}M`;
  if (abs >= 1000) return `${(n / 1000).toFixed(1).replace(/\.0$/, '')}k`;
  return String(Math.round(n));
}

/** 字节单位阶梯（1024 进位） */
const BYTE_UNITS = ['KB', 'MB', 'GB', 'TB'] as const;

/**
 * 字节数 → 人类可读（IR-H2-11）：不足 1 KB 原样写「512 B」，其余按 KB / MB / GB 自动换单位、
 * 保留 1 位小数（「11.8 MB / 40.0 MB」）。此前恒输出「12,345,678 B」，八位数字加 B 不便读；
 * 百分比仍由调用方按真实字节算，四舍五入只影响显示。
 */
export function formatByteCount(bytes: number, locale?: string): string {
  const value = Number.isFinite(bytes) ? Math.max(0, Math.floor(bytes)) : 0;
  if (value < 1024) return `${new Intl.NumberFormat(locale).format(value)} B`;
  let n = value / 1024;
  let unit = 0;
  // 按「保留 1 位之后」判进位：1023.96 KB 应写成 1.0 MB，而不是 1,024.0 KB
  while (unit < BYTE_UNITS.length - 1 && Math.round(n * 10) / 10 >= 1024) {
    n /= 1024;
    unit += 1;
  }
  const text = new Intl.NumberFormat(locale, {
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  }).format(n);
  return `${text} ${BYTE_UNITS[unit]}`;
}

/** 把任意抛出值压成一行可读文案（渲染层致命提示 / 状态页用）；超长截断 */
export function errorText(err: unknown, max = 200): string {
  let text: string;
  if (err == null) text = '';
  else if (err instanceof Error) text = err.message || err.name || 'Error';
  else if (typeof err === 'string') text = err;
  else if (err && typeof err === 'object' && 'message' in err) {
    text = String((err as { message: unknown }).message);
  } else {
    try {
      text = JSON.stringify(err) ?? String(err);
    } catch {
      text = String(err);
    }
  }
  text = text.replace(/\s+/g, ' ').trim() || 'Unknown error';
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

/** 每个字符的阅读时长（ms）：中文约 17 字 / 秒，英文按字符计同样够读（IR2-G-20） */
const READING_MS_PER_CHAR = 60;

/**
 * 一次性提示该停留多久（IR2-G-20）：至少 `minMs`，长句按「字数 × 60 ms」放宽。
 * 此前悬浮层第一次点锁的 89 字说明只显示 2.6 s，读不完就没了。按码点计（`[...text]`），
 * 中文一个字算一个。
 */
export function readingMs(text: string, minMs: number): number {
  return Math.max(minMs, [...text].length * READING_MS_PER_CHAR);
}
