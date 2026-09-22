import test from 'node:test';
import assert from 'node:assert/strict';
import { importRenderer, withDom } from './fixtures/dom';
import { BG_BOARD_EXPORT_VERSION } from '../shared/bgView';
import type { MatchBgCombat } from '../shared/types';

interface DetailModule {
  matchBoardExportText(combat: MatchBgCombat): string;
  matchBoardCopyAvailable(combat: MatchBgCombat | undefined, tauri: boolean): boolean;
}

const combat: MatchBgCombat = {
  mine: [{ cardId: 'BG_A', atk: 3, health: 4, enchantCardIds: ['E_A'] }],
  opp: [],
  myHealth: 35,
};

test('战绩复制盘面：导出 v2 且携带附魔 id；Tauri 隐藏入口', async () => {
  await withDom('<!doctype html><body></body>', async () => {
    const detail = await importRenderer<DetailModule>('appMatches/detail.js', { fresh: true });
    assert.equal(detail.matchBoardCopyAvailable(combat, false), true);
    assert.equal(detail.matchBoardCopyAvailable(combat, true), false);

    const text = detail.matchBoardExportText(combat);
    const raw = JSON.parse(text) as { v: number; mine: { enchantCardIds?: string[] }[] };
    assert.equal(raw.v, BG_BOARD_EXPORT_VERSION);
    assert.equal(raw.v, 2);
    // v1 盘面的读取兼容已归 Rust 侧（hm-data::matches::record），此处只锁渲染层写出的形状
    assert.deepEqual(raw.mine[0]?.enchantCardIds, ['E_A']);
  });
});
