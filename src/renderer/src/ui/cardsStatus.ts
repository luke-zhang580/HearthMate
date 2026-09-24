import { formatByteCount } from '../../../shared/format.js';
import type { CardsDbVM } from '../../../shared/contract/index.js';

type Translate = (key: string) => string;
type Interpolate = (key: string, vars: Record<string, string | number>) => string;
/** 带复数的插值（渲染层传 `fmtPlural`）：按 `n` 取 `<key>.one` 等变体。 */
type PluralInterpolate = (key: string, n: number, vars: Record<string, string | number>) => string;

/** 卡库下载在途：真实字节 + 可计算时的百分比。 */
export function cardsDownloadingText(
  db: CardsDbVM,
  lang: string | undefined,
  t: Translate,
  fmt: Interpolate,
): string {
  const received = db.downloadedBytes;
  if (received == null || !Number.isFinite(received)) return t('cards.downloading');
  const receivedText = formatByteCount(received, lang);
  const total = db.totalBytes;
  if (total == null || !Number.isFinite(total) || total <= 0) {
    return fmt('cards.downloadingBytes', { received: receivedText });
  }
  const percent = Math.min(100, Math.max(0, Math.floor((received / total) * 100)));
  return fmt('cards.downloadingProgress', {
    received: receivedText,
    total: formatByteCount(total, lang),
    percent,
  });
}

/** 卡库 ready 时状态行的三要素：文案、六态（只用 ok / warn / info）、有没有「立即刷新」动作。 */
export interface CardsReadyRow {
  text: string;
  kind: 'ok' | 'warn' | 'info';
  /** 给「立即刷新」动作（走刷新卡库） */
  refresh: boolean;
}

/** 下一次自动重试的本地时刻（时:分）。 */
function clockText(ms: number, lang: string | undefined): string {
  return new Date(ms).toLocaleTimeString(lang || undefined, { hour: '2-digit', minute: '2-digit' });
}

/**
 * 卡库 ready 时的状态行（IR-C-09 ③ / IR-E-13）。
 *
 * - 落后于游戏（`gameBuild`）且上次更新失败（下载失败 / 被条数闸门拒收，`error`）→ warn + 原因 + 立即刷新；
 * - 落后，但数据源还没发布这个客户端 build（`latestBuild` 不比 `build` 新）→ info「等待数据源」+ 下次自动检查时刻；
 * - 落后，连不上数据源（`latestBuild` 缺省）→ warn + 下次自动重试时刻 + 立即刷新（IR2-E-18：数据降级，计入待处理）；
 * - 落后，数据源已有新 build、后台正要更新 → info「正在后台更新」；
 * - 不落后但上次刷新失败 → warn + 原因 + 立即刷新（旧实现 ready 下 error 不上屏）；其余 ok。
 *
 * 旧实现落后一律 warn「正在后台更新」：宿主按 30 min 节流、数据源没发布时只探不下，整个补丁日都在
 * 「更新」，又没有任何动作，却计入结论条「有 1 项需要处理」。info 不计入。
 */
export function cardsReadyRow(
  db: CardsDbVM,
  lang: string | undefined,
  plural: PluralInterpolate,
  fmt: Interpolate,
): CardsReadyRow {
  const next = db.catchupNextAt
    ? fmt('cards.nextCheck', { time: clockText(db.catchupNextAt, lang) })
    : '';
  if (db.gameBuild) {
    const vars = { count: db.count, game: db.gameBuild, cards: db.build ?? '?' };
    if (db.error) {
      return {
        text: fmt('cards.behindGameFailed', { ...vars, err: db.error }) + next,
        kind: 'warn',
        refresh: true,
      };
    }
    if (db.latestBuild == null) {
      // IR2-E-18：落后且连不上数据源是数据降级（新卡会显示成编号，且不会自己好）——至少 warn，
      // 计入「待处理」；此前与「正在后台更新」同记 info，结论条照样「一切正常」
      return { text: fmt('cards.behindGameOffline', vars) + next, kind: 'warn', refresh: true };
    }
    if (db.build != null && db.latestBuild <= db.build) {
      return { text: fmt('cards.behindGameWaiting', vars) + next, kind: 'info', refresh: true };
    }
    return { text: fmt('cards.behindGame', vars), kind: 'info', refresh: false };
  }
  if (db.error) {
    return {
      text: plural('cards.readyWithError', db.count, {
        count: db.count,
        locale: db.locale,
        err: db.error,
      }),
      kind: 'warn',
      refresh: true,
    };
  }
  return {
    text: fmt('cards.ready', { count: db.count, locale: db.locale }),
    kind: 'ok',
    refresh: false,
  };
}
