/**
 * 分享图：离屏 canvas 绘制 900×500（逻辑像素）战绩卡，按 SHARE_SCALE 倍出图。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt } from '../shared/i18n.js';
import { tEnum } from '../shared/format.js';
import { isBattlegroundsType } from '../../../shared/matches.js';
import {
  bgBucketFromRecords,
  bgPlaceHeadline,
  isBattlegroundsDuoType,
  summaryBgGames,
  wlMatches,
} from '../../../shared/matchInsights.js';
import { bgHeadlineSub } from './charts.js';
import { wlOf, monthKey } from './filters.js';
import { cssVarColor } from './ui.js';

/**
 * 分享图调色板（§5.5）：从 `getComputedStyle(:root)` 读 `--hm-base / --hm-text /
 * --hm-accent / --hm-ok / --hm-err`，换肤后分享图跟着变；读不到（无 CSS / 测试环境）
 * 回退到原来的硬编码值。
 */
/** 出图倍率（UI-20）：1x 在高分屏与聊天软件缩略图里发糊；画布 ×2，坐标系仍按 900×500 写 */
export const SHARE_SCALE = 2;
/** 逻辑尺寸 */
export const SHARE_W = 900;
export const SHARE_H = 500;

/** 系统字体栈：读 `--hm-font`（与界面同源，不再在这里写死三套不同的栈） */
const FONT_FALLBACK =
  '-apple-system, "SF Pro Text", "Segoe UI Variable Text", "Segoe UI", "PingFang SC", "Microsoft YaHei UI", sans-serif';
function shareFont(): string {
  return cssVarColor('--hm-font', FONT_FALLBACK);
}

/**
 * 胜率条的颜色（UI-20，与 wrTone / 规范 §3.6 同阈值同口径）：≥56 ok / <45 err / 其余
 * **text-2**——中档是「无结论」，不是强调，规范里是灰，原先误用了 accent。
 */
export function shareRateColor(
  rate: number,
  palette: { ok: string; err: string; muted: string },
): string {
  return rate >= 56 ? palette.ok : rate < 45 ? palette.err : palette.muted;
}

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

/**
 * 离屏 canvas 绘制 900×500 战绩分享图（底色/强调色跟随当前皮肤）。
 *
 * IR-H2-04（用户拍板：战棋拆出总胜负）：场次 / 胜率 / 分职业 / 月度趋势只算非战棋局（摘要同口径，
 * 本地回退先滤掉战棋）；有战棋局时右上另起一块写战棋场均名次 + 前四率（只打 Duo 时写前二率）与样本局数。
 * 只有战棋局时胜负两块写「—」。
 */
