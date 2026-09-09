import test from 'node:test';
import assert from 'node:assert/strict';
import { costBucketIndex, formatMmSs } from '../../shared/format.js';
import { bgPoolRemaining, cthunPiecesCount } from '../hs/specialCounters';
import { tribesForDisplay } from '../../shared/bgTribes.js';
import {
  counterHostNeedsRefit,
  playedThisTurnVisible,
  bgRound,
  formatPaddedMmSs,
  thinkLineShouldShow,
  contentFingerprint,
  clampBodyZoom,
  overlayArtLocale,
  qualityGlyph,
  overlayDeckDisplayName,
  genPoolHeadingKey,
  genPoolEmptyKey,
  overlayMetaNum,
  oraclePopKeys,
  bgHeroMine,
  bgHeroOpp,
  bgHeroEffectiveHealth,
  bgTierFromHeroes,
  bgTechLevelOrDefault,
  latestHeroBoard,
  sceneI18nKey,
  bgPoolTierHash,
  bgPoolSignature,
  bgResimAllowed,
  bgResimButtonVisible,
  bgCombatAtkHp,
  bgCombatColHasTurn,
  deckRunesVisible,
  clampOverlayPanelPos,
  overlayPanelWidth,
  overlayPanelFixedHeight,
  overlayPanelZoomKey,
  secretsUseDemo,
  bgCombatCardFields,
  turnChimeVolume,
  overlayResizeWidth,
  overlayDragPos,
  bodyZoomFromMeasure,
  bodyZoomNeedsFix,
  OVERLAY_IGNORE_CLOSEST_SEL,
  synergyOnlyAuto,
  elementalStreakAuto,
  ceaselessLabel,
  nagaGiantCost,
  overloadLabel,
  OPP_UNAVAILABLE_COUNTERS,
  TURN_BUDGET_SEC,
  turnTimerTone,
  turnProgressPct,
  handChipAgeOld,
  sortSecretCandidates,
  secretPossibleCount,
  handCostDelta,
  DEMO_SECRET_IDS,
  i18nEnumKey,
  i18nEnumValue,
  FMT_TIME_OPTS,
  pickOppCombatBoard,
  bgCombatSignature,
  cardPopPosition,
  fitPopKeepItems,
  fatigueAutoVisible,
  fatigueNextDamage,
  heroPowerAutoVisible,
  menagerieAutoVisible,
  classPlayedAutoVisible,
  cardSpecificCounterAuto,
  abyssalAutoVisible,
  cthunBodyStats,
  nextJadeSize,
  boardKeywordMarks,
  playOrderRightWithMarks,
  titanAbilityLine,
  remainingHeroHp,
  constructedHeroVitals,
  counterTurnSuffix,
  boardAtkHp,
  playOrderRight,
  manaCrystalLine,
  remainingMana,
  weaponAtkDurability,
  heroHudLine,
  POP_REL_MAX,
  GEN_PAGE,
  popRelTwoCol,
  genPoolPageCount,
  genPoolPageSlice,
  i18nKeyOrRaw,
  maskTileRatio,
  maskTilePixel,
  hsArtTileUrl,
  hsArtTileCss,
  handChipDerived,
  handChipOriginClass,
  handChipTurnLabel,
  hsArtPortraitUrl,
  handArcOffsetVh,
  handMarksArcSize,
  handMarksShouldShow,
  handMarksDefaultX,
  curveBarHeightPct,
  curveBarLabel,
  measureContentSpan,
  mulliganPhase,
  mulliganSectionVisible,
  mullKeepTone,
  mullKeepAdviceTrusted,
  bgPanelShouldShow,
  bgHeroHpText,
  bgTierStars,
  bgHeroPlacePrefix,
  bgTrinketNames,
  bgRecentBoards,
  playOrderIndexLabel,
  playedCardLine,
  collapseChevron,
  graveTotalCount,
  GRAVE_POOL_KEYS,
  gravePoolBadgeVisible,
  timesCountLabel,
  drawStatsVisible,
  drawBucketPct,
  bgEnvRowShouldShow,
  bgShopCompletesTriple,
  bgPoolRenderKey,
  deckPanelHiddenForBg,
  secretsFallbackToDeck,
  turnLineMode,
  turnElapsedShouldShow,
  turnElapsedSec,
  bgLastCombatShouldShow,
  bgSimUiEnabled,
  deckMetaInMatch,
  deckInitialTotal,
  overlayFontPx,
  oppHandSectionVisible,
  oppCreatedHandCount,
  oppCreatedLinkKeys,
  remainingDeckLinkKeys,
  cardLinkedToOpp,
  chipLinkedToDeck,
  showPossibleCount,
  oppDeckGuessVisible,
  oppDeckDrawPct,
  bgPoolRaces,
  bgPoolSelectedRace,
  bgPoolFilterMinions,
  hsArtRenderUrl,
  firestoneCardRenderUrl,
  firestonePremiumSuffix,
  genPoolQueryMatch,
  genPoolCostKey,
  genPoolStatMatch,
  genPoolPageClamp,
  dynamicEmptyOk,
  relatedHiddenCount,
  appVersionLabel,
  drawOddsColumnVisible,
  pendingOverflowShouldShow,
  trinketsUnknownShouldShow,
  statusProcessKind,
  cloudStatusDegraded,
  cloudStatusClock,
  obsStatusForeign,
  simUnsupportedI18nKey,
  handChipSlotLabel,
  arenaOfferScoreLabel,
  isArenaLiveGameType,
} from '../../shared/overlay.js';

