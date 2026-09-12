/**
 * 规则表与夹具 / 可选全量 HSJSON 的差异报告（N14）。
 * 只打印，不改仓库。人工审核后再更新规则表或重跑 build-rule-fixture。
 *
 * 用法：
 *   npm run build:test
 *   node scripts/rule-diff.mjs
 *   node scripts/rule-diff.mjs --cards path/to/cards.json
 */
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const require = createRequire(import.meta.url);
const tablesPath = path.join(root, '.test-dist', 'main', 'hs', 'ruleTables.js');
if (!fs.existsSync(tablesPath)) {
  console.error('rule-diff: missing .test-dist; run npm run build:test first');
  process.exit(1);
}

const { ALL_RULE_TABLES, allRuleCardIds } = require(tablesPath);
const fixturePath = path.join(root, 'src', 'main', 'test', 'fixtures', 'ruleCards.json');
const fixture = JSON.parse(fs.readFileSync(fixturePath, 'utf8'));
const fixtureIds = new Set(
  (Array.isArray(fixture) ? fixture : (fixture.cards ?? [])).map((c) => c.id).filter(Boolean),
);
const tableIds = new Set(allRuleCardIds());

const onlyTable = [...tableIds].filter((id) => !fixtureIds.has(id)).sort();
const onlyFixture = [...fixtureIds].filter((id) => !tableIds.has(id)).sort();

console.log(`rule-diff ${new Date().toISOString()}`);
console.log(
  `tables=${ALL_RULE_TABLES.length} tableIds=${tableIds.size} fixtureIds=${fixtureIds.size}`,
);
for (const table of ALL_RULE_TABLES) {
  const meta = [
    `verified=${table.verified}`,
    `src=${table.src}`,
    table.gameBuild ? `build=${table.gameBuild}` : 'build=unspecified',
    table.fetchedAt ? `fetched=${table.fetchedAt}` : 'fetched=unspecified',
    `support=${table.support ?? 'unspecified'}`,
  ].join(' ');
  console.log(`- ${table.name} (${table.ids.length}) ${meta}`);
}

if (onlyTable.length) {
  console.log(`ids in tables but not fixture (${onlyTable.length}): ${onlyTable.join(', ')}`);
}
if (onlyFixture.length) {
  console.log(`ids in fixture but not tables (${onlyFixture.length}): ${onlyFixture.join(', ')}`);
}

const cardsArg = process.argv.indexOf('--cards');
if (cardsArg >= 0 && process.argv[cardsArg + 1]) {
  const cards = JSON.parse(fs.readFileSync(process.argv[cardsArg + 1], 'utf8'));
  const live = new Set(cards.map((c) => c.id));
  const missingLive = [...tableIds].filter((id) => !live.has(id)).sort();
  if (missingLive.length) {
    console.log(`ids missing from --cards (${missingLive.length}): ${missingLive.join(', ')}`);
  } else {
    console.log('all table ids exist in --cards');
  }
}

if (onlyTable.length) process.exit(1);
console.log('RULE_DIFF_OK');