export function buildShareImageDataUrl(recs: MatchRecord[], summary?: MatchSummary): string {
  const W = SHARE_W;
  const H = SHARE_H;
  const canvas = document.createElement('canvas');
  canvas.width = W * SHARE_SCALE;
  canvas.height = H * SHARE_SCALE;
  const ctx = canvas.getContext('2d')!;
  // 之后一律按逻辑像素画，倍率只在这里出现一次
  ctx.scale(SHARE_SCALE, SHARE_SCALE);
  const palette = sharePalette();
  const font = shareFont();
  /** 字号 / 字重 + 界面同源字体栈 */
  const f = (size: number, weight = 400): string => `${weight} ${size}px ${font}`;
  const gold = palette.accent;
  const goldDim = palette.accentDim;
  const bg = palette.bg;
  const panel = palette.panel;
  const text = palette.text;
  const muted = palette.muted;

  // 背景
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, W, H);
  // 单线 1px 描边（原则 5 禁「双线框」，D1-20：原先是 3px 金框 + 1px 暗金内框）
  ctx.strokeStyle = goldDim;
  ctx.lineWidth = 1;
  ctx.strokeRect(12.5, 12.5, W - 25, H - 25);

  // 标题（§5.5：20/600）
  ctx.fillStyle = gold;
  ctx.font = f(20, 600);
  ctx.fillText('HearthMate', 48, 64);

  const wlRecs = wlMatches(recs);
  const local = wlOf(wlRecs);
  const w = summary?.w ?? local.w;
  const l = summary?.l ?? local.l;
  const tied = summary?.tied ?? local.tied;
  const total = summary?.total ?? local.total;
  const rate = w + l ? Math.round((w / (w + l)) * 100) : 0;
  // 战棋：摘要有就用摘要的两个桶（全量），否则按本地已加载记录现算（同 charts.ts 的回退口径）
  const bgRecs = recs.filter((m) => isBattlegroundsType(m.gameType));
  const bgGames = summary ? summaryBgGames(summary) : bgRecs.length;
  const localSolo = bgBucketFromRecords(
    bgRecs.filter((m) => !isBattlegroundsDuoType(m.gameType)),
    8,
  );
  const localDuo = bgBucketFromRecords(
    bgRecs.filter((m) => isBattlegroundsDuoType(m.gameType)),
    4,
  );
  const soloBucket = summary ? summary.bg : localSolo;
  const duoBucket = summary ? summary.bgDuo : localDuo;
  const bgHead = bgPlaceHeadline(soloBucket, duoBucket);
  const bgOnly = !total && bgGames > 0;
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
  // 日期范围（§5.5：12）
  ctx.fillStyle = muted;
  ctx.font = f(12);
  ctx.fillText(rangeText, 48, 90);

  // 大数字：场次 / 胜率
  ctx.fillStyle = panel;
  roundRect(ctx, 48, 120, 240, 110, 10);
  ctx.fill();
  ctx.strokeStyle = goldDim;
  ctx.stroke();
  ctx.fillStyle = muted;
  ctx.font = f(14);
  // 有战棋局时场次不含战棋，标签如实写明（IR-H2-04）
  ctx.fillText(t(bgGames > 0 ? 'share.gamesExclBg' : 'share.games'), 68, 148);
  // 两大数（§5.5：40/600）
  ctx.fillStyle = text;
  ctx.font = f(40, 600);
  ctx.fillText(bgOnly ? '—' : String(total), 68, 204);

  ctx.fillStyle = panel;
  roundRect(ctx, 308, 120, 240, 110, 10);
  ctx.fill();
  ctx.strokeStyle = goldDim;
  ctx.stroke();
  ctx.fillStyle = muted;
  ctx.font = f(14);
  ctx.fillText(t('share.winrate'), 328, 148);
  ctx.fillStyle = gold;
  ctx.font = f(40, 600);
  const rateText = bgOnly ? '—' : `${rate}%`;
  const rateWidth = ctx.measureText(rateText).width;
  ctx.fillText(rateText, 328, 204);
  if (!bgOnly) {
    ctx.fillStyle = muted;
    ctx.font = f(14);
    const record = tied ? `${w}-${l}-${tied}T` : `${w}-${l}`;
    ctx.fillText(record, 328 + rateWidth + 16, 204);
  }

  // 战棋块（IR-H2-04）：场均名次大数 + 前四率（Duo 前二率）· 样本局数；没有战棋局不画
  if (bgGames > 0) {
    ctx.fillStyle = panel;
    roundRect(ctx, 568, 120, 284, 110, 10);
    ctx.fill();
    ctx.strokeStyle = goldDim;
    ctx.stroke();
    ctx.fillStyle = muted;
    ctx.font = f(14);
    ctx.fillText(t(bgHead?.duo ? 'share.bgDuo' : 'share.bg'), 588, 148);
    ctx.fillStyle = text;
    ctx.font = f(40, 600);
    const avgText = bgHead ? bgHead.avg.toFixed(1) : '—';
    const avgWidth = ctx.measureText(avgText).width;
    ctx.fillText(avgText, 588, 204);
    if (bgHead) {
      ctx.fillStyle = muted;
      ctx.font = f(14);
      ctx.fillText(bgHeadlineSub(bgHead), 588 + avgWidth + 16, 204);
    }
  }

  // 只有战棋局：下半幅换成战棋内容（IR2-E-22）——此前「分职业胜率」「月度趋势」两块写「暂无对局数据」，
  // 与同图右上的「战棋场均名次 · 30 局」并存
  if (bgOnly) {
    const duo = !!bgHead?.duo;
    const bucket = (duo ? duoBucket : soloBucket) ?? (duo ? localDuo : localSolo);
    drawBgLowerHalf(
      ctx,
      {
        heroes: bucket.heroes,
        places: bucket.places ?? (duo ? localDuo : localSolo).places ?? [],
        duo,
      },
      { f, gold, text, muted, track: palette.track, ok: palette.ok, err: palette.err },
    );
    return canvas.toDataURL('image/png');
  }

  // 分职业胜率前 5
  ctx.fillStyle = gold;
  ctx.font = f(16, 600);
  ctx.fillText(t('share.byClass'), 48, 270);

  const localByClass: Record<string, MatchSummaryBucket> = Object.create(null) as Record<
    string,
    MatchSummaryBucket
  >;
  for (const m of wlRecs) {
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
    ctx.font = f(13);
    ctx.fillText(label, 48, y + 12);
    // 条背景
    ctx.fillStyle = palette.track;
    roundRect(ctx, 160, y, 280, 14, 4);
    ctx.fill();
    // 胜率填充
    if (st.rate > 0) {
      ctx.fillStyle = shareRateColor(st.rate, palette);
      roundRect(ctx, 160, y, Math.max(4, (280 * st.rate) / 100), 14, 4);
      ctx.fill();
    }
    ctx.fillStyle = muted;
    ctx.fillText(fmt('matches.barLine', { w: st.w, l: st.l, rate: st.rate }), 450, y + 12);
    y += 28;
  }
  if (!topClasses.length) {
    ctx.fillStyle = muted;
    ctx.font = f(13);
    ctx.fillText(t('share.noData'), 48, y + 12);
  }

  // 月度趋势迷你条
  ctx.fillStyle = gold;
  ctx.font = f(16, 600);
  ctx.fillText(t('share.trend'), 580, 270);

  const localByMonth: Record<string, MatchSummaryBucket> = Object.create(null) as Record<
    string,
    MatchSummaryBucket
  >;
  for (const m of wlRecs) {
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
    ctx.font = f(11);
    ctx.fillText(ym.slice(5), x + 4, baseY + 16);
  });
  if (!months.length) {
    ctx.fillStyle = muted;
    ctx.font = f(13);
    ctx.fillText(t('share.noData'), 580, 300);
  }

  return canvas.toDataURL('image/png');
}

