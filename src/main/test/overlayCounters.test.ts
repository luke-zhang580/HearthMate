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
  latestHeroBoard,
  sceneI18nKey,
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
  TURN_BUDGET_SEC,
  turnTimerTone,
  turnProgressPct,
  sortSecretCandidates,
  secretPossibleCount,
  autoExpandKeys,
  spareFoldKey,
  overlayFoldFamily,
  deckKnownPositionLabel,
  DECK_KNOWN_SOURCE_I18N,
  DEMO_SECRET_IDS,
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
  constructedHeroVitals,
  counterTurnSuffix,
  boardAtkHp,
  playOrderRight,
  manaCrystalLine,
  remainingMana,
  weaponAtkDurability,
  POP_REL_MAX,
  GEN_PAGE,
  popRelGalleryCols,
  genPoolPageCount,
  genPoolPageSlice,
  i18nKeyOrRaw,
  maskTileRatio,
  maskTilePixel,
  hsArtTileUrl,
  hsArtTileCss,
  curveBarHeightPct,
  curveBarLabel,
  measureContentSpan,
  mulliganOfferCards,
  mulliganSectionVisible,
  mullKeepTone,
  mullKeepAdviceTrusted,
  bgPanelShouldShow,
  bgHeroHpText,
  bgTrinketNames,
  bgRecentBoards,
  gravePanelVisible,
  graveTotalCount,
  GRAVE_POOL_KEYS,
  gravePoolBadgeVisible,
  timesCountLabel,
  deckTrackerVisibleCards,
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
  oppCreatedLinkKeys,
  remainingDeckLinkKeys,
  cardLinkedToOpp,
  showPossibleCount,
  oppDeckGuessVisible,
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
  pendingOverflowShouldShow,
  trinketsUnknownShouldShow,
  statusProcessKind,
  cloudStatusDegraded,
  cloudStatusClock,
  simUnsupportedI18nKey,
  arenaOfferScoreLabel,
  isArenaLiveGameType,
  oppHandSource,
  gameRound,
  oppHandAged,
  oppHandKnown,
  oppHandTurnLabel,
  OPP_HAND_AGED_TURNS,
  nextDeckIndex,
  parseOverlayHotkey,
  OVERLAY_HOTKEY_ACTIONS,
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
  assert.equal(bgTierFromHeroes({ simTiers: { mine: 4, opp: 5 }, heroes: [] }, true), 4);
  assert.equal(latestHeroBoard([{ turn: 1 }, { turn: 3 }, { turn: 2 }])?.turn, 3);
  assert.equal(sceneI18nKey(), 'misc.unknown');
  assert.equal(sceneI18nKey('TOURNAMENT'), 'scene.TOURNAMENT');
  assert.equal(
    bgPoolSignature([{ tier: 1, minions: [{ cardId: 'A' }, { cardId: 'B' }] }]).startsWith('1:2:'),
    true,
  );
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
  assert.equal(popRelGalleryCols(0), 1);
  assert.equal(popRelGalleryCols(1), 1);
  assert.equal(popRelGalleryCols(3), 3);
  assert.equal(popRelGalleryCols(4), 4);
  assert.equal(popRelGalleryCols(9), 4);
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
  // Firestone：起手 M，其余为入手回合（非酒馆轮数）
  // Firestone 10 张手牌：首末偏移 ×0.2 vh
  assert.equal(curveBarHeightPct(3, 6), 50);
  assert.equal(curveBarLabel(7), '7+');
  assert.equal(measureContentSpan(10, 80, 20, 8), 98);
  assert.equal(mulliganSectionVisible(true, true, 0), false);
  assert.equal(mulliganSectionVisible(true, true, 3), true);
  assert.equal(mulliganSectionVisible(true, false, 3), false);
  assert.equal(mulliganSectionVisible(true, undefined, 3, 0), true);
  assert.equal(mulliganSectionVisible(true, undefined, 3, 2), false);
  assert.deepEqual(
    mulliganOfferCards([
      { cardId: 'GAME_005', name: '幸运币', cost: 0 },
      { cardId: 'A1', name: '甲', cost: 1, pos: 2 },
      { cardId: 'B2', name: '乙', cost: 2, pos: 1 },
      { cardId: 'C3', name: '丙', cost: 3, pos: 3 },
    ]).map((c) => c.cardId),
    ['B2', 'A1', 'C3'],
  );
  assert.deepEqual(
    mulliganOfferCards([
      { cardId: 'A1', name: '甲', cost: 1 },
      { cardId: 'B2', name: '乙', cost: 2 },
      { cardId: 'C3', name: '丙', cost: 3 },
    ]).map((c) => c.cardId),
    ['A1', 'B2', 'C3'],
  );
  assert.equal(
    mulliganOfferCards([
      { cardId: 'A1', name: '甲', cost: 1 },
      { cardId: 'B2', name: '乙', cost: 2 },
      { cardId: 'C3', name: '丙', cost: 3 },
      { cardId: 'D4', name: '丁', cost: 4 },
    ]).length,
    4,
  );
  assert.equal(mullKeepTone(55), 'high');
  assert.equal(mullKeepTone(45), 'low');
  assert.equal(mullKeepTone(50), 'mid');
  assert.equal(
    mullKeepAdviceTrusted({ sample: false, cloudAggregate: false, reliable: true, n: 80 }),
    true,
  );
  assert.equal(
    mullKeepAdviceTrusted({
      sample: false,
      cloudAggregate: false,
      reliable: true,
      n: 80,
      sliced: false,
    }),
    false,
  );
  assert.equal(
    mullKeepAdviceTrusted({ sample: true, cloudAggregate: false, reliable: true, n: 80 }),
    false,
  );
  assert.equal(bgPanelShouldShow(true, undefined), true);
  assert.equal(bgPanelShouldShow(true, false), false);
  assert.equal(bgHeroHpText(30, 4), '30+4');
  assert.equal(bgHeroHpText(30, 0), '30');
  assert.equal(bgTrinketNames([{ name: 'A' }, { name: 'B' }]), 'A · B');
  assert.deepEqual(
    bgRecentBoards([{ turn: 1 }, { turn: 4 }, { turn: 2 }], 2).map((b) => b.turn),
    [4, 2],
  );
  assert.equal(graveTotalCount([{ count: 2 }, { count: 3 }]), 5);
  assert.equal(gravePanelVisible('normal', false), true, '普通模式关开关也显示墓地');
  assert.equal(gravePanelVisible(undefined, false), true, '缺 uiMode 按普通，必显');
  assert.equal(gravePanelVisible('expert', false), false);
  assert.equal(gravePanelVisible('expert', true), true);
  assert.deepEqual([...GRAVE_POOL_KEYS], ['resurrect', 'deathrattle', 'murloc']);
  assert.equal(gravePoolBadgeVisible(0), false);
  assert.equal(timesCountLabel(4), '×4');
  assert.deepEqual(
    deckTrackerVisibleCards([
      { cardId: 'IN_HAND', remaining: 0 },
      { cardId: 'IN_DECK', remaining: 1 },
      { cardId: 'TWO_LEFT', remaining: 2 },
    ]).map((c) => c.cardId),
    ['IN_DECK', 'TWO_LEFT'],
    '隐藏档：已在手/离库（remaining=0）不进我方记牌器；同名剩余仍显示',
  );
  assert.deepEqual(
    deckTrackerVisibleCards(
      [
        { cardId: 'IN_HAND', remaining: 0 },
        { cardId: 'IN_DECK', remaining: 1 },
        { cardId: 'TWO_LEFT', remaining: 2 },
      ],
      true,
    ).map((c) => c.cardId),
    ['IN_HAND', 'IN_DECK', 'TWO_LEFT'],
    '灰显档：已抽走的牌留在**原位**，不沉底、不移除（位置是记忆锚点）',
  );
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
  assert.equal(simUnsupportedI18nKey('anomaly'), 'bg.simUnsupported.anomaly');
  assert.equal(simUnsupportedI18nKey('nope'), 'bg.simUnsupported.unknown');
  assert.equal(arenaOfferScoreLabel(61.2), '61.2');
  assert.equal(isArenaLiveGameType('GT_UNDERGROUND_ARENA'), true);
  assert.equal(isArenaLiveGameType('GT_RANKED'), false);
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
  assert.equal(showPossibleCount(undefined, 2), true);
  assert.equal(showPossibleCount('TOK1', 2), false);
  assert.equal(oppDeckGuessVisible(true, false), false);
  assert.equal(oppDeckGuessVisible(true, false, true), true);
  assert.equal(oppDeckGuessVisible(true, true, false), true);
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
  assert.equal(bgPoolRemaining(4, 15), 11, 'T1 现行 15 份（B-25）');
  assert.equal(bgPoolRemaining(4, undefined), undefined, '份数未知则剩余未知');
});

