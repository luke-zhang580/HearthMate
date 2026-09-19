/**
 * P0-B：`npm run dump-golden` 的实现（入口壳见 dumpGolden.ts）。
 *
 * 流程：
 *   1. 录制——以 `HM_GOLDEN_RECORD` 跑一遍 `.test-dist` 里的全量 `node --test`，
 *      截获所有喂进 Tracker / PowerLogParser 的行序列（不改任何既有测试）；
 *   2. 重放——按输入去重后，每个 case 用干净 Tracker + 固定时钟 + 卡库快照重放；
 *   3. 其余各域（deckstring / rules / cloud / matches / arena / time / counters）就地取样；
 *   4. 统一 canonical 化后一次性落盘到 `fixtures/golden/`（先清空，保证可重复）。
 *
 * 可选参数：
 *   --skip-record   复用上次的录制结果（调试导出器时省 45 s）
 *   --out <dir>     改输出根（自检测试用临时目录跑「再生一次字节相同」）
 *   --record-dir <dir>
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { canonicalJsonFile } from './canonicalJson';
import { GOLDEN_NOW_MS, GOLDEN_TZ } from './goldenClock';
import { dumpOtherDomains } from './goldenDomains';
import {
  dumpPower,
  loadBundledSnapshot,
  recordPowerInputs,
  type PowerCaseStat,
} from './goldenPower';
import { GoldenWriter, GZIP_TOTAL_THRESHOLD_BYTES } from './goldenWriter';

/** 产物根（相对仓库根） */
export const GOLDEN_ROOT = 'fixtures/golden';

export interface DumpOptions {
  repoRoot: string;
  outDir?: string;
  recordDir?: string;
  skipRecord?: boolean;
  quiet?: boolean;
}

export interface DumpResult {
  power: PowerCaseStat;
  domains: Record<string, { cases: number }>;
  gzipped: boolean;
  files: number;
  bytes: number;
  rawBytes: number;
  byPrefix: Record<string, { files: number; bytes: number }>;
}

const PREFIXES = [
  'power/',
  'cards/',
  'deckstring/',
  'rules/',
  'cloud/',
  'matches/',
  'arena/',
  'time/',
  'counters/',
];

/**
 * 录制跑要排除的测试文件。
 * goldenSelfCheck 断言的是**上一次**导出的产物，把它放进录制跑会形成死循环：
 * src/main 一改行为，旧金标立刻失配 → 录制跑红 → 导不出新金标。它属于 `npm test` 门禁。
 */
const RECORD_EXCLUDED = new Set(['goldenSelfCheck.test.js']);

/** `.test-dist` 下全部测试文件（排序，保证录制顺序稳定） */
export function testFilesOf(repoRoot: string): string[] {
  const root = path.join(repoRoot, '.test-dist/main/test');
  const out: string[] = [];
  const walk = (dir: string): void => {
    if (!fs.existsSync(dir)) return;
    for (const name of fs.readdirSync(dir).sort()) {
      const full = path.join(dir, name);
      if (fs.statSync(full).isDirectory()) walk(full);
      else if (name.endsWith('.test.js') && !RECORD_EXCLUDED.has(name)) out.push(full);
    }
  };
  walk(root);
  return out;
}

export function dumpGolden(opts: DumpOptions): DumpResult {
  const repoRoot = opts.repoRoot;
  const outDir = opts.outDir ?? path.join(repoRoot, GOLDEN_ROOT);
  const recordDir = opts.recordDir ?? path.join(repoRoot, '.test-dist/golden-record');
  const log = (msg: string): void => {
    if (!opts.quiet) console.log(msg);
  };

  if (!opts.skipRecord) {
    const files = testFilesOf(repoRoot);
    log(`[dump-golden] 录制：${files.length} 个测试文件`);
    recordPowerInputs({ repoRoot, recordDir, testFiles: files });
  } else {
    log('[dump-golden] --skip-record：复用已有录制');
  }

  const { cards, info } = loadBundledSnapshot(repoRoot);
  log(`[dump-golden] 卡库快照 ${info.locale} build=${info.build}（${info.cardCount} 张）`);

  const writer = new GoldenWriter(outDir);
  const power = dumpPower({
    repoRoot,
    recordDir,
    writer,
    snapshotCards: cards,
    snapshotInfo: info,
  });
  log(
    `[dump-golden] power：${power.cases} 个 case（真实 ${power.realCases}），` +
      `事件 ${power.events} 条，合并重复 ${power.duplicatesMerged} 条，超长跳过 ${power.oversizeSkipped} 条`,
  );

  const domains = dumpOtherDomains(repoRoot, writer);
  for (const [name, stat] of Object.entries(domains)) {
    log(`[dump-golden] ${name}：${stat.cases} 个 case`);
  }

  const rawBytes = writer.rawBytes();
  const byPrefix = writer.statsByPrefix(PREFIXES);
  writer.writeText(
    'MANIFEST.json',
    canonicalJsonFile({
      tz: GOLDEN_TZ,
      nowMs: GOLDEN_NOW_MS,
      cardsSnapshot: info,
      power: {
        cases: power.cases,
        realCases: power.realCases,
        events: power.events,
        vmSkipped: power.vmSkipped,
        duplicatesMerged: power.duplicatesMerged,
        oversizeSkipped: power.oversizeSkipped,
      },
      domains,
      gzipThresholdBytes: GZIP_TOTAL_THRESHOLD_BYTES,
    }),
  );
  writer.writeText('README.md', readme(power, domains, rawBytes));

  const committed = writer.commit();
  log(
    `[dump-golden] 落盘 ${committed.files} 个文件 / ${(committed.bytes / 1024 / 1024).toFixed(2)} MiB` +
      `（原始 ${(rawBytes / 1024 / 1024).toFixed(2)} MiB，gzip=${committed.gzipped}）→ ${outDir}`,
  );
  return {
    power,
    domains,
    gzipped: committed.gzipped,
    files: committed.files,
    bytes: committed.bytes,
    rawBytes,
    byPrefix,
  };
}

