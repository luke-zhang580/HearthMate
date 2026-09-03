/** 专用计数器 id 表与 Auto/Always/Never 模式类型（主进程 specialCounters/types 与渲染层共用）。 */

export type CounterVis = 'auto' | 'always' | 'never';

export type SpecialCounterId =
  | 'fatigue'
  | 'died'
  | 'drawn'
  | 'played'
  | 'atk'
  | 'schools'
  | 'corpses'
  | 'corpsesSpent'
  | 'excavate'
  | 'dragons'
  | 'maxResources'
  | 'overload'
  | 'spells'
  | 'elementals'
  | 'heroPower'
  | 'menagerie'
  | 'classPlayed'
  | 'cthun'
  | 'jade'
  | 'galakrond'
  | 'cthunShattered'
  | 'pogo'
  | 'watchPost'
  | 'libram'
  | 'relic'
  | 'abyssalCurse'
  | 'imbue'
  | 'starship'
  | 'secrets'
  | 'holy'
  | 'starshipPieces'
  | 'spellsPlayed'
  | 'combo'
  | 'otherClass'
  | 'shuffled'
  | 'discovers'
  | 'heroAttacks'
  | 'elementalStreak'
  | 'locationsUsed'
  | 'damageOnTurn'
  | 'dragonsSummoned'
  | 'piratesSummoned'
  | 'treants'
  | 'treantsDead'
  | 'earthenGolem'
  | 'volatileSkeleton'
  | 'elwynnBoar'
  | 'chaoticTendril'
  | 'ceaseless'
  | 'dragonsInHand'
  | 'notInDeck'
  | 'overloadGame'
  | 'spellMana'
  | 'libramReduction';

export const SPECIAL_COUNTER_IDS: readonly SpecialCounterId[] = [
  'fatigue',
  'died',
  'drawn',
  'played',
  'atk',
  'schools',
  'corpses',
  'corpsesSpent',
  'excavate',
  'dragons',
  'maxResources',
  'overload',
  'spells',
  'elementals',
  'heroPower',
  'menagerie',
  'classPlayed',
  'cthun',
  'jade',
  'galakrond',
  'cthunShattered',
  'pogo',
  'watchPost',
  'libram',
  'relic',
  'abyssalCurse',
  'imbue',
  'starship',
  'secrets',
  'holy',
  'starshipPieces',
  'spellsPlayed',
  'combo',
  'otherClass',
  'shuffled',
  'discovers',
  'heroAttacks',
  'elementalStreak',
  'locationsUsed',
  'damageOnTurn',
  'dragonsSummoned',
  'piratesSummoned',
  'treants',
  'treantsDead',
  'earthenGolem',
  'volatileSkeleton',
  'elwynnBoar',
  'chaoticTendril',
  'ceaseless',
  'dragonsInHand',
  'notInDeck',
  'overloadGame',
  'spellMana',
  'libramReduction',
] as const;

export type CounterSideModes = { mine: CounterVis; opp: CounterVis };
export type CounterModes = Record<SpecialCounterId, CounterSideModes>;
