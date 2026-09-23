/**
 * 状态页「今日会话」指标条（§5.2 ④，D2-09）。
 *
 * 首格（契约节点 `#st-session-row` / `#st-session`，不新建）只写 W-L 大数，副行写「今日 n 场」；
 * 战棋场均 / 前四率 / 第一率进右边三格 mini 指标。此前首格把战棋四项拼成一句 13px 小字、
 * 被省略号截断，副行又重复一遍卡片标题。抽成模块是为了能在 happy-dom 里直接驱动
 * （app.ts 是入口模块，进不了测试，见 D1-14）。
 */
import type { SessionRecapVM } from '../../../shared/contract/index.js';
import { fmtPlural, t } from '../shared/i18n.js';

function setMetric(id: string, text: string | null): void {
  const el = document.getElementById(id);
  if (!el) return;
  el.textContent = text ?? '—';
  el.classList.toggle('empty', text === null);
}

/** @param session 未开「今日会话」或还没有对局时传 null */
export function renderSessionStrip(session: SessionRecapVM | null): void {
  const value = document.getElementById('st-session');
  if (value) {
    value.classList.toggle('empty', !session);
    value.textContent = !session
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
    sub.textContent = session
      ? fmtPlural('session.gamesToday', session.wins + session.losses + session.tied)
      : t('matches.empty.none');
  }
  const games = session?.bgGames ?? 0;
  const rate = (n: number | undefined): string | null =>
    games > 0 && n != null ? `${Math.round((n / games) * 100)}%` : null;
  setMetric('st-session-bgavg', session?.bgAvgPlace != null ? session.bgAvgPlace.toFixed(1) : null);
  setMetric('st-session-bgtop4', rate(session?.bgTop4));
  setMetric('st-session-bgtop1', rate(session?.bgTop1));
}