function readme(
  power: PowerCaseStat,
  domains: Record<string, { cases: number }>,
  rawBytes: number,
): string {
  const gz = rawBytes > GZIP_TOTAL_THRESHOLD_BYTES;
  return `<!-- 本文件由 \`npm run dump-golden\` 生成，勿手改 -->

# fixtures/golden —— TypeScript 实现的金标产物

Rust 重构（docs/rust/00-架构与阶段.md §2.3）的逐字段对拍基准。**先出金标再写实现**：
\`crates/hm-golden\` 读这里的每个 case，跑 hm-core / hm-data，与这里的 JSON 逐字节比对。

再生：\`npm run dump-golden\`（内部会 \`npm run build\` + \`npm run build:test\`，再跑一遍
带录制钩子的全量 \`node --test\`）。产物是**可重复**的：同一份源码跑两次字节相同。

## 目录

\`\`\`
fixtures/golden/
  MANIFEST.json                 本次导出的统计与卡库快照 build 号
  power/<case>/input.log        输入行（CRLF；按 meta.chunks 切回 feedPower 的批次）
  power/<case>/events.jsonl     PowerLogParser 逐事件输出（每行一条 canonical JSON）
  power/<case>/vm.json          喂完全部行后的 VM 快照（11 个键，见下）
  power/<case>/cards.json       该 case 注入的假卡库种子（cardsDb=fake 时才有）
  power/<case>/meta.json        来源测试 / 卡库口径 / 批次切分 / 输入 sha256 / 额外输入清单
  power/<case>/{decks.log,arena.log}
                                该 case 还喂了这两份日志时才有（见 meta.inputs）
  cards/snapshot-zhCN-sample.json  随包卡库快照的 50 张确定性抽样（按 sha256(id) 升序）
  deckstring/{vectors,random-valid,invalid}.json
  rules/secrets.json            每条 DSL 条件 × ctx 矩阵的判定表 + 触发表派生查询
  rules/pools.json              poolRules / drawPool / genPool / specialCounters 判定
  cloud/<endpoint>/{input.json,parsed.json}
  matches/<case>/{snapshot.json,wal.jsonl,archive.jsonl?,expected.json}
  arena/<case>/{Arena.log,Decks.log?,runs.json}
  time/vectors.json
  counters/vectors.json
\`\`\`

## 格式

- 所有 \`.json\` / \`.jsonl\` 都是 **canonical JSON**：对象键按 UTF-16 码元序、\`-0\` 写作 \`0\`、
  无任何多余空白、文件末尾一个换行。实现见 \`src/main/tools/canonicalJson.ts\`，
  口径锁在 \`src/main/test/canonicalJson.test.ts\`。
- \`vm.json\` 的键固定为
  \`game / deck / opp / secrets / grave / board / counters / effects / discover / bg / bgPool\`，
  取自 \`Tracker\` 的同名 VM getter。值为 \`null\` 表示该 getter 返回 null（不是「字段缺省」）。
- TS 侧 \`undefined\` 的可选字段在 JSON 里**不出现**；Rust 侧用
  \`Option<T> + skip_serializing_if\`，比对按「缺省 = 不存在」。
${gz ? '- 总大小超过 20 MiB，因此 `events.jsonl` 与 `input.log` 以 gzip 存为 `*.gz`（读取：`zlib.gunzipSync` / `flate2`）。\n' : '- 总大小未超过 20 MiB，`events.jsonl` 与 `input.log` 以明文存放（超阈值时导出器会自动改存 `*.gz`）。\n'}
## Power case 是怎么收集来的

既有约 1.5 万行引擎测试用 \`src/main/test/fixtures/powerLog.ts\` 的 DSL 就地拼行，
\`feedPower(\` 有近 700 处调用点，没有任何集中的 case 表。因此用**录制钩子**而不是手抄：

1. \`src/main/tools/goldenRecord.ts\` 被 \`node --import\` 预载进 \`node --test\` 的每个子进程；
2. 它包装 \`Tracker.prototype.feedPower\` 与 \`PowerLogParser.prototype.handleLine\`，
   把行序列（连同 \`catchup\` / \`catchupFinal\` 标志）按实例累积；
   用 \`node:test\` 的**根级 beforeEach/afterEach** 取当前用例名与文件；
   同时包装 \`CardsDb\` 的注入方法，录下该用例的假卡表；
3. \`dumpGolden\` 按 \`sha256(canonical(行序列 + 批次标志 + 假卡表))\` 去重——
   同一序列多次出现只留一份，全部来源测试名记在 \`meta.testNames\`；
4. 每个 case 用**干净的** \`Tracker\` 重放，因此 \`vm.json\` 描述的是
   「空状态 + 这串行 → 这个 VM」，与原测试里可能存在的其他前置无关。

**一行既有测试都没有改动。**

## 卡库

- \`meta.cardsDb = "fake"\`：该用例注入过假卡表，重放用它（\`cards.json\` 就是种子操作序列）；
- \`meta.cardsDb = "snapshot"\`：该用例没注入卡库，重放用随包 \`data/cards-snapshot-zhCN.json.gz\`
  （不联网），build 号记在 \`meta.cardsSnapshotBuild\` 与 \`MANIFEST.json\`；
- \`meta.cardsDb = "unavailable"\`：注入依赖磁盘 / 网络、无法序列化 —— 只出 \`events.jsonl\`，
  不出 \`vm.json\`（\`meta.hasVm = false\`）。

## 已消除的非确定性

金标必须「同一份源码跑两次字节相同」。以下来源逐条处理：

| 来源 | 处置 |
| --- | --- |
| \`Date.now()\`（\`turnStartedAt\` / \`matchStartedAt\` / 思考时长 / 重连快照 TTL） | \`Tracker\` 新增可注入的 \`now\` 字段（默认 \`Date.now\`，生产行为不变），导出与自检注入固定 \`GOLDEN_NOW_MS = 2026-09-19T12:00:00Z\` |
| 本地时区（\`hs/logTime\` 的自然日折叠按本地时区算） | 进程钉到 \`TZ=UTC\`（\`goldenClock.useGoldenTimezone\`） |
| 日志文件 mtime（\`ArenaLogParser.reset(sessionDir)\` 拿 \`Arena.log\` 的 mtime 当锚点） | 金标一律 \`reset()\` 不传目录 + 实时口径喂行，锚点即注入的固定时钟 |
| \`MatchStore.issues()\` / \`ArenaStore.issues()\` 的 \`ts\` 与 \`.corrupt-<ts>\` 备份文件名 | 落盘前剥 \`ts\`，\`backup\` 归一为 \`hasBackup: true\` |
| \`ArenaStore\` 的轮次 id（\`Date.now().toString(36) + Math.random()\`） | 按时间序归一为 \`run-0/1/2…\`，整棵 JSON 里的同串引用一起换（Rust 侧会生成自己的一套主键，这个字段本就不可比） |
| 对象键插入序 | canonical JSON 按码元序排序 |
| 随机卡组码 | 固定 seed 的 mulberry32 |
| 临时目录名 | 不进金标（仅用于构造 MatchStore / ArenaStore 的磁盘状态） |
| gzip 头 MTIME | Node \`zlib.gzipSync\` 恒写 0，同输入同档位输出逐字节确定 |

交叉校验见 \`src/main/test/goldenSelfCheck.test.ts\`：随机抽 20 个 power case 重放并断言与
落盘一致，且同一 case 连续重放两次字节相同。

## 本次导出

- power：${power.cases} 个 case（真实日志 ${power.realCases} 个），事件 ${power.events} 条，
  合并重复输入 ${power.duplicatesMerged} 条，超长跳过 ${power.oversizeSkipped} 条，无 vm 的 ${power.vmSkipped} 个。
${Object.entries(domains)
  .map(([name, stat]) => `- ${name}：${stat.cases} 个 case。`)
  .join('\n')}

## TS 侧已知偏差

发现 TS 有 bug 时不得在导出器里绕过：在对应 \`meta.json\` 写 \`knownDivergence\` 并同步修 TS。
本次导出没有登记任何 \`knownDivergence\`。
`;
}
