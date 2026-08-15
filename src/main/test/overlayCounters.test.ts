import test from 'node:test';
import assert from 'node:assert/strict';
import { counterHostNeedsRefit, playedThisTurnVisible, bgRound, costBucketIndex, formatMmSs, formatPaddedMmSs, thinkLineShouldShow, clampBodyZoom, overlayArtLocale, qualityGlyph, overlayDeckDisplayName, genPoolHeadingKey, genPoolEmptyKey, overlayMetaNum, oraclePopKeys } from '../overlayCounters';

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
  assert.equal(formatPaddedMmSs(65), '01:05');
  assert.equal(formatPaddedMmSs(0), '00:00');
  assert.equal(thinkLineShouldShow({ showTimer: true, inGame: true, myThinkSec: 0, oppThinkSec: 0 }), true);
  assert.equal(thinkLineShouldShow({ showTimer: true, inGame: false, result: 'WON', myThinkSec: 0, oppThinkSec: 0 }), false);
  assert.equal(thinkLineShouldShow({ showTimer: false, inGame: true, myThinkSec: 3 }), false);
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
});

test('counterHostNeedsRefit：增减或换行才重测，数字刷新不重测', () => {
  assert.equal(counterHostNeedsRefit({ count: 2, height: 24 }, { count: 3, height: 24 }), true);
  assert.equal(counterHostNeedsRefit({ count: 2, height: 24 }, { count: 2, height: 48 }), true);
  assert.equal(counterHostNeedsRefit({ count: 2, height: 24 }, { count: 2, height: 24 }), false);
});
