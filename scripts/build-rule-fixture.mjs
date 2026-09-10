/**
 * 从 HearthstoneJSON 全量 cards.json 抽取规则表夹具（C-12）：
 * 只保留 ALL_RULE_TABLES 引用到的 id，写成 src/main/test/fixtures/ruleCards.json。
 * ruleTables.test 用它核对「id 存在」与「类型 / 机制 / 名称符合表语义」。
 *
 * 用法：
 *   npm run build:test                       # 先编译，脚本从 .test-dist 读表
 *   node scripts/build-rule-fixture.mjs      # 联网拉 cards.json
 *   node scripts/build-rule-fixture.mjs --cards path/to/cards.json   # 离线
 * 表内 id 在卡库里找不到时退出码 1 并列出——先改表再生成。
 */
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..');
const require = createRequire(import.meta.url);

function arg(name) {
  const i = process.argv.indexOf(name);
  return i >= 0 ? process.argv[i + 1] : undefined;
}

const cardsPath = arg('--cards');
const outPath =
  arg('--out') ?? path.join(root, 'src', 'main', 'test', 'fixtures', 'ruleCards.json');
const url = 'https://api.hearthstonejson.com/v1/latest/enUS/cards.json';

let cards;
if (cardsPath) {
  cards = JSON.parse(fs.readFileSync(cardsPath, 'utf8'));
} else {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
  cards = await res.json();
}

const tablesMod = path.join(root, '.test-dist', 'main', 'hs', 'ruleTables.js');
if (!fs.existsSync(tablesMod)) {
  console.error('缺少 .test-dist/main/hs/ruleTables.js：先 npm run build:test');
  process.exit(2);
}
const { allRuleCardIds } = require(tablesMod);
const ids = allRuleCardIds();

const byId = new Map(cards.map((c) => [c.id, c]));
function clean(text) {
  return String(text || '')
    .replace(/\[x\]/gi, ' ')
    .replace(/<[^>]+>/g, ' ')
    .replace(/&nbsp;/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

const out = [];
const missing = [];
for (const id of ids) {
  // 表用剥前缀的基础 id；直接进核心系列的卡（如 CORE_CATA_002 卡莉亚）没有裸 id，按别名回查
  const c = byId.get(id) ?? byId.get(`CORE_${id}`) ?? byId.get(`VAN_${id}`);
  if (!c) {
    missing.push(id);
    continue;
  }
  const row = { id, name: c.name, type: c.type, cost: c.cost ?? 0 };
  if (c.id !== id) row.via = c.id;
  if (c.cardClass) row.cardClass = c.cardClass;
  if (Array.isArray(c.classes) && c.classes.length) row.classes = c.classes;
  if (Array.isArray(c.mechanics) && c.mechanics.length) row.mechanics = c.mechanics;
  if (Array.isArray(c.races) && c.races.length) row.races = c.races;
  else if (c.race) row.races = [c.race];
  if (c.spellSchool) row.spellSchool = c.spellSchool;
  if (c.rarity) row.rarity = c.rarity;
  if (c.set) row.set = c.set;
  if (c.collectible) row.collectible = true;
  const text = clean(c.text);
  if (text) row.text = text;
  out.push(row);
}

if (missing.length) {
  console.error(`规则表里有 ${missing.length} 个 id 在 cards.json 中不存在：`);
  for (const id of missing) console.error('  ' + id);
  process.exit(1);
}

const today = new Date().toISOString().slice(0, 10);
const doc = { source: cardsPath ? path.basename(cardsPath) : url, generated: today, cards: out };
fs.mkdirSync(path.dirname(outPath), { recursive: true });
// 仓库门禁跑 prettier --check（ci.yml 的 npm run format:check），而 outPath 在 src/ 下、
// 不在 .prettierignore 里：JSON.stringify(…, 2) 的展开数组过不了 prettier（它会把能放下的
// 数组折成一行）。生成物必须自带仓库格式，否则每次重生成规则夹具都要手动补跑 prettier --write，
// 且本地 pre-push 不跑 format:check，只有推上去才会红。做法与 scripts/build-genpool.mjs 一致。
const prettier = await import('prettier');
const prettierCfg = (await prettier.resolveConfig(outPath)) ?? {};
const text = await prettier.format(JSON.stringify(doc, null, 2) + '\n', {
  ...prettierCfg,
  filepath: outPath,
});
fs.writeFileSync(outPath, text);
console.log(`wrote ${out.length} cards to ${path.relative(root, outPath)}`);