test('playedThisTurnVisible：只在对局中且出过牌时显示', () => {
  assert.equal(playedThisTurnVisible(true, 2), true);
  assert.equal(playedThisTurnVisible(true, 0), false);
  assert.equal(playedThisTurnVisible(false, 3), false, '结算画面不得残留本回合出牌');
  assert.equal(playedThisTurnVisible(false, 0), false);
  assert.equal(bgRound(1), 1);
  assert.equal(bgRound(2), 1);
  assert.equal(bgRound(3), 2);
  assert.equal(bgRound(0), 0);
  assert.equal(costBucketIndex(0), 0);
  assert.equal(costBucketIndex(1), 0);
  assert.equal(costBucketIndex(2), 1);
  assert.equal(costBucketIndex(6), 5);
  assert.equal(costBucketIndex(7), 6);
  assert.equal(costBucketIndex(12), 6);
  assert.equal(formatMmSs(0), '0:00');
  assert.equal(formatMmSs(65), '1:05');
  assert.equal(formatMmSs(-3), '0:00');
  assert.equal(formatMmSs(3600), '1:00:00');
  assert.equal(formatMmSs(3661), '1:01:01');
  assert.equal(formatPaddedMmSs(65), '01:05');
  assert.equal(formatPaddedMmSs(0), '00:00');
  assert.equal(formatPaddedMmSs(3600), '01:00:00');
  assert.equal(
    thinkLineShouldShow({ showTimer: true, inGame: true, myThinkSec: 0, oppThinkSec: 0 }),
    true,
  );
  assert.equal(
    thinkLineShouldShow({
      showTimer: true,
      inGame: false,
      result: 'WON',
      myThinkSec: 0,
      oppThinkSec: 0,
    }),
    false,
  );
  assert.equal(thinkLineShouldShow({ showTimer: false, inGame: true, myThinkSec: 3 }), false);
  assert.equal(contentFingerprint({ a: 1 }), '{"a":1}');
  const cyclic: { n?: object } = {};
  cyclic.n = cyclic;
  assert.equal(contentFingerprint(cyclic), undefined);
  assert.equal(clampBodyZoom(0.2), 0.7);
  assert.equal(clampBodyZoom(1.1), 1.1);
  assert.equal(clampBodyZoom(3), 2.2);
  assert.equal(overlayArtLocale('en-US'), 'enUS');
  assert.equal(overlayArtLocale('zh-CN'), 'zhCN');
  assert.equal(overlayArtLocale(undefined), 'zhCN');
  assert.equal(qualityGlyph(1), '★');
  assert.equal(qualityGlyph(2), '◆');
  assert.equal(qualityGlyph(3), '✦');
  assert.equal(qualityGlyph(0), '★');
  assert.equal(overlayDeckDisplayName(' Tempo ', undefined), 'Tempo');
  assert.equal(overlayDeckDisplayName('  ', '竞技场', '空'), '竞技场');
  assert.equal(overlayDeckDisplayName('', undefined, '空'), '空');
  assert.equal(genPoolHeadingKey('deck'), 'pop.genPoolDeck');
  assert.equal(genPoolHeadingKey('discarded'), 'pop.genPoolDiscarded');
  assert.equal(genPoolHeadingKey(undefined), 'pop.genPool');
  assert.equal(genPoolEmptyKey('oppDeck'), 'pop.genPoolNeedOppDeck');
  assert.equal(genPoolEmptyKey('died'), 'pop.genPoolEmpty');
  assert.equal(overlayMetaNum(12), '12');
  assert.equal(overlayMetaNum(12.34), '12.3');
  assert.deepEqual(oraclePopKeys('mixtape'), {
    title: 'pop.oracleMixtape',
    empty: 'pop.oracleMixtapeEmpty',
    unknown: 'pop.oracleMixtapeUnknown',
  });
  assert.equal(oraclePopKeys('held3').title, 'pop.oracleHeld');
  assert.deepEqual(oraclePopKeys('tess'), {
    title: 'pop.oracle',
    empty: 'pop.oracleEmpty',
    unknown: 'pop.oracleUnknown',
  });
  assert.equal(oraclePopKeys(undefined).empty, 'pop.oracleEmpty');
  assert.equal(bgHeroMine([{ isMine: true, id: 1 }, { id: 2 }])?.id, 1);
  assert.equal(
    bgHeroOpp([
      { isNextOpponent: true, id: 2 },
      { isLastCombatOpponent: true, id: 3 },
    ])?.id,
    3,
  );
  assert.equal(bgHeroEffectiveHealth({ health: 12, armor: 4 }), 16);
  assert.equal(bgHeroEffectiveHealth({ health: 0, armor: 4 }), undefined);
  assert.equal(bgTechLevelOrDefault(0), 1);
  assert.equal(bgTierFromHeroes({ simTiers: { mine: 4, opp: 5 }, heroes: [] }, true), 4);
  assert.equal(latestHeroBoard([{ turn: 1 }, { turn: 3 }, { turn: 2 }])?.turn, 3);
  assert.equal(sceneI18nKey(), 'misc.unknown');
  assert.equal(sceneI18nKey('TOURNAMENT'), 'scene.TOURNAMENT');
  assert.equal(
    bgPoolSignature([{ tier: 1, minions: [{ cardId: 'A' }, { cardId: 'B' }] }]).startsWith('1:2:'),
    true,
  );
  assert.notEqual(bgPoolTierHash(['AB', 'C']), bgPoolTierHash(['A', 'BC']));
  assert.notEqual(
    bgPoolSignature([{ tier: 1, minions: [{ cardId: 'A', remaining: 5, seen: 1 }] }]),
    bgPoolSignature([{ tier: 1, minions: [{ cardId: 'A', remaining: 4, seen: 2 }] }]),
    'remaining/seen 变化必须改签名（与 overlayBg.bgPoolFp 同口径）',
  );
  assert.equal(bgResimAllowed({ mineLen: 1, oppLen: 1, apiPresent: true }), true);
  assert.equal(
    bgResimAllowed({ simUnsupportedReason: 'trinket', mineLen: 1, oppLen: 1, apiPresent: true }),
    false,
  );
  assert.equal(deckRunesVisible({ blood: 1, frost: 0, unholy: 0 }), true);
  assert.equal(deckRunesVisible({ blood: 0, frost: 0, unholy: 0 }), false);
  assert.deepEqual(clampOverlayPanelPos({ x: -1, y: 10 }, 20, 30, 800, 600), { x: 20, y: 10 });
  assert.equal(overlayPanelWidth(0), 280);
  assert.equal(overlayPanelFixedHeight(400, 100, 500, 1), 400);
  assert.equal(overlayPanelFixedHeight(900, 100, 500, 1), 400);
  assert.equal(
    overlayPanelZoomKey({
      explicitH: true,
      fontScale: 1,
      overlayScale: 1,
      width: '280px',
      height: '400px',
      innerW: 800,
      innerH: 600,
    }),
    '1|1|1|280px|400px|800x600',
  );
  assert.equal(secretsUseDemo(false, true, false), true);
  assert.equal(secretsUseDemo(true, true, false), false);
  assert.deepEqual(
    bgCombatCardFields({ cardId: 'A', atk: 2, health: 3, taunt: true }).slice(0, 4),
    ['A', 2, 3, true],
  );
  assert.equal(turnChimeVolume(undefined), 0.5);
  assert.equal(turnChimeVolume(0), 0.05);
  assert.equal(turnChimeVolume(2), 1);
  assert.equal(overlayResizeWidth(280, 200), 420);
  assert.equal(overlayResizeWidth(280, -100), 220);
  assert.deepEqual(overlayDragPos(10, 10, 0, 0, 800, 600), { x: 10, y: 10 });
  assert.deepEqual(overlayDragPos(900, 700, 0, 0, 800, 600), { x: 740, y: 540 });
  assert.equal(bodyZoomFromMeasure(200, 400), 0.7);
  assert.equal(bodyZoomNeedsFix(202, 200), false);
  assert.equal(bodyZoomNeedsFix(203, 200), true);
  assert.ok(OVERLAY_IGNORE_CLOSEST_SEL.includes('.panel'));
  assert.deepEqual([...DEMO_SECRET_IDS], ['CORE_EX1_294', 'CORE_EX1_289', 'CORE_LOOT_101']);
  assert.equal(i18nEnumKey('gt', 'GT_ARENA'), 'gt.GT_ARENA');
  assert.equal(i18nEnumKey('gt'), undefined);
  assert.equal(i18nEnumValue({ 'gt.GT_ARENA': '竞技场' }, 'gt', 'GT_ARENA', '未知'), '竞技场');
  assert.equal(i18nEnumValue({}, 'gt', 'GT_ARENA', '未知'), 'GT_ARENA');
  assert.equal(i18nEnumValue({}, 'gt', undefined, '未知'), '未知');
  assert.equal(FMT_TIME_OPTS.hour, '2-digit');
  assert.equal(
    pickOppCombatBoard([
      { name: 'A', isNextOpponent: true, lastBoard: [{ id: 'x' }] },
      { name: 'B', isLastCombatOpponent: true, boards: [{ turn: 2, cards: [{ id: 'y' }] }] },
    ])?.label,
    'B',
  );
  assert.equal(pickOppCombatBoard([{ name: 'C', lastBoard: [{ id: 'z' }] }])?.turn, 0);
  assert.equal(pickOppCombatBoard([]), null);
  assert.ok(bgCombatSignature({ mine: { turn: 3, cards: [{ cardId: 'A' }] } }).includes('"A"'));
  assert.deepEqual(
    cardPopPosition({
      prefer: 'left',
      anchorLeft: 400,
      anchorRight: 480,
      anchorTop: 40,
      popW: 270,
      popH: 200,
      innerW: 800,
      innerH: 600,
    }),
    { x: 120, y: 40 },
  );
  assert.deepEqual(
    cardPopPosition({
      prefer: 'right',
      anchorLeft: 400,
      anchorRight: 480,
      anchorTop: 40,
      popW: 270,
      popH: 200,
      innerW: 800,
      innerH: 600,
    }),
    { x: 490, y: 40 },
  );
  assert.deepEqual(fitPopKeepItems({ items: 8, cols: 2, overflow: 40, rowH: 29 }), {
    needRows: 2,
    keepItems: 4,
  });
  assert.equal(fatigueAutoVisible(0, 0, 7), false);
  assert.equal(fatigueAutoVisible(0, 0, 6), true);
  assert.equal(fatigueNextDamage(2), 3);
  assert.equal(POP_REL_MAX, 16);
  assert.equal(GEN_PAGE, 16);
  assert.equal(popRelTwoCol(8), false);
  assert.equal(popRelTwoCol(9), true);
  assert.equal(genPoolPageCount(0), 1);
  assert.equal(genPoolPageCount(17), 2);
  assert.deepEqual(genPoolPageSlice(['a', 'b', 'c'], 1, 2), ['c']);
  assert.equal(i18nKeyOrRaw('pop.pool_foo', 'pop.pool_foo', 'foo'), 'foo');
  assert.equal(i18nKeyOrRaw('法术', 'pop.pool_SPELL', 'SPELL'), '法术');
  assert.deepEqual(maskTileRatio({ x: -1, y: 0.5 }, { x: 0.72, y: 0.58 }), { x: 0.72, y: 0.5 });
  assert.equal(maskTilePixel(0.5, 800, 48), 400);
  assert.equal(maskTilePixel(1, 800, 48), 752);
  assert.equal(hsArtTileUrl('CS2_029'), 'https://art.hearthstonejson.com/v1/tiles/CS2_029.png');
  assert.ok(hsArtTileCss('A B').includes('A%20B'));
  assert.equal(handChipDerived('created'), true);
  assert.equal(handChipDerived('drawn', 'CS2_029'), true);
  assert.equal(handChipDerived('drawn'), false);
  assert.equal(handChipOriginClass('start'), 'origin-start');
  // Firestone：起手 M，其余为入手回合（非酒馆轮数）
  assert.equal(handChipTurnLabel(3), '3');
  assert.equal(handChipTurnLabel(0, 'start'), 'M');
  assert.equal(handChipTurnLabel(1, 'start'), 'M');
  assert.equal(handChipTurnLabel(10, 'drawn'), '10');
  assert.ok(hsArtPortraitUrl('CS2_029').includes('/256x/CS2_029.jpg'));
  assert.deepEqual(handMarksArcSize(1920, 1080), {
    width: 1080,
    height: 108,
    defaultX: 420,
    defaultY: 0,
  });
  // Firestone 10 张手牌：首末偏移 ×0.2 vh
  assert.deepEqual(handArcOffsetVh(10, 0), { leftVh: -21.6, topVh: 1 });
  assert.deepEqual(handArcOffsetVh(10, 9), { leftVh: 10, topVh: 3.2 });
  assert.deepEqual(handArcOffsetVh(1, 0), { leftVh: -6.2, topVh: 5.8 });
  assert.equal(
    handMarksShouldShow({
      soloPanel: false,
      overlayEnabled: true,
      showOppHandMarks: true,
      inGame: true,
      handLen: 1,
    }),
    true,
  );
  assert.equal(
    handMarksShouldShow({
      soloPanel: true,
      overlayEnabled: true,
      showOppHandMarks: true,
      inGame: true,
      handLen: 1,
    }),
    false,
  );
  assert.equal(handMarksDefaultX(800, 200), 300);
  assert.equal(curveBarHeightPct(3, 6), 50);
  assert.equal(curveBarLabel(7), '7+');
  assert.equal(measureContentSpan(10, 80, 20, 8), 98);
  assert.equal(mulliganPhase(true, 1), true);
  assert.equal(mulliganPhase(true, 2), false);
  assert.equal(mulliganSectionVisible(true, 1, 0), false);
  assert.equal(mullKeepTone(55), 'high');
  assert.equal(mullKeepTone(45), 'low');
  assert.equal(mullKeepTone(50), 'mid');
  assert.equal(
    mullKeepAdviceTrusted({ sample: false, cloudAggregate: false, reliable: true, n: 80 }),
    true,
  );
  assert.equal(
    mullKeepAdviceTrusted({ sample: true, cloudAggregate: false, reliable: true, n: 80 }),
    false,
  );
  assert.equal(bgPanelShouldShow(true, undefined), true);
  assert.equal(bgPanelShouldShow(true, false), false);
  assert.equal(bgHeroHpText(30, 4), '30+4');
  assert.equal(bgHeroHpText(30, 0), '30');
  assert.equal(bgTierStars(3), '⭐⭐⭐');
  assert.equal(bgTierStars(9), '⭐⭐⭐⭐⭐⭐⭐');
  assert.equal(bgHeroPlacePrefix(2), '#2 ');
  assert.equal(bgTrinketNames([{ name: 'A' }, { name: 'B' }]), 'A · B');
  assert.deepEqual(
    bgRecentBoards([{ turn: 1 }, { turn: 4 }, { turn: 2 }], 2).map((b) => b.turn),
    [4, 2],
  );
  assert.equal(playOrderIndexLabel(3), '#3');
  assert.equal(playedCardLine('火球术', 2), '火球术 ×2');
  assert.equal(collapseChevron(true), '▸');
  assert.equal(collapseChevron(false), '▾');
  assert.equal(graveTotalCount([{ count: 2 }, { count: 3 }]), 5);
  assert.deepEqual([...GRAVE_POOL_KEYS], ['resurrect', 'deathrattle', 'murloc']);
  assert.equal(gravePoolBadgeVisible(0), false);
  assert.equal(timesCountLabel(4), '×4');
  assert.equal(drawStatsVisible(true, 0), false);
  assert.equal(drawStatsVisible(true, 12), true);
  assert.equal(drawStatsVisible(true, 12, true), false);
  assert.equal(drawOddsColumnVisible(true, 4, true), false);
  assert.equal(drawOddsColumnVisible(true, 4, false), true);
  assert.equal(pendingOverflowShouldShow(true, true), true);
  assert.equal(pendingOverflowShouldShow(false, true), false);
  assert.equal(trinketsUnknownShouldShow(true, { trinketsUnknown: true }), true);
  assert.equal(trinketsUnknownShouldShow(false, { trinketsUnknown: true }), false);
  assert.equal(statusProcessKind(false, true), 'err');
  assert.equal(statusProcessKind(true, true), 'ok');
  assert.equal(cloudStatusDegraded(true, true), true);
  assert.equal(cloudStatusClock(1_700_000_000_000, 1_800_000_000_000), 1_700_000_000_000);
  assert.equal(cloudStatusClock(undefined, 1_800_000_000_000), 1_800_000_000_000);
  assert.equal(cloudStatusClock(undefined, undefined), undefined);
  assert.equal(obsStatusForeign(true, true, true), true);
  assert.equal(simUnsupportedI18nKey('anomaly'), 'bg.simUnsupported.anomaly');
  assert.equal(simUnsupportedI18nKey('nope'), 'bg.simUnsupported.unknown');
  assert.equal(handChipSlotLabel(3), '3');
  assert.equal(handChipSlotLabel(0), undefined);
  assert.equal(arenaOfferScoreLabel(61.2), '61.2');
  assert.equal(isArenaLiveGameType('GT_UNDERGROUND_ARENA'), true);
  assert.equal(isArenaLiveGameType('GT_RANKED'), false);
  assert.equal(drawBucketPct(3, 10), 30);
  assert.equal(
    bgEnvRowShouldShow({ anomaly: false, trinkets: false, races: false, triples: false }),
    false,
  );
  assert.equal(
    bgEnvRowShouldShow({ anomaly: true, trinkets: false, races: false, triples: false }),
    true,
  );
  assert.equal(
    bgEnvRowShouldShow({
      anomaly: false,
      trinkets: false,
      races: false,
      triples: false,
      gold: true,
    }),
    true,
  );
  assert.equal(bgShopCompletesTriple('CORE_BG_A_G', [{ cardId: 'BG_A' }]), true);
  assert.equal(bgShopCompletesTriple('BG_B', [{ cardId: 'BG_A' }]), false);
  assert.equal(
    bgPoolRenderKey({
      lang: 'zh-CN',
      collapsed: true,
      raceFilter: '',
      openTiers: [3, 1],
      poolFp: 'x',
    }),
    'zh-CN|1||1,3|x',
  );
  assert.deepEqual(tribesForDisplay(['MURLOC'], ['BEAST']), {
    races: ['MURLOC'],
    approx: false,
  });
  assert.equal(deckPanelHiddenForBg(true, false), true);
  assert.equal(deckPanelHiddenForBg(true, true), false);
  assert.equal(secretsFallbackToDeck(true, false), true);
  assert.equal(turnLineMode({ result: 'WON', inGame: true, turn: 3 }), 'result');
  assert.equal(turnLineMode({ inGame: true, turn: 2 }), 'turn');
  assert.equal(turnLineMode({ inGame: false, turn: 0 }), 'idle');
  assert.equal(turnElapsedShouldShow(true, true, 1), true);
  assert.equal(turnElapsedShouldShow(true, false, 1), false);
  assert.equal(turnElapsedShouldShow(true, true, undefined, 9), true);
  assert.equal(turnElapsedSec(2000, 1000), 1);
  assert.equal(bgLastCombatShouldShow(null, { turn: 1 }), true);
  assert.equal(bgSimUiEnabled(undefined), true);
  assert.equal(bgSimUiEnabled(false), false);
  assert.equal(deckMetaInMatch(false, true), true);
  assert.equal(deckInitialTotal([{ initial: 2 }, { initial: 1 }]), 3);
  assert.equal(overlayFontPx(1.2), 16);
  assert.equal(oppHandSectionVisible(true, 0, 1), true);
  assert.equal(oppHandSectionVisible(true, 0, 0), false);
  assert.equal(
    oppCreatedHandCount([{ origin: 'drawn' }, { origin: 'created' }, { creatorCardId: 'X' }]),
    2,
  );
  assert.deepEqual(
    oppCreatedLinkKeys({
      hand: [
        { origin: 'drawn', cardId: 'CS2_029' },
        {
          origin: 'created',
          creatorCardId: 'CORE_NEW1_031',
          possibleCards: [{ cardId: 'VAN_NEW1_034' }],
        },
      ],
      summoned: [{ cardId: 'TOK1', creatorCardId: 'SRC1' }],
    }).sort(),
    ['NEW1_031', 'NEW1_034', 'SRC1', 'TOK1'].sort(),
  );
  assert.deepEqual(
    remainingDeckLinkKeys([
      { cardId: 'CORE_NEW1_034', remaining: 1 },
      { cardId: 'X', remaining: 0 },
    ]),
    ['NEW1_034'],
  );
  assert.equal(cardLinkedToOpp('VAN_NEW1_034', ['NEW1_034']), true);
  assert.equal(cardLinkedToOpp('CS2_029', ['NEW1_034']), false);
  assert.equal(
    chipLinkedToDeck({ origin: 'created', possibleCards: [{ cardId: 'CORE_NEW1_034' }] }, [
      'NEW1_034',
    ]),
    true,
  );
  assert.equal(showPossibleCount(undefined, 2), true);
  assert.equal(showPossibleCount('TOK1', 2), false);
  assert.equal(oppDeckGuessVisible(true, false), false);
  assert.equal(oppDeckGuessVisible(true, false, true), true);
  assert.equal(oppDeckGuessVisible(true, true, false), true);
  assert.equal(oppDeckDrawPct(2, 10, true), 20);
  assert.equal(oppDeckDrawPct(2, 10, false), 0);
  assert.deepEqual(
    bgPoolRaces([{ minions: [{ races: ['MURLOC', 'BEAST'] }, { races: ['BEAST'] }] }]),
    ['BEAST', 'MURLOC'],
  );
  assert.equal(bgPoolSelectedRace('ALL'), null);
  assert.equal(
    bgPoolFilterMinions([{ races: ['BEAST'] }, { races: ['MURLOC'] }], 'BEAST').length,
    1,
  );
  assert.ok(hsArtRenderUrl('zhCN', 'CS2_029').endsWith('/zhCN/256x/CS2_029.png'));
  assert.equal(
    firestoneCardRenderUrl('zhCN', 'EX1_145', { premium: 3 }),
    'https://static.firestoneapp.com/cards/zhCN/512/EX1_145_signature.png',
  );
  assert.equal(
    firestoneCardRenderUrl('enUS', 'EX1_145', { premium: 1, size: 256 }),
    'https://static.firestoneapp.com/cards/enUS/256/EX1_145_golden.png',
  );
  assert.equal(firestonePremiumSuffix(2), 'diamond');
  assert.equal(genPoolQueryMatch('Fireball', 'CS2_029', 'fire'), true);
  assert.equal(genPoolQueryMatch('Fireball', 'CS2_029', 'zzz'), false);
  assert.equal(genPoolCostKey(-1), '0');
  assert.equal(genPoolStatMatch(7, '6+'), true);
  assert.equal(genPoolStatMatch(5, '6+'), false);
  assert.equal(genPoolStatMatch(3, '3'), true);
  assert.equal(genPoolPageClamp(9, 16), 0);
  assert.equal(genPoolPageClamp(2, 17), 1);
  assert.equal(dynamicEmptyOk('drawpool', 0), true);
  assert.equal(dynamicEmptyOk('affected', 0), false);
  assert.equal(dynamicEmptyOk('affected', 2), true);
  assert.equal(relatedHiddenCount(20, 16, 0), 4);
  assert.equal(appVersionLabel('v0.9.0'), 'v0.9.0');
  assert.equal(appVersionLabel('0.9.0'), 'v0.9.0');
  assert.equal(bgResimButtonVisible({ collapsed: false, mineLen: 1, oppLen: 1 }), true);
  assert.equal(bgResimButtonVisible({ collapsed: true, mineLen: 1, oppLen: 1 }), false);
  assert.equal(bgCombatAtkHp(2, 3), '2/3');
  assert.equal(bgCombatAtkHp(undefined, 3), '');
  assert.equal(bgCombatColHasTurn(0), false);
  assert.equal(bgCombatColHasTurn(4), true);
});

