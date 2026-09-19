import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import fsDefault from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  MAX_META_CARDS,
  MetaStatsDb,
  discoverWrFromStats,
  metaStatsOrNull,
  metaStatsSampleFlag,
  metaSampleNeedsTag,
} from '../metaStats';

function writeMeta(dir: string, name: string, cards: Record<string, unknown>): string {
  const file = path.join(dir, name);
  fs.writeFileSync(file, JSON.stringify({ version: 1, updatedAt: '', cards }), 'utf8');
  return file;
}

test('loadFromFiles: 用户目录优先于内置', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const user = writeMeta(dir, 'user-meta.json', {
    CS2_029: { wr: 60, mullKeep: 70, mullWr: 58 },
  });
  const builtin = writeMeta(dir, 'builtin-meta.json', {
    CS2_029: { wr: 40, mullKeep: 30, mullWr: 35 },
    EX1_294: { wr: 50 },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([user, builtin]);
  assert.equal(db.get('CS2_029')?.wr, 60);
  assert.equal(db.get('EX1_294'), undefined);
  assert.equal(db.isEmpty(), false);
  assert.equal(db.isSample(), false, '用户文件无 _sample 标志');
  assert.equal(metaSampleNeedsTag('sample', false), true);
  assert.equal(metaSampleNeedsTag(undefined, true), true);
  assert.equal(metaSampleNeedsTag('cloud', true), false);
  assert.equal(metaSampleNeedsTag('local', false), false);
});

test('get: CORE_ 前缀归一化匹配', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const file = writeMeta(dir, 'meta.json', {
    CS2_029: { wr: 52.3, mullKeep: 61, mullWr: 55.1 },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([file]);
  assert.equal(db.get('CORE_CS2_029')?.wr, 52.3);
  assert.equal(db.get('CS2_029')?.mullKeep, 61);

  const dir2 = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const file2 = writeMeta(dir2, 'meta-core.json', {
    CORE_EX1_294: { wr: 48, mullKeep: 44 },
  });
  const db2 = new MetaStatsDb();
  db2.loadFromFiles([file2]);
  assert.equal(db2.get('EX1_294')?.wr, 48);
  assert.equal(db2.get('CORE_EX1_294')?.mullKeep, 44);
});

test('loadFromFiles: CORE/VAN 别名重复时按完整指标组替换', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-alias-bundle-'));
  const file = writeMeta(dir, 'meta.json', {
    CORE_DUP: { wr: 55, wrN: 100, wrReliable: true },
    DUP: { wr: 60 },
    REVERSE: { mullKeep: 40, mullKeepN: 200, mullKeepReliable: true },
    VAN_REVERSE: { mullKeep: 45 },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([file]);
  assert.deepEqual(db.get('CORE_DUP'), { wr: 60 });
  assert.deepEqual(db.get('VAN_REVERSE'), { mullKeep: 45 });
  assert.deepEqual(db.toSourceMap().DUP, { wr: 'local' });
  assert.deepEqual(db.toSourceMap().REVERSE, { mullKeep: 'local' });
});

test('isEmpty: 空 cards / 未加载', () => {
  const db = new MetaStatsDb();
  assert.equal(db.isEmpty(), true);

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const empty = writeMeta(dir, 'empty.json', {});
  db.loadFromFiles([empty]);
  assert.equal(db.isEmpty(), true);
  assert.deepEqual(db.toMap(), {});
});

test('loadFromFiles: 空 cards 的用户文件不短路，回退后续内置样本', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const emptyUser = writeMeta(dir, 'empty-user.json', {});
  // 条目全部无效（无任何数值字段）同样视为未命中
  const invalidUser = writeMeta(dir, 'invalid-user.json', { CS2_029: {} });
  const builtin = writeMeta(dir, 'builtin-meta.json', { EX1_294: { wr: 50 } });
  const db = new MetaStatsDb();
  db.loadFromFiles([emptyUser, invalidUser, builtin]);
  assert.equal(db.get('EX1_294')?.wr, 50);
  assert.equal(db.isEmpty(), false);
});

test('loadFromFiles: 坏 JSON / 缺失文件容错后读到有效文件', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const bad = path.join(dir, 'bad.json');
  fs.writeFileSync(bad, '{not json', 'utf8');
  const good = writeMeta(dir, 'good.json', {
    NEW1_012: { wr: 51, mullKeep: 56, mullWr: 53 },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([path.join(dir, 'nope.json'), bad, good]);
  assert.equal(db.get('NEW1_012')?.wr, 51);
  assert.equal(db.isEmpty(), false);
});

test('mergeExternal: 合入外部字段并保留本地独有', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const file = writeMeta(dir, 'meta.json', {
    CS2_029: { wr: 50, mullKeep: 60, mullKeepN: 77, mullKeepReliable: true },
    LOCAL_ONLY: { wr: 40 },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([file]);
  db.mergeExternal({
    CS2_029: {
      wr: 55,
      mullWr: 52,
      wrN: 4321,
      mullKeepN: 999,
      mullWrN: 1234,
      wrReliable: true,
    },
    CLOUD_NEW: { wr: 48, mullKeep: 44, mullWr: 46 },
  });
  assert.equal(db.get('CS2_029')?.wr, 55);
  assert.equal(db.get('CS2_029')?.mullKeep, 60);
  assert.equal(db.get('CS2_029')?.mullKeepN, 77, '无 mullKeep 值的云端 N 不得污染本地指标');
  assert.equal(db.get('CS2_029')?.mullKeepReliable, true);
  assert.equal(db.get('CS2_029')?.mullWr, 52);
  assert.equal(db.get('CS2_029')?.wrN, 4321);
  assert.equal(db.get('CS2_029')?.mullWrN, 1234);
  assert.equal(db.get('CS2_029')?.wrReliable, true);
  assert.equal(db.get('LOCAL_ONLY')?.wr, 40);
  assert.equal(db.get('CLOUD_NEW')?.mullKeep, 44);
  assert.equal(db.get('CORE_CS2_029')?.wr, 55);
  assert.deepEqual(db.toSourceMap().CS2_029, {
    wr: 'cloud',
    mullKeep: 'local',
    mullWr: 'cloud',
  });
  assert.deepEqual(db.toSourceMap().LOCAL_ONLY, { wr: 'local' });
  assert.deepEqual(db.toSourceMap().CLOUD_NEW, {
    wr: 'cloud',
    mullKeep: 'cloud',
    mullWr: 'cloud',
  });
});

test('mergeExternal: CORE/VAN 别名重复时新 value 不继承旧指标元数据', () => {
  const db = new MetaStatsDb();
  db.mergeExternal({
    CORE_DUP: { wr: 50, wrN: 100, wrReliable: true },
    DUP: { wr: 60 },
  });
  assert.deepEqual(db.get('DUP'), { wr: 60 });
  assert.deepEqual(db.toSourceMap().DUP, { wr: 'cloud' });
});

test('内置 data/meta-stats.json 覆盖圣甲虫年原型核心卡，不再是经典演示 8 张', () => {
  const file = path.join(__dirname, '..', '..', '..', 'data', 'meta-stats.json');
  const db = new MetaStatsDb();
  db.loadFromFiles([file], { demoMode: true });
  assert.equal(db.isEmpty(), false);
  assert.ok(db.get('JAIL_732')?.mullKeep != null, '虚空瞎核心卡应有调度样本');
  assert.ok(db.get('TLC_830')?.mullKeep != null, '任务猎核心卡应有调度样本');
  assert.equal(db.get('CS2_029'), undefined, '旧经典演示卡已撤出内置样本');
  assert.equal(db.isSample(), true, '内置样本必须带 _sample 标志（UI 标注示例数据）');
});

test('isSample: 合入云端真实统计后翻转为 false', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-sample-'));
  const file = path.join(dir, 'sample.json');
  fs.writeFileSync(
    file,
    JSON.stringify({ version: 1, _sample: true, cards: { CS2_029: { wr: 50 } } }),
    'utf8',
  );
  const db = new MetaStatsDb();
  db.loadFromFiles([file], { demoMode: true });
  assert.equal(db.isSample(), true);
  db.mergeExternal({ CLOUD_1: { wr: 52 } });
  assert.equal(db.isSample(), false, '云端统计合入后不再是纯样本');
});

test('mergeExternal: 部分真实数据清理未覆盖样本及样本残留字段', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-provenance-'));
  const file = path.join(dir, 'sample.json');
  fs.writeFileSync(
    file,
    JSON.stringify({
      version: 1,
      _sample: true,
      cards: {
        CORE_CARD_A: { wr: 40, mullKeep: 99 },
        SAMPLE_ONLY: { wr: 41, mullKeep: 98 },
      },
    }),
  );
  const db = new MetaStatsDb();
  db.loadFromFiles([file], { demoMode: true });
  db.mergeExternal({
    CARD_A: { wr: 55 },
    CORE_CLOUD_NEW: { mullKeep: 47 },
  });

  assert.deepEqual(db.get('CORE_CARD_A'), { wr: 55 }, '样本 mullKeep 不得混入真实条目');
  assert.equal(db.get('SAMPLE_ONLY'), undefined, '未被云端覆盖的样本必须清理');
  assert.deepEqual(db.get('CLOUD_NEW'), { mullKeep: 47 });
  assert.deepEqual(db.toSourceMap(), {
    CARD_A: { wr: 'cloud' },
    CLOUD_NEW: { mullKeep: 'cloud' },
  });
  assert.equal(db.isSample(), false);
  assert.deepEqual(Object.keys(db.toMap()).sort(), ['CARD_A', 'CLOUD_NEW']);
});

test('mergeExternal: 无有效云字段时保留样本 provenance', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-invalid-cloud-'));
  const file = path.join(dir, 'sample.json');
  fs.writeFileSync(
    file,
    JSON.stringify({ version: 1, _sample: true, cards: { CORE_CARD_A: { wr: 40 } } }),
  );
  const db = new MetaStatsDb();
  db.loadFromFiles([file], { demoMode: true });
  db.mergeExternal({ CARD_A: { wr: Number.NaN } });
  assert.equal(db.isSample(), true);
  assert.equal(db.get('CARD_A')?.wr, 40);
  assert.deepEqual(Object.keys(db.toMap()), ['CARD_A'], '加载时即应规范化 CORE_ cardId');
});

test('_sample 在导出结构上可判别：全局标志 + 指标级 sample 来源（P2-20d）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-sample-export-'));
  const file = path.join(dir, 'sample.json');
  fs.writeFileSync(
    file,
    JSON.stringify({
      version: 1,
      _sample: true,
      cards: { CS2_029: { wr: 50, mullKeep: 60 }, EX1_294: { mullWr: 48 } },
    }),
  );
  const db = new MetaStatsDb();
  db.loadFromFiles([file], { demoMode: true });
  // 消费端两条判别通道都必须成立：
  // 1) 全局标志（AppState.metaStatsSample 的取值口径）
  assert.equal(metaStatsSampleFlag(db.isEmpty(), db.isSample()), true);
  // 2) 指标级来源（AppState.metaStatsSources 的取值口径）：样本库的每个指标都标 'sample'
  assert.deepEqual(db.toSourceMap(), {
    CS2_029: { wr: 'sample', mullKeep: 'sample' },
    EX1_294: { mullWr: 'sample' },
  });
  assert.equal(metaSampleNeedsTag(db.toSourceMap().CS2_029.wr, db.isSample()), true);

  // 云端覆盖后：全局标志翻转、被覆盖指标转 'cloud'，未覆盖样本被清理（不残留伪装）
  db.mergeExternal({ CS2_029: { wr: 55 } });
  assert.equal(metaStatsSampleFlag(db.isEmpty(), db.isSample()), false);
  assert.deepEqual(db.toSourceMap(), { CS2_029: { wr: 'cloud' } });
  assert.equal(metaSampleNeedsTag(db.toSourceMap().CS2_029.wr, db.isSample()), false);
});

