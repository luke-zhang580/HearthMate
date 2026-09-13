/**
 * 分享图：离屏 canvas 绘制 900×500 战绩卡。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt } from '../shared/i18n.js';
import { tEnum } from '../shared/format.js';
import { wlOf, monthKey } from './filters.js';
import { cssVarColor } from './ui.js';

/**
 * 分享图调色板（§5.5）：从 `getComputedStyle(:root)` 读 `--hm-base / --hm-text /
 * --hm-accent / --hm-ok / --hm-err`，换肤后分享图跟着变；读不到（无 CSS / 测试环境）
 * 回退到原来的硬编码值。
 */
function sharePalette(): {
  accent: string;
  accentDim: string;
  bg: string;
  panel: string;
  text: string;
  muted: string;
  track: string;
  ok: string;
  err: string;
} {
  const text = cssVarColor('--hm-text', '#f5f5f7');
  return {
    accent: cssVarColor('--hm-accent', '#0a84ff'),
    accentDim: cssVarColor('--hm-accent-hover', '#409cff'),
    bg: cssVarColor('--hm-base', '#1c1c1e'),
    panel: cssVarColor('--hm-surface-1', '#2c2c2e'),
    text,
    muted: cssVarColor('--hm-text-2', 'rgba(255, 255, 255, 0.6)'),
    track: cssVarColor('--hm-surface-3', '#3a3a3c'),
    ok: cssVarColor('--hm-ok', '#30d158'),
    err: cssVarColor('--hm-err', '#ff453a'),
  };
}