test('heroPower / menagerie auto 显隐', () => {
  assert.equal(heroPowerAutoVisible(0), false);
  assert.equal(heroPowerAutoVisible(1), true);
  assert.equal(menagerieAutoVisible(1), false);
  assert.equal(menagerieAutoVisible(2), true);
  assert.equal(classPlayedAutoVisible(0, false), false);
  assert.equal(classPlayedAutoVisible(2, false), true);
  assert.equal(classPlayedAutoVisible(2, true), false);
  assert.equal(cardSpecificCounterAuto(true, 4, true), false);
  assert.equal(cardSpecificCounterAuto(false, 0, false), false);
  assert.equal(cardSpecificCounterAuto(false, 0, true), true);
  assert.equal(cardSpecificCounterAuto(false, 2, false), true);
  assert.equal(abyssalAutoVisible(0, false), false);
  assert.equal(abyssalAutoVisible(3, false), true);
  assert.equal(abyssalAutoVisible(3, true), false);
  assert.equal(abyssalAutoVisible(undefined, false), false);
  assert.equal(abyssalAutoVisible(null, false), false);
  assert.deepEqual(cthunBodyStats(0, 0), { atk: 6, hp: 6 });
  assert.deepEqual(cthunBodyStats(4, 2), { atk: 10, hp: 8 });
  assert.equal(nextJadeSize(0), 1);
  assert.equal(nextJadeSize(4), 5);
  assert.equal(cthunPiecesCount(1, 1, 1, 1), 4);
  assert.deepEqual(boardKeywordMarks({ taunt: true, silenced: true }), ['taunt', 'silence']);
  assert.equal(playOrderRightWithMarks(2, '3/4', ['嘲讽']), '3/4 #2 嘲讽');
  assert.equal(bgPoolRemaining(4, 15), 11, 'T1 现行 15 份（B-25）');
  assert.equal(bgPoolRemaining(4, undefined), undefined, '份数未知则剩余未知');
  assert.equal(titanAbilityLine(2), '2/3');
  assert.equal(titanAbilityLine(undefined), undefined);
});