test('attachDiscoverWr：样本不足不下伪分', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-disc-'));
  const file = writeMeta(dir, 'meta.json', {
    CS2_029: { wr: 61.2, wrN: 800 },
    EX1_116: { mullKeep: 40 },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([file]);
  const rows = db.attachDiscoverWr<{ cardId: string; name: string; wr?: number; wrN?: number }>([
    { cardId: 'CS2_029', name: '火球' },
    { cardId: 'EX1_116', name: '火车王' },
    { cardId: 'MISSING', name: '无' },
  ]);
  assert.equal(rows[0]?.wr, 61.2);
  assert.equal(rows[0]?.wrN, 800);
  assert.equal(rows[1]?.wr, undefined);
  assert.equal(rows[2]?.wr, undefined);
});

test('discoverWrFromStats / attachDiscoverWr：样本库与 wrReliable=false 不下分', () => {
  assert.equal(discoverWrFromStats({ wr: 55 }, true), undefined);
  assert.equal(discoverWrFromStats({ wr: 55, wrReliable: false }, false), undefined);
  assert.equal(discoverWrFromStats({ wr: 55, wrReliable: true, wrN: 40 }, false)?.wr, 55);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-disc-sample-'));
  const file = path.join(dir, 'sample.json');
  fs.writeFileSync(
    file,
    JSON.stringify({ version: 1, _sample: true, cards: { CS2_029: { wr: 99, wrN: 10 } } }),
    'utf8',
  );
  const db = new MetaStatsDb();
  // 演示模式下样本才进可见视图（D5）；即便如此发现助手也不拿样本下分
  db.loadFromFiles([file], { demoMode: true });
  assert.equal(db.isSample(), true);
  const rows = db.attachDiscoverWr<{ cardId: string; wr?: number }>([{ cardId: 'CS2_029' }]);
  assert.equal(rows[0]?.wr, undefined);
});

test('D5：内置样本 meta 默认不上屏，只有显式演示模式才显示', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-demo-'));
  const file = path.join(dir, 'sample.json');
  fs.writeFileSync(
    file,
    JSON.stringify({ version: 1, _sample: true, cards: { CS2_029: { wr: 50, mullKeep: 60 } } }),
    'utf8',
  );
  const db = new MetaStatsDb();
  db.loadFromFiles([file]);
  assert.equal(db.isEmpty(), true, '默认不上屏：样本库对消费端等同于空库');
  assert.equal(db.get('CS2_029'), undefined, '不得给出伪造胜率');
  assert.equal(db.isSample(), false, '既然不上屏，就不该再挂「示例数据」标注');
  assert.deepEqual(db.toMap(), {});
  assert.deepEqual(db.toSourceMap(), {});
  assert.equal(metaStatsSampleFlag(db.isEmpty(), db.isSample()), false);

  // 打开演示模式：同一份已解析数据即时可见，不必重新读盘
  assert.equal(db.setDemoMode(true), true);
  assert.equal(db.isEmpty(), false);
  assert.equal(db.get('CS2_029')?.wr, 50);
  assert.equal(db.isSample(), true);
  assert.equal(db.setDemoMode(true), false, '无变化不报变更（调用方据此决定是否抬版本号）');

  // 关回去：重新隐藏
  assert.equal(db.setDemoMode(false), true);
  assert.equal(db.isEmpty(), true);

  // 真实（非 _sample）数据不受开关影响
  const real = path.join(dir, 'real.json');
  fs.writeFileSync(real, JSON.stringify({ version: 1, cards: { EX1_116: { wr: 52 } } }), 'utf8');
  const realDb = new MetaStatsDb();
  realDb.loadFromFiles([real]);
  assert.equal(realDb.get('EX1_116')?.wr, 52);
  assert.equal(realDb.isEmpty(), false);
});

