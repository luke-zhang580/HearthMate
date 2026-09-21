import test from 'node:test';
import assert from 'node:assert/strict';
import { importRenderer, withDom } from './fixtures/dom';
import { BG_BOARD_EXPORT_VERSION } from '../../shared/bgView';
import type { MatchBgCombat } from '../../shared/types';
import { parseBgBoardExport } from '../bgBoardIo';

interface DetailModule {
  matchBoardExportText(combat: MatchBgCombat): string;
  matchBoardCopyAvailable(combat: MatchBgCombat | undefined, tauri: boolean): boolean;
}

const combat: MatchBgCombat = {
  mine: [{ cardId: 'BG_A', atk: 3, health: 4, enchantCardIds: ['E_A'] }],
  opp: [],
  myHealth: 35,
};

test('战绩复制盘面：Electron 导出 v2 且旧 v1 仍可读取；Tauri 隐藏入口', async () => {
  await withDom('<!doctype html><body></body>', async () => {
    const detail = await importRenderer<DetailModule>('appMatches/detail.js', { fresh: true });
    assert.equal(detail.matchBoardCopyAvailable(combat, false), true);
    assert.equal(detail.matchBoardCopyAvailable(combat, true), false);

    const text = detail.matchBoardExportText(combat);
    const raw = JSON.parse(text) as { v: number };
    assert.equal(raw.v, BG_BOARD_EXPORT_VERSION);
    assert.equal(raw.v, 2);
    assert.deepEqual(parseBgBoardExport(text)?.mine[0]?.enchantCardIds, ['E_A']);

    const legacy = JSON.stringify({
      v: 1,
      mine: [{ cardId: 'BG_OLD', atk: 1, health: 1 }],
      opp: [],
    });
    assert.equal(parseBgBoardExport(legacy)?.mine[0]?.cardId, 'BG_OLD');
  });
});