/** 按像素宽度截断（末尾省略号）；measureText 量不出宽度时原样返回 */
function clipText(ctx: CanvasRenderingContext2D, s: string, maxW: number): string {
  if (!(ctx.measureText(s).width > maxW)) return s;
  let cut = s;
  while (cut.length > 1 && ctx.measureText(`${cut}…`).width > maxW) cut = cut.slice(0, -1);
  return `${cut}…`;
}

/**
 * 只有战棋局时的下半幅（IR2-E-22）：左「英雄 · 前四率（Duo 前二率）」按局数取前 5，条长 = 该率、
 * 行尾写场均名次与率；右名次墙（单人 8 档 / Duo 4 档，胜线之后的名次标红，与战绩页名次墙同口径）。
 */
function drawBgLowerHalf(
  ctx: CanvasRenderingContext2D,
  data: { heroes: MatchSummary['bg']['heroes']; places: readonly number[]; duo: boolean },
  p: {
    f: (size: number, weight?: number) => string;
    gold: string;
    text: string;
    muted: string;
    track: string;
    ok: string;
    err: string;
  },
): void {
  const { duo } = data;
  ctx.fillStyle = p.gold;
  ctx.font = p.f(16, 600);
  ctx.fillText(t(duo ? 'share.bgHeroesDuo' : 'share.bgHeroes'), 48, 270);
  const heroes = Object.values(data.heroes)
    .filter((h) => h.placeN > 0)
    .sort((a, b) => b.games - a.games)
    .slice(0, 5);
  let y = 292;
  for (const h of heroes) {
    const top = duo ? (h.top2 ?? 0) : h.top4;
    const rate = Math.round((top / h.placeN) * 100);
    ctx.fillStyle = p.text;
    ctx.font = p.f(13);
    ctx.fillText(clipText(ctx, h.name, 104), 48, y + 12);
    ctx.fillStyle = p.track;
    roundRect(ctx, 160, y, 280, 14, 4);
    ctx.fill();
    if (rate > 0) {
      // 过半即进前四 / 前二的多数：与胜率条同样绿 / 红两档，不设中档
      ctx.fillStyle = rate >= 50 ? p.ok : p.err;
      roundRect(ctx, 160, y, Math.max(4, (280 * rate) / 100), 14, 4);
      ctx.fill();
    }
    ctx.fillStyle = p.muted;
    ctx.fillText(
      fmt('share.bgHeroLine', { avg: (h.placeSum / h.placeN).toFixed(1), rate }),
      450,
      y + 12,
    );
    y += 28;
  }

  ctx.fillStyle = p.gold;
  ctx.font = p.f(16, 600);
  ctx.fillText(t('matches.bgPlaceWall'), 580, 270);
  const slots = duo ? 4 : 8;
  const winCut = duo ? 2 : 4;
  const counts = Array.from({ length: slots }, (_, i) => Math.max(0, data.places[i] ?? 0));
  const maxN = Math.max(1, ...counts);
  const barW = 26;
  const gap = 8;
  const baseY = 430;
  const maxH = 120;
  counts.forEach((n, i) => {
    const x = 580 + i * (barW + gap);
    const h = Math.max(4, Math.round((n / maxN) * maxH));
    ctx.fillStyle = p.track;
    roundRect(ctx, x, baseY - maxH, barW, maxH, 4);
    ctx.fill();
    if (n > 0) {
      ctx.fillStyle = i + 1 > winCut ? p.err : p.ok;
      roundRect(ctx, x, baseY - h, barW, h, 4);
      ctx.fill();
    }
    ctx.fillStyle = p.muted;
    ctx.font = p.f(11);
    ctx.fillText(String(i + 1), x + 9, baseY + 16);
  });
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
