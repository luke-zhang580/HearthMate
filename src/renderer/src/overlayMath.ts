/**
 * 悬浮层纯函数：CORE_/VAN_ 归一、链接键、meta 文案。
 */
import { currentState } from './shared/context.js';
import { t, tOr, fmt, fmtPlural } from './shared/i18n.js';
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

/**
 * 云统计切片值（段位 / 时间窗 / 战棋分段）→ 文案键（IR-G1c-03）。
 * 值域 = 设置页三个下拉（shared/settingsMeta 的 constructedRank / constructedTime / bgTimeSlice）+
 * 战棋分段 mmr-100 + 竞技场时间窗；键写成字面（i18n 审计按静态引用计数，不另登记动态族）。
 * 表里没有的值原样回显——总比一片空白说得出更多。
 */
const CLOUD_SLICE_I18N: Readonly<Record<string, string>> = {
  'legend-diamond': 'slice.legend-diamond',
  legend: 'slice.legend',
  diamond: 'rank.diamond',
  platinum: 'rank.platinum',
  gold: 'rank.gold',
  silver: 'rank.silver',
  bronze: 'rank.bronze',
  'last-patch': 'slice.last-patch',
  'past-seven': 'slice.past-seven',
  'past-three': 'slice.past-three',
  'current-season': 'slice.current-season',
  'past-3': 'slice.past-3',
  'past-7': 'slice.past-7',
  'past-20': 'slice.past-20',
  'mmr-100': 'slice.mmr-100',
};

/** 构筑格式 slug → 与主窗同一组 ft.* 文案 */
const CLOUD_FORMAT_I18N: Readonly<Record<string, string>> = {
  standard: 'ft.FT_STANDARD',
  wild: 'ft.FT_WILD',
  classic: 'ft.FT_CLASSIC',
  twist: 'ft.FT_TWIST',
};

/** 云统计切片的展示名（tooltip 里的段位 / 时间窗 / 分段），此前原样上屏 slug（IR-G1c-03） */
export function cloudSliceLabel(value: string | undefined): string {
  if (!value) return '';
  const key = Object.hasOwn(CLOUD_SLICE_I18N, value) ? CLOUD_SLICE_I18N[value] : undefined;
  return key ? tOr(key, value) : value;
}

/** 云统计构筑格式的展示名（standard → 标准） */
export function cloudFormatLabel(value: string | undefined): string {
  if (!value) return '';
  const key = Object.hasOwn(CLOUD_FORMAT_I18N, value) ? CLOUD_FORMAT_I18N[value] : undefined;
  return key ? tOr(key, value) : value;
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
      format: cloudFormatLabel(source.format),
      rank: cloudSliceLabel(source.rank),
      time: cloudSliceLabel(source.time),
      updated,
      fetched,
    })}`;
  }
  return `\n${fmt('meta.cloudSource', {
    source: source.source,
    slice,
    format: cloudFormatLabel(source.format),
    rank: cloudSliceLabel(source.rank),
    time: cloudSliceLabel(source.time),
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
