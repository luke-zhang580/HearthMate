/**
 * 渲染层共用的纯函数（无 node / 宿主 API / DOM 依赖）。
 * 本目录以 ESM 单独编译到 dist/shared（测试树为 .test-dist/shared）：渲染层原生
 * import；CommonJS 的主进程经 Node ≥22.12 的 require(esm) 同步加载。
 */

/** 法力费用分桶：0-1 → 0，2..6 → 1..5，7+ → 6 */
export function costBucketIndex(cost: number): number {
  const c = Math.max(0, Math.floor(cost));
  if (c <= 1) return 0;
  if (c >= 7) return 6;
  return c - 1;
}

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

/** 下载进度的精确字节数；不换算 MB，避免把四舍五入值冒充真实进度。 */
export function formatByteCount(bytes: number, locale?: string): string {
  const value = Number.isFinite(bytes) ? Math.max(0, Math.floor(bytes)) : 0;
  return `${new Intl.NumberFormat(locale).format(value)} B`;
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
