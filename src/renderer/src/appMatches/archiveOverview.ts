/**
 * 战绩页「归档概览」（r6-archive，IR2-D-05 / C2-11）：`get-archive-summary` 的摘要卡。
 *
 * - 数据：宿主只读归档按月聚合索引，回 `ArchiveSummaryReply`。`total` 含战棋；胜率、月份范围与
 *   按月胜负只算非战棋（IR-H2-04③：战棋按名次统计、不计胜负），战棋只出一个局数。
 * - 与「含归档」开关的关系：概览只描述归档本身，**不随筛选与范围开关变**——改筛选不重拉，
 *   战绩版本号（`matchesRevision`：新对局滚进归档、清除战绩）变了才重拉。
 * - 显隐：还没拉到或没有归档（`total` = 0）时整卡隐藏，不占位；只有战棋归档时不出胜率 / 月份两格，
 *   按月区换成一句说明。
 *
 * 自带一份小状态与指纹，不进战绩表指纹（与原型对阵矩阵同一做法）。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, fmtPlural } from '../shared/i18n.js';
import { setTip } from '../ui/tip.js';
import { renderBarSummary } from './charts.js';
import { host } from './state.js';
import { q } from './ui.js';

const ax = {
  data: null as ArchiveSummaryReply | null,
  /** 已拉取（或在途）的战绩版本号；null = 还没拉过，或上次失败、等下一次战绩重拉时再试 */
  fetchedRev: null as number | null,
  /** 拉取序号：丢弃乱序到达的旧结果 */
  seq: 0,
  /** 数据版本：每到一份新概览 +1，进渲染指纹 */
  rev: 0,
  lastFp: '',
};

/**
 * 回包 → 概览。形状不对（替身 / 旧宿主回了别的东西）返回 null，不让半截对象进渲染；
 * 只带原有 `total` / `months` 两键的旧形状按同口径补出派生字段（`months` 本就只算非战棋）。
 */
function normalizeArchiveSummary(raw: unknown): ArchiveSummaryReply | null {
  if (!raw || typeof raw !== 'object') return null;
  const r = raw as Partial<ArchiveSummaryReply>;
  const months = r.months;
  if (typeof r.total !== 'number' || !months || typeof months !== 'object') return null;
  const keys = Object.keys(months).sort();
  const nonBgTotal =
    typeof r.nonBgTotal === 'number'
      ? r.nonBgTotal
      : keys.reduce((sum, k) => sum + (months[k]?.total ?? 0), 0);
  return {
    total: r.total,
    months,
    nonBgTotal,
    bgTotal: typeof r.bgTotal === 'number' ? r.bgTotal : Math.max(0, r.total - nonBgTotal),
    firstMonth: r.firstMonth ?? keys[0],
    lastMonth: r.lastMonth ?? keys.at(-1),
  };
}

/**
 * 拉一份概览（战绩分页拉到之后调用）。同一战绩版本号只拉一次：筛选 / 范围变化会重拉分页，
 * 但归档没变，概览不跟着变。失败保留上一份，版本号记账作废，下一次战绩重拉时再试。
 */
export async function refreshArchiveSummary(): Promise<void> {
  const api = host?.api;
  // 独立面板窗 / 测试替身里没有这条桥：直接跳过
  if (!api || typeof api.getArchiveSummary !== 'function') return;
  const rev = liveState()?.matchesRevision ?? 0;
  if (ax.fetchedRev === rev) return;
  ax.fetchedRev = rev;
  const mySeq = ++ax.seq;
  try {
    const data = normalizeArchiveSummary(await api.getArchiveSummary());
    if (mySeq !== ax.seq) return;
    if (!data) {
      ax.fetchedRev = null;
      return;
    }
    ax.data = data;
    ax.rev++;
    renderArchiveOverview();
  } catch {
    // 瞬时 IPC 失败：保留上一份，下次战绩重拉时再问
    if (mySeq === ax.seq) ax.fetchedRev = null;
  }
}

/** `.metric.mini` 小格（与战棋总览同一结构，§5.5）；`tip` 给出完整口径句 */
function appendMiniMetric(parent: HTMLElement, label: string, value: string, tip = ''): void {
  const cell = document.createElement('div');
  cell.className = 'metric mini';
  const lab = document.createElement('div');
  lab.className = 'label';
  lab.textContent = label;
  const val = document.createElement('div');
  val.className = value === '—' ? 'value empty' : 'value';
  val.textContent = value;
  if (tip) setTip(val, tip);
  cell.append(lab, val);
  parent.append(cell);
}

/** 月份范围：同一个月只写一次 */
function monthRangeText(first: string | undefined, last: string | undefined): string {
  if (!first || !last) return '—';
  return first === last ? first : fmt('matches.archive.monthRange', { from: first, to: last });
}

/** 渲染（战绩页每次渲染都会调，按自己的指纹早退） */
export function renderArchiveOverview(): void {
  const card = q('#matches-archive');
  if (!card) return;
  const fp = `${ax.rev}|${liveState()?.lang ?? ''}`;
  if (fp === ax.lastFp) return;
  ax.lastFp = fp;
  const data = ax.data;
  const overview = q('#matches-archive-overview');
  const monthsBlock = q('#matches-archive-months-block');
  const monthsList = q('#matches-archive-months');
  const bgOnly = q('#matches-archive-bgonly');
  overview?.replaceChildren();
  monthsList?.replaceChildren();
  if (!data || data.total <= 0) {
    card.classList.add('hidden');
    if (bgOnly) bgOnly.textContent = '';
    return;
  }
  card.classList.remove('hidden');
  const hasNonBg = data.nonBgTotal > 0;
  if (overview) {
    appendMiniMetric(overview, t('matches.archive.games'), String(data.total));
    appendMiniMetric(overview, t('matches.archive.bgGames'), String(data.bgTotal));
    if (hasNonBg) {
      let w = 0;
      let l = 0;
      let tied = 0;
      for (const b of Object.values(data.months)) {
        w += b.w;
        l += b.l;
        tied += b.tied;
      }
      const decided = w + l;
      appendMiniMetric(
        overview,
        t('matches.archive.winrate'),
        decided ? `${Math.round((w / decided) * 100)}%` : '—',
        fmtPlural('matches.archive.winrateTip', data.nonBgTotal, { w, l, tied }),
      );
      appendMiniMetric(
        overview,
        t('matches.archive.months'),
        monthRangeText(data.firstMonth, data.lastMonth),
      );
    }
  }
  // 按月：新 → 旧（与战绩表同序）；只有战棋归档时换成一句说明
  monthsBlock?.classList.toggle('hidden', !hasNonBg);
  bgOnly?.classList.toggle('hidden', hasNonBg);
  if (bgOnly)
    bgOnly.textContent = hasNonBg ? '' : fmtPlural('matches.archive.bgOnly', data.bgTotal);
  if (hasNonBg && monthsList) {
    const newestFirst: Record<string, MatchSummaryBucket> = {};
    for (const key of Object.keys(data.months).sort().reverse()) {
      newestFirst[key] = data.months[key];
    }
    renderBarSummary(monthsList, newestFirst, (key) => key, undefined, true);
  }
}
