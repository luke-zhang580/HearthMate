/**
 * 悬浮层纯函数：CORE_/VAN_ 归一、链接键、meta 文案。
 */
import { currentState } from './shared/context.js';
import { t, fmt, fmtPlural } from './shared/i18n.js';
import { cardIdLookupKeys } from '../../shared/cardId.js';

export {
  bgRound,
  cardLinkedToOpp,
  clampBodyZoom,
  oppCreatedLinkKeys,
  overlayMetaNum as metaNum,
  remainingDeckLinkKeys,
  TURN_BUDGET_SEC,
  TURN_ROPE_WARN_SEC,
  turnProgressPct,
  turnTimerTone,
  type OppLinkCard,
  type TurnTimerTone,
} from '../../shared/overlay.js';
export { lookupOppArchetypeStat } from '../../shared/lookup.js';
export { arenaOfferWrTone } from '../../shared/arena.js';

type MetaCardVM = NonNullable<AppState['metaStats']>[string];
type MetaMetric = 'wr' | 'mullKeep' | 'mullWr';

export function metaOf(cardId: string): MetaCardVM | undefined {
  const map = currentState()?.metaStats;
  if (!map) return undefined;
  for (const key of cardIdLookupKeys(cardId)) {
    if (Object.hasOwn(map, key)) return map[key];
  }
  return undefined;
}

export function metaSourceOf(
  cardId: string,
  metric: MetaMetric,
): 'sample' | 'local' | 'cloud' | undefined {
  const map = currentState()?.metaStatsSources;
  if (!map) return undefined;
  for (const key of cardIdLookupKeys(cardId)) {
    const sources = Object.hasOwn(map, key) ? map[key] : undefined;
    if (sources) return sources[metric];
  }
  return undefined;
}

function constructedSliceSuffix(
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

export function metaSampleSuffix(
  metricSource?: 'sample' | 'local' | 'cloud',
  opts?: { sliced?: boolean },
): string {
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
  const slice = opts?.sliced === false ? '' : constructedSliceSuffix(source);
  if (!source.aggregate && source.archetypeName) {
    return `\n${fmtPlural('meta.cloudSourceArchetype', source.matchedCards ?? 0, {
      source: source.source,
      archetype: source.archetypeName,
      matched: source.matchedCards ?? 0,
      slice,
      format: source.format,
      rank: source.rank,
      time: source.time,
      updated,
      fetched,
    })}`;
  }
  return `\n${fmt('meta.cloudSource', {
    source: source.source,
    slice,
    format: source.format,
    rank: source.rank,
    time: source.time,
    updated,
    fetched,
  })}`;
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