test('构筑英雄剩余生命 / 本回合计数后缀', () => {
  assert.equal(remainingHeroHp(30, 5), 25);
  assert.equal(remainingHeroHp(5, 9), 0);
  assert.deepEqual(constructedHeroVitals({ health: 30, damage: 4, armor: 2 }), {
    hp: 26,
    armor: 2,
  });
  assert.equal(constructedHeroVitals({ damage: 4, armor: 2 }), undefined);
  assert.equal(counterTurnSuffix(8, 0), '8');
  assert.equal(counterTurnSuffix(8, 2), '8 (2)');
  assert.equal(boardAtkHp(2, 3), '2/3');
  assert.equal(boardAtkHp(undefined, 4), '?/4');
  assert.equal(playOrderRight(1, '2/3'), '2/3 #1');
  assert.equal(playOrderRight(2, ''), '#2');
  assert.equal(manaCrystalLine(3, 10), '3/10');
  assert.equal(manaCrystalLine(undefined, undefined), null);
  assert.equal(remainingMana(10, 6), 4);
  assert.equal(remainingMana(4, undefined), 4);
  assert.equal(remainingMana(undefined, 2), undefined);
  assert.equal(weaponAtkDurability(3, 2, 1), '3/1');
  assert.equal(weaponAtkDurability(undefined, 2, 0), '2');
  assert.equal(
    heroHudLine({ hp: 25, armor: 2, atk: 5, spellPower: 1, mana: 4, manaMax: 10 }),
    '25+2 · 5 · 1 · 4/10',
  );
});