test('构筑英雄剩余生命 / 本回合计数后缀', () => {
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
  // 对手侧不可得计数器的唯一来源已收敛到 shared/counters（C-22），断言见 specialCounters.test.ts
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
});

/* ───────────────────────── 对手手牌逐张（docs/12 §4.2） ───────────────────────── */

test('oppHandSource：偷来的牌优先标「偷取」，其余照 origin', () => {
  assert.equal(oppHandSource({ origin: 'start' }), 'start');
  assert.equal(oppHandSource({ origin: 'drawn' }), 'drawn');
  assert.equal(oppHandSource({ origin: 'created' }), 'created');
  // 从我方偷走的牌 origin 记的是 created（对面那侧确实是「凭空多出来一张」），
  // 但「这张牌本来是我的」信息更有用，必须压过 created
  assert.equal(oppHandSource({ origin: 'created', stolen: true }), 'stolen');
  assert.equal(oppHandSource({ origin: 'drawn', stolen: true }), 'stolen');
});

test('oppHandAged：满 4 回合才算久持，缺 turnsInHand 按 0 计', () => {
  assert.equal(oppHandAged(undefined), false);
  assert.equal(oppHandAged(0), false);
  assert.equal(oppHandAged(3), false);
  assert.equal(oppHandAged(4), true);
  assert.equal(oppHandAged(9), true);
  assert.equal(OPP_HAND_AGED_TURNS, 4);
});