/** 离屏 canvas 绘制 900×500 战绩分享图（底色/强调色跟随当前皮肤） */
export function buildShareImageDataUrl(recs: MatchRecord[], summary?: MatchSummary): string {
  const W = 900;
  const H = 500;
  const canvas = document.createElement('canvas');
  canvas.width = W;
  canvas.height = H;
  const ctx = canvas.getContext('2d')!;
  const palette = sharePalette();
  const gold = palette.accent;
  const goldDim = palette.accentDim;
  const bg = palette.bg;
  const panel = palette.panel;
  const text = palette.text;
  const muted = palette.muted;

  // 背景
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, W, H);
  // 金色描边
  ctx.strokeStyle = gold;
  ctx.lineWidth = 3;
  ctx.strokeRect(12, 12, W - 24, H - 24);
  ctx.strokeStyle = goldDim;
  ctx.lineWidth = 1;
  ctx.strokeRect(20, 20, W - 40, H - 40);

  // 标题
  ctx.fillStyle = gold;
  ctx.font =
    'bold 36px -apple-system, "SF Pro Text", "Segoe UI Variable Text", "Segoe UI", "PingFang SC", "Microsoft YaHei UI", sans-serif';
  ctx.fillText('HearthMate', 48, 68);

  const local = wlOf(recs);
  const w = summary?.w ?? local.w;
  const l = summary?.l ?? local.l;
  const tied = summary?.tied ?? local.tied;
  const total = summary?.total ?? local.total;
  const rate = w + l ? Math.round((w / (w + l)) * 100) : 0;
  let rangeText = t('share.noData');
  const firstTs = summary?.firstTs;
  const lastTs = summary?.lastTs;
  if ((firstTs != null && lastTs != null) || recs.length) {
    const times =
      firstTs != null && lastTs != null
        ? [firstTs, lastTs]
        : recs.map((m) => m.ts).sort((a, b) => a - b);
    const fmtD = (ts: number) =>
      new Date(ts).toLocaleDateString(liveState()?.lang ?? 'zh-CN', {
        year: 'numeric',
        month: 'short',
        day: 'numeric',
      });
    rangeText = fmt('share.range', { from: fmtD(times[0]!), to: fmtD(times[times.length - 1]!) });
  }
  ctx.fillStyle = muted;
  ctx.font =
    '16px -apple-system, "SF Pro Text", "Segoe UI", "PingFang SC", "Microsoft YaHei UI", sans-serif';
  ctx.fillText(rangeText, 48, 98);

  // 大数字：场次 / 胜率
  ctx.fillStyle = panel;
  roundRect(ctx, 48, 120, 240, 110, 10);
  ctx.fill();
  ctx.strokeStyle = goldDim;
  ctx.stroke();
  ctx.fillStyle = muted;
  ctx.font = '14px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.games'), 68, 148);
  ctx.fillStyle = text;
  ctx.font = 'bold 48px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(String(total), 68, 204);

  ctx.fillStyle = panel;
  roundRect(ctx, 308, 120, 240, 110, 10);
  ctx.fill();
  ctx.strokeStyle = goldDim;
  ctx.stroke();
  ctx.fillStyle = muted;
  ctx.font = '14px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.winrate'), 328, 148);
  ctx.fillStyle = gold;
  ctx.font = 'bold 48px "Segoe UI", "Microsoft YaHei", sans-serif';
  const rateText = `${rate}%`;
  const rateWidth = ctx.measureText(rateText).width;
  ctx.fillText(rateText, 328, 204);
  ctx.fillStyle = muted;
  ctx.font = '14px "Segoe UI", "Microsoft YaHei", sans-serif';
  const record = tied ? `${w}-${l}-${tied}T` : `${w}-${l}`;
  ctx.fillText(record, 328 + rateWidth + 16, 204);

  // 分职业胜率前 5
  ctx.fillStyle = gold;
  ctx.font = 'bold 16px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.byClass'), 48, 270);

  const localByClass: Record<string, MatchSummaryBucket> = Object.create(null) as Record<
    string,
    MatchSummaryBucket
  >;
  for (const m of recs) {
    const k = m.myClass || '_';
    const bucket = (localByClass[k] ??= { w: 0, l: 0, tied: 0, total: 0 });
    bucket.total++;
    if (m.result === 'WON') bucket.w++;
    else if (m.result === 'LOST') bucket.l++;
    else if (m.result === 'TIED') bucket.tied++;
  }
  const topClasses = Object.entries(summary?.byClass ?? localByClass)
    .sort((a, b) => b[1].total - a[1].total)
    .slice(0, 5);
  let y = 292;
  for (const [klass, bucket] of topClasses) {
    const decided = bucket.w + bucket.l;
    const st = {
      w: bucket.w,
      l: bucket.l,
      rate: decided ? Math.round((bucket.w / decided) * 100) : 0,
    };
    const label = klass === '_' ? t('misc.unknown') : tEnum('class', klass);
    ctx.fillStyle = text;
    ctx.font = '13px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(label, 48, y + 12);
    // 条背景
    ctx.fillStyle = palette.track;
    roundRect(ctx, 160, y, 280, 14, 4);
    ctx.fill();
    // 胜率填充
    if (st.rate > 0) {
      // wrTone 同阈值（§3.6）：≥56 ok / <45 err / 其余 accent
      ctx.fillStyle = st.rate >= 56 ? palette.ok : st.rate < 45 ? palette.err : palette.accent;
      roundRect(ctx, 160, y, Math.max(4, (280 * st.rate) / 100), 14, 4);
      ctx.fill();
    }
    ctx.fillStyle = muted;
    ctx.fillText(fmt('matches.barLine', { w: st.w, l: st.l, rate: st.rate }), 450, y + 12);
    y += 28;
  }
  if (!topClasses.length) {
    ctx.fillStyle = muted;
    ctx.font = '13px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(t('share.noData'), 48, y + 12);
  }

  // 月度趋势迷你条
  ctx.fillStyle = gold;
  ctx.font = 'bold 16px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.trend'), 580, 270);

  const localByMonth: Record<string, MatchSummaryBucket> = Object.create(null) as Record<
    string,
    MatchSummaryBucket
  >;
  for (const m of recs) {
    const k = monthKey(m.ts);
    const bucket = (localByMonth[k] ??= { w: 0, l: 0, tied: 0, total: 0 });
    bucket.total++;
    if (m.result === 'WON') bucket.w++;
    else if (m.result === 'LOST') bucket.l++;
    else if (m.result === 'TIED') bucket.tied++;
  }
  const monthStats = summary?.months ?? localByMonth;
  const months = Object.keys(monthStats).sort().slice(-8);
  const maxN = Math.max(...months.map((k) => monthStats[k]!.total), 1);
  const barW = 28;
  const gap = 10;
  const baseX = 580;
  const baseY = 430;
  const maxH = 120;
  months.forEach((ym, i) => {
    const bucket = monthStats[ym]!;
    const decided = bucket.w + bucket.l;
    const rate = decided ? Math.round((bucket.w / decided) * 100) : 0;
    const h = Math.max(6, Math.round((bucket.total / maxN) * maxH));
    const x = baseX + i * (barW + gap);
    const barY = baseY - h;
    // 负部分（红）在下、胜部分（金）在上 —— 简化为整柱金色按胜率混合
    ctx.fillStyle = palette.track;
    roundRect(ctx, x, barY, barW, h, 4);
    ctx.fill();
    const winH = Math.round((h * rate) / 100);
    if (winH > 0) {
      ctx.fillStyle = palette.ok;
      roundRect(ctx, x, baseY - winH, barW, winH, 4);
      ctx.fill();
    }
    ctx.fillStyle = muted;
    ctx.font = '11px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(ym.slice(5), x + 4, baseY + 16);
  });
  if (!months.length) {
    ctx.fillStyle = muted;
    ctx.font = '13px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(t('share.noData'), 580, 300);
  }

  return canvas.toDataURL('image/png');
}

function roundRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): void {
  const rr = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + rr, y);
  ctx.arcTo(x + w, y, x + w, y + h, rr);
  ctx.arcTo(x + w, y + h, x, y + h, rr);
  ctx.arcTo(x, y + h, x, y, rr);
  ctx.arcTo(x, y, x + w, y, rr);
  ctx.closePath();
}
