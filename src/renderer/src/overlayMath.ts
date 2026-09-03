/**
 * 悬浮层纯函数：抽牌概率、CORE_/VAN_ 归一、费用桶、链接键、meta 文案。
 */
import { currentState } from './shared/context.js';
import { t, fmt } from './shared/i18n.js';
import { stripSetPrefix } from '../../shared/cardId.js';

export {
  bgRound,
  cardLinkedToOpp,
  chipLinkedToDeck,
  clampBodyZoom,
  HAND_AGE_OLD_TURNS,
  oppCreatedLinkKeys,
  remainingDeckLinkKeys,
  TURN_BUDGET_SEC,
  TURN_ROPE_WARN_SEC,
  turnProgressPct,
  turnTimerTone,
  type OppLinkCard,
  type TurnTimerTone,
} from '../../shared/overlay.js';

type MetaCardVM = NonNullable<AppState['metaStats']>[string];
type MetaMetric = 'wr' | 'mullKeep' | 'mullWr';

export function lookupArchetypeStat(
  name: string,
  map: Record<string, { wr: number; n: number }>,
): { wr: number; n: number } | undefined {
  if (!name || !map) return undefined;
  if (map[name]) return map[name];
  const lower = name.toLowerCase();
  if (map[lower]) return map[lower];
  const slug = lower.replace(/\s+/g, '-');
  if (map[slug]) return map[slug];
  return undefined;
}

export function metaOf(cardId: string): MetaCardVM | undefined {
  const map = currentState()?.metaStats;
  if (!map) return undefined;
  if (map[cardId]) return map[cardId];
  const norm = stripSetPrefix(cardId);
  if (map[norm]) return map[norm];
  const withCore = `CORE_${norm}`;
  if (map[withCore]) return map[withCore];
  return undefined;
}

export function metaSourceOf(
  cardId: string,
  metric: MetaMetric,
): 'sample' | 'local' | 'cloud' | undefined {
  const map = currentState()?.metaStatsSources;
  if (!map) return undefined;
  const norm = stripSetPrefix(cardId);
  const sources = map[cardId] ?? map[norm] ?? map[`CORE_${norm}`];
  return sources?.[metric];
}

export function metaNum(n: number): string {
  return Number.isInteger(n) ? String(n) : String(Math.round(n * 10) / 10);
}

export function constructedSliceSuffix(
  source: NonNullable<NonNullable<AppState['cloud']>['constructed']>,
): string {
  const bits: string[] = [];
  if (source.coinPlay === 'play') bits.push(t('meta.cloudSlicePlay'));
  if (source.coinPlay === 'coin') bits.push(t('meta.cloudSliceCoin'));
  if (source.opponentClass) {
    const klass = source.opponentClass.replace(/[^a-z]/gi, '').toUpperCase();
    bits.push(fmt('meta.cloudSliceVs', { class: t(`class.${klass}`) }));
  }
  return bits.length ? ` · ${bits.join(' · ')}` : '';
}

export function metaSampleSuffix(metricSource?: 'sample' | 'local' | 'cloud'): string {
  const state = currentState();
  if (metricSource === 'sample' || (metricSource == null && state?.metaStatsSample)) {
    return `\n${t('meta.sampleTag')}`;
  }
  if (metricSource !== 'cloud') return '';
  const source = state?.cloud?.constructed;
  if (!source) return '';
  const updated = source.updatedAt
    ? new Date(source.updatedAt).toLocaleString(state?.lang || undefined)
    : t('meta.sourceTimeUnknown');
  const fetched = source.fetchedAt
    ? new Date(source.fetchedAt).toLocaleString(state?.lang || undefined)
    : '—';
  if (!source.aggregate && source.archetypeName) {
    return `\n${fmt('meta.cloudSourceArchetype', {
      source: source.source,
      archetype: source.archetypeName,
      matched: source.matchedCards ?? 0,
      slice: constructedSliceSuffix(source),
      format: source.format,
      rank: source.rank,
      time: source.time,
      updated,
      fetched,
    })}`;
  }
  return `\n${fmt('meta.cloudSource', {
    source: source.source,
    slice: constructedSliceSuffix(source),
    format: source.format,
    rank: source.rank,
    time: source.time,
    updated,
    fetched,
  })}`;
}

export function drawAtLeastOneProb(N: number, r: number, k: number): number {
  if (N <= 0 || r <= 0 || k <= 0) return 0;
  const kk = k > N ? N : k;
  const rr = r > N ? N : r;
  if (N - rr < kk) return 1;
  let miss = 1;
  for (let i = 0; i < kk; i++) miss *= (N - rr - i) / (N - i);
  return 1 - miss;
}

export function drawCumHint(N: number, r: number): string {
  if (N <= 0 || r <= 0) return '';
  const p2 = Math.round(drawAtLeastOneProb(N, r, 2) * 100);
  const p3 = Math.round(drawAtLeastOneProb(N, r, 3) * 100);
  return `${fmt('overlay.drawWithin', { k: 2, p: p2 })} · ${fmt('overlay.drawWithin', { k: 3, p: p3 })}`;
}

export const COST_BUCKETS: { label: string; min: number; max: number }[] = [
  { label: '0-1', min: 0, max: 1 },
  { label: '2', min: 2, max: 2 },
  { label: '3', min: 3, max: 3 },
  { label: '4', min: 4, max: 4 },
  { label: '5', min: 5, max: 5 },
  { label: '6', min: 6, max: 6 },
  { label: '7+', min: 7, max: 99 },
];

export function arenaOfferWrTone(wr: number): string {
  if (wr >= 56) return 'wr-high';
  if (wr >= 45) return 'wr-mid';
  return 'wr-low';
}

/** 影响值色阶：正绿 / 负红 / 零中性 */
export function arenaImpactTone(n: number): 'impact-pos' | 'impact-neg' | 'impact-mid' {
  if (n > 0) return 'impact-pos';
  if (n < 0) return 'impact-neg';
  return 'impact-mid';
}

/** 直播三选一只取父卡（不含礼包子卡），最多 3 张 */
export function arenaOfferParentCards<T extends { isPackageCard?: boolean }>(
  cards: readonly T[] | undefined | null,
): T[] {
  if (!cards?.length) return [];
  return cards.filter((c) => !c.isPackageCard).slice(0, 3);
}