test('oppHandTurnLabel：起手牌不写回合，其余把 TURN tag 折成游戏回合', () => {
  assert.deepEqual(oppHandTurnLabel({ origin: 'start', turn: 0 }), { kind: 'start' });
  // 真机报过「回合 5 / 在手 10 回合」：TURN tag 是半回合，漏了 gameRound 就是两套单位同屏
  assert.deepEqual(oppHandTurnLabel({ origin: 'drawn', turn: 5 }), { kind: 'turn', round: 3 });
  assert.deepEqual(oppHandTurnLabel({ origin: 'created', turn: 8 }), { kind: 'turn', round: 4 });
  // 偷来的起手牌不再算「起手」：它是对面某个回合从我这儿拿走的
  assert.deepEqual(oppHandTurnLabel({ origin: 'start', turn: 6, stolen: true }), {
    kind: 'turn',
    round: 3,
  });
});

test('oppHandKnown：cardId 与卡名齐全才算已知身份', () => {
  assert.equal(oppHandKnown({ cardId: 'EX1_277', name: '奥术飞弹' }), true);
  // 卡库里查不到（新版本 / 裁剪快照）：当未知牌渲染，比显示一个空卡名诚实
  assert.equal(oppHandKnown({ cardId: 'EX1_277' }), false);
  assert.equal(oppHandKnown({ name: '奥术飞弹' }), false);
  assert.equal(oppHandKnown({}), false);
});

/* ───────────────────────── 悬浮层内切换卡组（docs/12 §4.3） ───────────────────────── */

test('nextDeckIndex：按卡组码认身份、到底回绕、不在库里从第一套开始', () => {
  const lib = [{ code: 'AAA' }, { code: 'BBB' }, { code: 'CCC' }];
  assert.equal(nextDeckIndex(lib, 'AAA'), 1);
  assert.equal(nextDeckIndex(lib, 'BBB'), 2);
  assert.equal(nextDeckIndex(lib, 'CCC'), 0, '到底要回绕，不能停在最后一套');
  // 手动粘贴的临时牌表 / 竞技场套牌不在库里：「下一套」唯一合理的解释是「库里第一套」
  assert.equal(nextDeckIndex(lib, 'ZZZ'), 0);
  assert.equal(nextDeckIndex(lib, undefined), 0);
  assert.equal(nextDeckIndex(lib, null), 0);
  // 空库返回 -1，调用方据此提示，而不是假装换成功了
  assert.equal(nextDeckIndex([], 'AAA'), -1);
  assert.equal(nextDeckIndex([]), -1);
  // 名字重复、码不同：认码不认名（同名两套各自独立）
  assert.equal(nextDeckIndex([{ code: 'X' }, { code: 'Y' }], 'Y'), 0);
});

/* ───────────────────────── 热键推送载荷（docs/12 §4.1 O5） ───────────────────────── */