test('metaStatsOrNull / metaStatsSampleFlag：空库不下发', () => {
  assert.equal(metaStatsOrNull(true, { A: { wr: 1 } }), null);
  assert.deepEqual(metaStatsOrNull(false, { A: { wr: 1 } }), { A: { wr: 1 } });
  assert.equal(metaStatsSampleFlag(false, true), true);
  assert.equal(metaStatsSampleFlag(true, true), false);
  assert.equal(metaStatsSampleFlag(false, false), false);
});

test('sanitize/merge：保留 N-only 低样本束，merge 后 wrN/wrReliable 可见', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-nonly-'));
  const file = writeMeta(dir, 'meta.json', {
    LOCAL: { wr: 50, wrN: 80, wrReliable: true },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([file]);
  db.mergeExternal({
    TINY: { wrN: 12, wrReliable: false },
    LOCAL: { wrN: 999, wrReliable: false },
  });
  assert.deepEqual(db.get('TINY'), { wrN: 12, wrReliable: false });
  assert.equal(db.get('LOCAL')?.wr, 50, '本地百分比不得被孤立 N 束覆盖');
  assert.equal(db.get('LOCAL')?.wrN, 80);
  assert.equal(db.get('LOCAL')?.wrReliable, true);
});

test('loadFromFiles: CORE_ 与基础 id 两条别名按分母加权合并（D-05）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-merge-'));
  const file = writeMeta(dir, 'meta.json', {
    CS2_029: { wr: 60, wrN: 100, wrReliable: true },
    CORE_CS2_029: { wr: 50, wrN: 300, wrReliable: true },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([file]);
  // (60×100 + 50×300) / 400 = 52.5；此前整组替换会直接丢掉 100 场那条
  assert.equal(db.get('CS2_029')?.wr, 52.5);
  assert.equal(db.get('CS2_029')?.wrN, 400);
  assert.equal(db.get('CS2_029')?.wrReliable, true);
  assert.equal(Object.keys(db.toMap()).length, 1, '归一化后只留一条');

  // 任一边缺分母 → 退回整组替换（新条目胜出）
  const file2 = writeMeta(dir, 'meta2.json', {
    EX1_294: { wr: 60, wrN: 100 },
    CORE_EX1_294: { wr: 40 },
  });
  const db2 = new MetaStatsDb();
  db2.loadFromFiles([file2]);
  assert.equal(db2.get('EX1_294')?.wr, 40);
  assert.equal(db2.get('EX1_294')?.wrN, undefined);
});