test('counterHostNeedsRefit：增减或换行才重测，数字刷新不重测', () => {
  assert.equal(counterHostNeedsRefit({ count: 2, height: 24 }, { count: 3, height: 24 }), true);
  assert.equal(counterHostNeedsRefit({ count: 2, height: 24 }, { count: 2, height: 48 }), true);
  assert.equal(counterHostNeedsRefit({ count: 2, height: 24 }, { count: 2, height: 24 }), false);
});

test('2026-09 扩充计数器 Auto 口径与徽章文案', () => {
  assert.equal(synergyOnlyAuto(false, true), true);
  assert.equal(synergyOnlyAuto(false, false), false);
  assert.equal(synergyOnlyAuto(true, true), false, '战棋不显示');
  assert.equal(elementalStreakAuto('mine', 5, false, false), false, '我方无协同不凭数值显示');
  assert.equal(elementalStreakAuto('opp', 2, false, false), true, '对手连 2 回合即显示');
  assert.equal(elementalStreakAuto('opp', 1, false, false), false);
  assert.equal(elementalStreakAuto('opp', 3, true, true), false);
  assert.equal(ceaselessLabel(0), '100 (0)');
  assert.equal(ceaselessLabel(37), '63 (37)');
  assert.equal(ceaselessLabel(140), '0 (140)');
  assert.equal(nagaGiantCost(0), 20);
  assert.equal(nagaGiantCost(7), 13);
  assert.equal(nagaGiantCost(25), 0);
  assert.equal(overloadLabel(2, 0), '2');
  assert.equal(overloadLabel(2, 3), '2/3');
  assert.deepEqual([...OPP_UNAVAILABLE_COUNTERS].sort(), ['discovers', 'dragonsInHand']);
});

