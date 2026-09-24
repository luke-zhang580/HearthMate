/**
 * 状态页「今日会话」指标条（§5.2 ④，D2-09）。
 *
 * 首格（契约节点 `#st-session-row` / `#st-session`，不新建）只写 W-L 大数，副行写「今日 n 场」；
 * 战棋场均 / 前四率 / 第一率进右边三格 mini 指标。此前首格把战棋四项拼成一句 13px 小字、
 * 被省略号截断，副行又重复一遍卡片标题。抽成模块是为了能在 happy-dom 里直接驱动
 * （app.ts 是入口模块，进不了测试，见 D1-14）。
 *
 * IR-B-06：B3-11 把今日摘要按单人 / Duo 分桶后，右边三格只读单人桶，只打 Duo 的玩家三格恒「—」。
 * 现在按桶选：当前对局是 Duo 且今天有 Duo 局 → Duo 桶；否则有单人局看单人桶，只有 Duo 局看 Duo 桶。
 * Duo 桶的三格写 Duo 场均 / 前二率 / 第一率，标签（`data-i18n`）跟着换，切语言时 applyI18n 仍写对。
 *
 * IR-H2-04（用户拍板：战棋从总胜负里拆出来）：宿主的 wins / losses / tied 只算非战棋局。首格 W-L 与
 * 副行「今日 n 场」只数非战棋，有战棋局时副行补「另有战棋 n 局」；当天只打了战棋时首格走空态「—」、
 * 副行写「今日战棋 n 局，不计胜负」，只看右边三格的战棋指标（与战绩页、悬浮层「今日」胶囊同口径）。
 */
import type { SessionRecapVM } from '../../../shared/contract/index.js';
import { isBattlegroundsDuoType } from '../../../shared/matchInsights.js';
import { fmt, fmtPlural, t } from '../shared/i18n.js';

function setMetric(id: string, text: string | null): void {
  const el = document.getElementById(id);
  if (!el) return;
  el.textContent = text ?? '—';
  el.classList.toggle('empty', text === null);
}

/** 三格标签：[`data-metric`, 单人桶的键, Duo 桶的键] */
const METRIC_LABELS: readonly [string, string, string][] = [
  ['bgAvg', 'session.metric.bgAvg', 'session.metric.duoAvg'],
  ['bgTop4', 'session.metric.bgTop4', 'session.metric.duoTop2'],
  ['bgTop1', 'session.metric.bgTop1', 'session.metric.duoTop1'],
];

function setMetricLabels(duo: boolean): void {
  for (const [metric, soloKey, duoKey] of METRIC_LABELS) {
    const label = document.querySelector(`[data-metric="${metric}"] .label`);
    if (!label) continue;
    const key = duo ? duoKey : soloKey;
    if (label.getAttribute('data-i18n') === key) continue;
    label.setAttribute('data-i18n', key);
    label.textContent = t(key);
  }
}

/**
 * 今日会话里该看哪个战棋桶（IR-B-06）：Duo 局里有 Duo 数据看 Duo；否则单人优先，只有 Duo 局看 Duo。
 * 两桶都没有时返回 null（三格写「—」）。
 */
function sessionBgBucket(
  session: SessionRecapVM | null,
  gameType: string | undefined,
): 'solo' | 'duo' | null {
  if (!session) return null;
  const solo = session.bgGames ?? 0;
  const duo = session.bgDuoGames ?? 0;
  if (duo > 0 && isBattlegroundsDuoType(gameType)) return 'duo';
  if (solo > 0) return 'solo';
  return duo > 0 ? 'duo' : null;
}

/**
 * @param session 未开「今日会话」或还没有对局时传 null
 * @param gameType 当前对局的 GameType（没在对局里时缺省）；决定两桶都有时看哪一桶
 * @param off 用户关掉了「今日会话」（showSession=false）：副行如实写「已关闭」，
 *   不再与「还没有对局记录」同一句（IR-E-12）
 */
export function renderSessionStrip(
  session: SessionRecapVM | null,
  gameType?: string,
  off = false,
): void {
  const decided = session ? session.wins + session.losses + session.tied : 0;
  const bgToday = session ? (session.bgGames ?? 0) + (session.bgDuoGames ?? 0) : 0;
  const bgOnly = !!session && decided === 0 && bgToday > 0;
  const value = document.getElementById('st-session');
  if (value) {
    value.classList.toggle('empty', !session || bgOnly);
    value.textContent =
      !session || bgOnly
        ? '—'
        : session.tied > 0
          ? fmtPlural('matches.recordWithTies', session.tied, {
              w: session.wins,
              l: session.losses,
            })
          : `${session.wins}-${session.losses}`;
  }
  const sub = document.getElementById('st-session-sub');
  if (sub) {
    sub.textContent = off
      ? t('session.off')
      : !session
        ? t('matches.empty.none')
        : bgOnly
          ? fmtPlural('session.bgOnlyToday', bgToday)
          : bgToday > 0
            ? `${fmtPlural('session.gamesToday', decided)} · ${fmtPlural('session.bgGamesExtra', bgToday)}`
            : fmtPlural('session.gamesToday', decided);
  }
  const bucket = sessionBgBucket(session, gameType);
  // IR2-G-21：今天没打战棋（两桶都没有）时三格战棋指标整组收起——此前纯构筑玩家常驻三格「—」
  document
    .querySelectorAll<HTMLElement>('#status-session-strip > .metric.mini')
    .forEach((cell) => cell.classList.toggle('hidden', bucket === null));
  setMetricLabels(bucket === 'duo');
  const duo = bucket === 'duo';
  const games = !session || !bucket ? 0 : duo ? (session.bgDuoGames ?? 0) : (session.bgGames ?? 0);
  const rate = (n: number | undefined): string | null =>
    games > 0 && n != null ? `${Math.round((n / games) * 100)}%` : null;
  const avg = !session || !bucket ? undefined : duo ? session.bgDuoAvgPlace : session.bgAvgPlace;
  setMetric('st-session-bgavg', avg != null ? avg.toFixed(1) : null);
  setMetric('st-session-bgtop4', rate(duo ? session?.bgDuoTop2 : session?.bgTop4));
  setMetric('st-session-bgtop1', rate(duo ? session?.bgDuoTop1 : session?.bgTop1));
}

/**
 * 状态页内存行里的「战棋分」（IR-B-06）：Duo 局读侧车的 Duo 分（`bgDuosRating`，B3-11 起两个字段
 * 都读），其余读单人分；该读的那一项没读到就不写，不拿另一套分顶替。
 */
export function memBgRatingText(
  mr: { bgRating?: number; bgDuosRating?: number },
  gameType?: string,
): string | null {
  if (isBattlegroundsDuoType(gameType)) {
    return typeof mr.bgDuosRating === 'number'
      ? fmt('status.memReader.bgDuosRating', { n: mr.bgDuosRating })
      : null;
  }
  return typeof mr.bgRating === 'number'
    ? fmt('status.memReader.bgRating', { n: mr.bgRating })
    : null;
}