test('parseOverlayHotkey：三种动作认得出，认不出的一律 null（不让一次推送带崩整帧）', () => {
  assert.deepEqual(parseOverlayHotkey({ action: 'toggle-lock' }), { action: 'toggle-lock' });
  assert.deepEqual(parseOverlayHotkey({ action: 'next-deck' }), { action: 'next-deck' });
  assert.deepEqual(parseOverlayHotkey({ action: 'toggle-panel', panel: 'opp' }), {
    action: 'toggle-panel',
    panel: 'opp',
  });
  // 非 toggle-panel 的 panel 字段忽略：动作本身不需要它
  assert.deepEqual(parseOverlayHotkey({ action: 'next-deck', panel: 'deck' }), {
    action: 'next-deck',
  });
  // 「切换某个面板」缺了「某个」没有合理默认值，猜一个只会切错东西
  assert.equal(parseOverlayHotkey({ action: 'toggle-panel' }), null);
  assert.equal(parseOverlayHotkey({ action: 'toggle-panel', panel: 'mulligan' }), null);
  // 版本对不齐时的各种脏输入
  assert.equal(parseOverlayHotkey({ action: 'reload' }), null);
  assert.equal(parseOverlayHotkey({ action: 42 }), null);
  assert.equal(parseOverlayHotkey({}), null);
  assert.equal(parseOverlayHotkey(null), null);
  assert.equal(parseOverlayHotkey('toggle-lock'), null);
  assert.deepEqual([...OVERLAY_HOTKEY_ACTIONS], ['toggle-lock', 'toggle-panel', 'next-deck']);
});

/* ───────── WP-4b #1：对手手牌久持阈值的单位是游戏回合（契约 1） ───────── */

test('OPP_HAND_AGED_TURNS 与 oppHandTurnLabel 同一把尺子 —— 都是游戏回合', () => {
  // 契约 1：turnsInHand 由 Rust 侧按 gameRound 差值给出，界面上的「回合 N」也是 gameRound。
  // 真实夹具 real-arena-underground-2026-09-10 终局 game.turn=12、opp.hand[0] 入手 TURN 1：
  // 折算后是 5 个游戏回合（不是 11 个半回合），所以久持成立而不是「久持了两倍」。
  const enteredTurn = 1;
  const nowTurn = 12;
  const turnsInHand = Math.max(0, gameRound(nowTurn) - gameRound(enteredTurn));
  assert.equal(turnsInHand, 5, 'turnsInHand 必须是游戏回合差，不是 TURN 标签差');
  assert.equal(oppHandAged(turnsInHand), true);
  // 同一张牌的「入手回合」标签也必须落在同一把尺子上
  assert.deepEqual(oppHandTurnLabel({ origin: 'drawn', turn: enteredTurn }), {
    kind: 'turn',
    round: 1,
  });
  // 阈值恰好在 4 个游戏回合：3 不亮、4 亮
  assert.equal(oppHandAged(OPP_HAND_AGED_TURNS - 1), false);
  assert.equal(oppHandAged(OPP_HAND_AGED_TURNS), true);
});

/* ───────── WP-4b #20：折叠键族（备牌区每组一把钥匙） ───────── */

test('spareFoldKey / overlayFoldFamily：按组的动态键归到基键 spare 下', () => {
  assert.equal(spareFoldKey('ETC_080'), 'spare:ETC_080');
  assert.equal(overlayFoldFamily('spare:ETC_080'), 'spare');
  assert.equal(overlayFoldFamily('spare'), 'spare');
  // 其余键就是自己一族（不能把 myHand / secrets 误并进来）
  assert.equal(overlayFoldFamily('myHand'), 'myHand');
  assert.equal(overlayFoldFamily('secrets'), 'secrets');
  // 前缀必须带冒号：一个恰好以 spare 开头的键不归 spare 族
  assert.equal(overlayFoldFamily('spareSomethingElse'), 'spareSomethingElse');
});

/* ───────── WP-4b #10 / #11：场景默认展开集只增不减、每键一次 ───────── */

const FOLD_KEYS = ['secrets', 'fxMine', 'fxOpp', 'poMine', 'poOpp', 'spare', 'myHand'];
/** 跨局重置后调用方预先登记的两族（备牌 / 我方手牌只由用户说了算） */
const RESET_EXPANDED = (): Set<string> => new Set(['spare', 'myHand']);