test('回合计时预算：75 秒拉绳、最后 20 秒预警、进度封顶', () => {
  assert.equal(TURN_BUDGET_SEC, 75);
  assert.equal(turnTimerTone(0), 'ok');
  assert.equal(turnTimerTone(54.9), 'ok');
  assert.equal(turnTimerTone(55), 'warn');
  assert.equal(turnTimerTone(74.9), 'warn');
  assert.equal(turnTimerTone(75), 'rope');
  assert.equal(turnProgressPct(-5), 0);
  assert.equal(turnProgressPct(NaN), 0);
  assert.equal(turnProgressPct(37.5), 50);
  assert.equal(turnProgressPct(200), 100);
});

test('奥秘候选排序 / 计数、手牌费用差、对手手牌久持阈值', () => {
  const list = [
    { cardId: 'a', possible: false },
    { cardId: 'b', possible: true },
    { cardId: 'c', possible: false },
    { cardId: 'd', possible: true },
  ];
  assert.deepEqual(
    sortSecretCandidates(list).map((c) => c.cardId),
    ['b', 'd', 'a', 'c'],
    '可能在前且保持原序，已排除沉底',
  );
  assert.deepEqual(secretPossibleCount(list), { possible: 2, total: 4 });
  assert.equal(handCostDelta(2, 4), -2);
  assert.equal(handCostDelta(5, 4), 1);
  assert.equal(handCostDelta(4, undefined), 0);
  assert.equal(handChipAgeOld(3), false);
  assert.equal(handChipAgeOld(4), true);
  assert.equal(handChipAgeOld(undefined), false);
});
