/**
 * 战棋部落白名单。
 *
 * 生产映射（BACON_SUBSET_* / 内存 TAG_RACE 整型 → 部落）只在 Rust `hm-core::bg::tribes`；
 * `src/shared/bgTribes.ts` 只留渲染层要用的部落条（tribesForDisplay）。原先那里还有一整份
 * 已归档主进程的映射副本与它的单测——副本不进生产、单测护的是副本（C2-15）。B-17 / CR-16
 * 的「手写整型必须与 @firestone-hs/reference-data 的 Race 枚举逐值一致」于是改为直接读
 * Rust 源码里的那张表来对拍，守住真正在用的一份。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { Race } from '@firestone-hs/reference-data';
import { BG_TRIBE_RACES, tribesForDisplay } from '../shared/bgTribes.js';

const ROOT = path.resolve(__dirname, '../..');
const TRIBES_RS = fs.readFileSync(path.join(ROOT, 'crates/hm-core/src/bg/tribes.rs'), 'utf8');

/** 从 Rust 源码取一张 `pub const NAME: [..; N] = [ ... ];` 的字面值 */
function rustConst(name: string): string {
  const m = new RegExp(`pub const ${name}: \\[[^\\]]*; (\\d+)\\] = \\[([\\s\\S]*?)\\];`).exec(
    TRIBES_RS,
  );
  assert.ok(m, `tribes.rs 里找不到 ${name}`);
  return m[2]!;
}
const rustStrings = (body: string): string[] => [...body.matchAll(/"([A-Z]+)"/g)].map((x) => x[1]!);

test('tribesForDisplay：权威列表优先，否则已见近似；ALL 与非酒馆种族不展示', () => {
  assert.deepEqual(tribesForDisplay(['MURLOC', 'BEAST'], ['DRAGON']), {
    races: ['BEAST', 'MURLOC'],
    approx: false,
  });
  assert.deepEqual(tribesForDisplay(undefined, ['PIRATE', 'NAGA']), {
    races: ['NAGA', 'PIRATE'],
    approx: true,
  });
  assert.deepEqual(tribesForDisplay(['ALL', 'HUMAN'], []), { races: [], approx: false });
  assert.deepEqual(tribesForDisplay([], []), { races: [], approx: false });
});

test('部落白名单：渲染层（TS）与宿主（Rust BG_TRIBE_RACES）同一张表', () => {
  const rust = rustStrings(rustConst('BG_TRIBE_RACES'));
  assert.ok(rust.length >= 10, `只解析出 ${rust.length} 个部落，扫描不作数`);
  assert.deepEqual([...BG_TRIBE_RACES], rust);
});

test('B-17：Rust BG_TAG_RACE_INT 与 @firestone-hs/reference-data Race 逐值一致，覆盖全部有整型的部落', () => {
  const pairs = [...rustConst('BG_TAG_RACE_INT').matchAll(/\((\d+),\s*"([A-Z]+)"\)/g)].map(
    (m) => [Number(m[1]), m[2]!] as const,
  );
  assert.ok(pairs.length >= 10, `只解析出 ${pairs.length} 对，扫描不作数`);
  for (const [n, race] of pairs) {
    assert.equal(Race[race as keyof typeof Race], n, `${race} 的 Race 整型应为 ${n}`);
    assert.equal(Race[n], race, `Race[${n}] 应为 ${race}`);
  }
  const without = rustStrings(rustConst('BG_TRIBES_WITHOUT_RACE_INT'));
  assert.equal(
    pairs.length,
    BG_TRIBE_RACES.length - without.length,
    '映射表覆盖全部已知整型的部落',
  );
});

test('CR-16 / B3-17：ABERRATION（畸变）进白名单；reference-data 3.0.211 起 TAG_RACE 整型 126，已补进 Rust 映射', () => {
  assert.ok(
    /\(126,\s*"ABERRATION"\)/.test(rustConst('BG_TAG_RACE_INT')),
    'Rust BG_TAG_RACE_INT 应含 126 → ABERRATION',
  );
  assert.ok(BG_TRIBE_RACES.includes('ABERRATION'));
  assert.deepEqual(tribesForDisplay(['ABERRATION', 'MECH'], []), {
    races: ['ABERRATION', 'MECH'],
    approx: false,
  });
  for (const race of rustStrings(rustConst('BG_TRIBES_WITHOUT_RACE_INT')))
    assert.equal(
      race in Race,
      false,
      `${race} 在 reference-data 里有了整型，该补进 BG_TAG_RACE_INT`,
    );
});
