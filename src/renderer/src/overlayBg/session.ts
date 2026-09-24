/**
 * 战棋面板顶部的「今日战棋」一行：场均名次 / 吃鸡 / 前四 / 段位变化（D2-24）；
 * 键值表另加一行名次分布（`bgPlaces`，C2-09）。
 *
 * 这四项原先拼在构筑卡组面板的今日会话行里——战棋局里卡组面板是隐藏的，四项反倒没有出口；
 * 构筑局里又用不上，还把那一行挤到行尾被硬裁。现在只在这里出。
 *
 * 宿主 `#bg-session` 是 overlay.html 里的常驻节点（不在 `#bg-main` 里，不随主区整建），
 * 按自己的指纹更新：会话数据只在对局结算时变，每帧只比一次指纹。
 *
 * IR-B-06：按桶选（shared/overlay.bgSessionBucket）——Duo 局里有 Duo 数据看 Duo 桶（场均 / 第一 /
 * 前二 / Duo 分），否则单人优先，只打 Duo 时看 Duo 桶；此前只读单人桶，只打 Duo 的玩家整行消失。
 */
import { currentState as liveState } from '../shared/context.js';
import { fmt, t } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import { setTipKv } from '../ui/tip.js';
import { bgPlacesSummary, bgSessionBucket } from '../../../shared/overlay.js';

let lastFp = '';

/** 键值表的键：短句模板去掉 `{n}`（与卡组面板底栏「今日」胶囊的键值表同一口径） */
function label(key: string): string {
  const raw = t(key);
  // 行内短句写「Top 4 ×{n}」（IR2-F-21：数字不再贴在「Top 4」后读成「前 42」），键值表的键去掉尾部 ×
  return (
    raw
      .replaceAll('{n}', '')
      .replace(/\s*×\s*$/, '')
      .trim() || raw
  );
}

const signed = (n: number | undefined): string | null =>
  n != null ? `${n > 0 ? '+' : ''}${n}` : null;

/** 战棋四项（有值才出）：[行内短句, 键值表的键, 值]。Duo 桶是场均 / 第一 / 前二 / Duo 分 */
function bgSessionBits(s: SessionRecapVM, bucket: 'solo' | 'duo'): [string, string, string][] {
  const items: [string, number | string | null | undefined][] =
    bucket === 'duo'
      ? [
          ['session.duoAvg', s.bgDuoAvgPlace],
          ['session.duoTop1', s.bgDuoTop1],
          ['session.duoTop2', s.bgDuoTop2],
          ['session.duoRating', signed(s.bgDuoRatingDelta)],
        ]
      : [
          ['session.bgAvg', s.bgAvgPlace],
          ['session.bgTop1', s.bgTop1],
          ['session.bgTop4', s.bgTop4],
          ['session.bgRating', signed(s.bgRatingDelta)],
        ];
  return items
    .filter((it): it is [string, number | string] => it[1] != null)
    .map(([key, n]) => [fmt(key, { n }), label(key), String(n)]);
}

/** 每帧调用；指纹未变直接返回 */
export function renderBgSessionRecap(): void {
  const el = document.getElementById('bg-session');
  if (!el) return;
  const st = liveState();
  const session = st?.settings.showSession ? (st.session ?? null) : null;
  const bucket = bgSessionBucket(session, st?.game.gameType);
  const fp = contentFp({
    lang: st?.lang ?? '',
    bucket,
    s: session
      ? [
          session.bgAvgPlace,
          session.bgTop1,
          session.bgTop4,
          session.bgRatingDelta,
          session.bgPlaces,
          session.bgDuoAvgPlace,
          session.bgDuoTop1,
          session.bgDuoTop2,
          session.bgDuoRatingDelta,
        ]
      : null,
  });
  if (fp === lastFp) return;
  lastFp = fp;
  const bits = session && bucket ? bgSessionBits(session, bucket) : [];
  el.classList.toggle('hidden', bits.length === 0);
  el.replaceChildren();
  if (!bits.length) {
    el.removeAttribute('data-tip-kv');
    el.removeAttribute('title');
    return;
  }
  const span = document.createElement('span');
  span.className = 'txt';
  span.textContent = bits.map((b) => b[0]).join(' · ');
  el.append(span);
  const rows = bits.map((b): [string, string] => [b[1], b[2]]);
  // 名次分布只进键值表（行内放不下），C2-09
  const places = bgPlacesSummary(session?.bgPlaces);
  if (places) rows.push([t('session.bgPlaces'), places]);
  setTipKv(el, rows, t('session.title'));
}