test('autoExpandKeys：专家 / 锁定态只展开「本局还没自动展开过」的键', () => {
  const autoExpanded = RESET_EXPANDED();
  const base = {
    phase: 'mull' as const,
    prevPhase: '' as const,
    expert: true,
    locked: false,
    showEffects: true,
    showPlayOrder: true,
    autoExpanded,
    keys: FOLD_KEYS,
  };
  // 首次：除备牌 / 手牌外全部展开
  assert.deepEqual(autoExpandKeys(base), ['secrets', 'fxMine', 'fxOpp', 'poMine', 'poOpp']);
  // 调用方登记之后再换场景：一个都不再返回 —— 用户手动折起的区块不会被回合切换重新打开
  for (const k of ['secrets', 'fxMine', 'fxOpp', 'poMine', 'poOpp']) autoExpanded.add(k);
  assert.deepEqual(autoExpandKeys({ ...base, phase: 'opp', prevPhase: 'mull' }), []);
  assert.deepEqual(autoExpandKeys({ ...base, phase: 'mine', prevPhase: 'opp' }), []);
  // 锁定穿透档与专家档同一条路径
  assert.deepEqual(
    autoExpandKeys({ ...base, expert: false, locked: true, autoExpanded: RESET_EXPANDED() }),
    ['secrets', 'fxMine', 'fxOpp', 'poMine', 'poOpp'],
  );
});

test('autoExpandKeys：备牌与我方手牌两族永不自动展开（含按组的动态键）', () => {
  const keys = [...FOLD_KEYS, 'spare:ETC_080', 'spare:MODULE_1'];
  const out = autoExpandKeys({
    phase: 'mull',
    prevPhase: '',
    expert: true,
    locked: false,
    showEffects: true,
    showPlayOrder: true,
    autoExpanded: RESET_EXPANDED(),
    keys,
  });
  assert.equal(
    out.some((k) => overlayFoldFamily(k) === 'spare' || k === 'myHand'),
    false,
    '备牌 / 手牌折起后不得被场景切换重新展开',
  );
});

test('autoExpandKeys：普通模式进入对局时把开着的持续物 / 入场序各展开一次', () => {
  const common = {
    expert: false,
    locked: false,
    autoExpanded: RESET_EXPANDED(),
    keys: FOLD_KEYS,
  };
  // 等待 → 调度：两个开关都开着，四个键一次性展开（此前普通模式在这里直接早退，
  // 于是开关开着、面板里永远是折叠标题）
  assert.deepEqual(
    autoExpandKeys({
      ...common,
      phase: 'mull',
      prevPhase: 'wait',
      showEffects: true,
      showPlayOrder: true,
    }),
    ['fxMine', 'fxOpp', 'poMine', 'poOpp'],
  );
  // 开关关着就不展开：自动展开不得替用户打开他关掉的模块
  assert.deepEqual(
    autoExpandKeys({
      ...common,
      phase: 'mull',
      prevPhase: 'wait',
      showEffects: false,
      showPlayOrder: false,
    }),
    [],
  );
  // 只在「第一次离开等待」那一帧：局中回合切换不再重复展开
  assert.deepEqual(
    autoExpandKeys({
      ...common,
      phase: 'mine',
      prevPhase: 'mull',
      showEffects: true,
      showPlayOrder: true,
    }),
    [],
  );
  // 对方回合额外展开奥秘助手一次
  assert.deepEqual(
    autoExpandKeys({
      ...common,
      phase: 'opp',
      prevPhase: 'mine',
      showEffects: true,
      showPlayOrder: true,
    }),
    ['secrets'],
  );
  // 已经自动展开过就不再返回（手动折起的奥秘不会被下一个对方回合掰开）
  assert.deepEqual(
    autoExpandKeys({
      ...common,
      autoExpanded: new Set(['spare', 'myHand', 'secrets']),
      phase: 'opp',
      prevPhase: 'mine',
      showEffects: true,
      showPlayOrder: true,
    }),
    [],
  );
});

/* ───────── WP-4b #6 / #7：牌库已知牌的来源与位置 ───────── */

test('deckKnownPositionLabel：牌库顶 / 底是显式位置，数字是序号，缺省不编一个', () => {
  assert.deepEqual(deckKnownPositionLabel('top'), { kind: 'top' });
  assert.deepEqual(deckKnownPositionLabel('bottom'), { kind: 'bottom' });
  assert.deepEqual(deckKnownPositionLabel(3), { kind: 'nth', n: 3 });
  // 位置不可知时返回 null：写一个假序号会被当成抽牌顺序读
  assert.equal(deckKnownPositionLabel(undefined), null);
  assert.equal(deckKnownPositionLabel(Number.NaN), null);
});

test('DECK_KNOWN_SOURCE_I18N：DeckKnownCardVM.source 五个取值一个不缺', () => {
  assert.deepEqual(Object.keys(DECK_KNOWN_SOURCE_I18N).sort(), [
    'copied',
    'dredge',
    'joust',
    'reveal',
    'shuffledByMe',
  ]);
});