test('mergeExternal: 同规范 id 的云端别名同样加权合并（D-05）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-merge-ext-'));
  const file = writeMeta(dir, 'meta.json', { OTHER: { wr: 10, wrN: 1 } });
  const db = new MetaStatsDb();
  db.loadFromFiles([file]);
  db.mergeExternal({
    CS2_029: { wr: 60, wrN: 100 },
    CORE_CS2_029: { wr: 50, wrN: 300 },
  });
  assert.equal(db.get('CORE_CS2_029')?.wr, 52.5);
  assert.equal(db.get('CS2_029')?.wrN, 400);
});

test('MAX_META_CARDS: 上游失控时按护栏截断并只 warn 一次（D-36）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-cap-'));
  const cards: Record<string, unknown> = {};
  for (let i = 0; i < MAX_META_CARDS + 50; i++) cards[`CARD_${i}`] = { wr: 50, wrN: 10 };
  const db = new MetaStatsDb();
  db.loadFromFiles([writeMeta(dir, 'huge.json', cards)]);
  assert.equal(Object.keys(db.toMap()).length, MAX_META_CARDS);
  assert.ok(MAX_META_CARDS <= 10_000, '可收藏卡全集约 5 千，护栏不应是 5 万');
});

test('loadFromFiles: 文件未变时复用上次解析结果，不再重复读盘（M-26）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-memo-'));
  const file = writeMeta(dir, 'meta.json', { CS2_029: { wr: 60, wrN: 10 } });
  const db = new MetaStatsDb();
  db.loadFromFiles([file]);
  assert.equal(db.get('CS2_029')?.wr, 60);

  // 记忆命中：文件签名（mtime + size）未变时不再读盘解析
  const mutable = fsDefault as unknown as { readFileSync: typeof fs.readFileSync };
  const original = mutable.readFileSync;
  let reads = 0;
  mutable.readFileSync = ((f: fs.PathOrFileDescriptor, ...rest: unknown[]) => {
    if (String(f) === file) reads++;
    return (original as (...a: unknown[]) => string)(f, ...rest);
  }) as typeof fs.readFileSync;
  try {
    db.loadFromFiles([file]);
    db.loadFromFiles([file]);
  } finally {
    mutable.readFileSync = original;
  }
  assert.equal(reads, 0, '签名未变即复用记忆，一局两三次卡组变化不再重读 meta-stats.json');
  assert.equal(db.get('CS2_029')?.wr, 60);

  // mtime 变化即重新解析
  fs.writeFileSync(file, JSON.stringify({ version: 1, cards: { CS2_029: { wr: 33, wrN: 10 } } }));
  const later = new Date(Date.now() + 5_000);
  fs.utimesSync(file, later, later);
  db.loadFromFiles([file]);
  assert.equal(db.get('CS2_029')?.wr, 33);

  // 记忆恢复的是拷贝：mergeExternal 不得污染下一次恢复
  db.mergeExternal({ CS2_029: { wr: 99, wrN: 10 } });
  db.loadFromFiles([file]);
  assert.equal(db.get('CS2_029')?.wr, 33);
});
