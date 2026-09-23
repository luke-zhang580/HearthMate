/**
 * 规则表一致性夹具（C-12，B2-10 在 Rust 侧重建）：从 HearthstoneJSON 全量 enUS cards.json 抽出
 * `fixtures/rules/rule-cards.json`，供 `crates/hm-golden/tests/rule_tables.rs` 逐表核对
 * 「id 存在」与「类型 / 机制 / 系列 / 名称 / 卡文符合表语义」。
 *
 * 夹具收两类卡：
 *   1. 规则表引用到的 id —— 由 Rust 侧 `RuleSet::rule_tables()` 给出（跑一次
 *      `cargo test -p hm-golden --test rule_tables dump_rule_card_ids_for_fixture_script`，
 *      经 HM_RULE_IDS_OUT 写出），脚本不再手抄各表的 JSON 结构；
 *   2. 全部可收藏奥秘（奥秘触发表的语义核对与「新奥秘没进规则表」的覆盖检查要用）。
 *
 * 用法：
 *   node scripts/build-rule-fixture.mjs                          # 联网拉 cards.json
 *   node scripts/build-rule-fixture.mjs --cards path/to/cards.json   # 离线
 *   --out <file>   输出（缺省 fixtures/rules/rule-cards.json）
 *   --ids <file>   直接给 id 列表（JSON 数组），跳过 cargo
 *   --source <s>   写进夹具头的来源说明（缺省：URL 或 --cards 的文件名）
 * 表内 id 在 cards.json 中找不到时退出码 1 并列出——先改表再生成。
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..');

function arg(name) {
  const i = process.argv.indexOf(name);
  return i >= 0 ? process.argv[i + 1] : undefined;
}

const cardsPath = arg('--cards');
const outPath = arg('--out') ?? path.join(root, 'fixtures', 'rules', 'rule-cards.json');
const url = 'https://api.hearthstonejson.com/v1/latest/enUS/cards.json';

function ruleCardIds() {
  const given = arg('--ids');
  if (given) return JSON.parse(fs.readFileSync(given, 'utf8'));
  const tmp = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'hm-rule-ids-')), 'ids.json');
  execFileSync(
    'cargo',
    [
      'test',
      '-p',
      'hm-golden',
      '--test',
      'rule_tables',
      'dump_rule_card_ids_for_fixture_script',
      '--',
      '--exact',
    ],
    {
      cwd: root,
      stdio: ['ignore', 'inherit', 'inherit'],
      env: { ...process.env, HM_RULE_IDS_OUT: tmp, CARGO_INCREMENTAL: '0' },
    },
  );
  return JSON.parse(fs.readFileSync(tmp, 'utf8'));
}

let cards;
if (cardsPath) {
  cards = JSON.parse(fs.readFileSync(cardsPath, 'utf8'));
} else {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
  cards = await res.json();
}

const byId = new Map(cards.map((c) => [c.id, c]));

function clean(text) {
  return String(text || '')
    .replace(/\[x\]/gi, ' ')
    .replace(/<[^>]+>/g, ' ')
    .replace(/&nbsp;/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

function row(id, c) {
  const r = { id, name: c.name, type: c.type, cost: c.cost ?? 0 };
  if (c.id !== id) r.via = c.id;
  if (c.cardClass) r.cardClass = c.cardClass;
  if (Array.isArray(c.classes) && c.classes.length) r.classes = c.classes;
  if (Array.isArray(c.mechanics) && c.mechanics.length) r.mechanics = c.mechanics;
  if (Array.isArray(c.referencedTags) && c.referencedTags.length) {
    r.referencedTags = c.referencedTags;
  }
  if (Array.isArray(c.races) && c.races.length) r.races = c.races;
  else if (c.race) r.races = [c.race];
  if (c.spellSchool) r.spellSchool = c.spellSchool;
  if (c.rarity) r.rarity = c.rarity;
  if (c.set) r.set = c.set;
  if (c.collectible) r.collectible = true;
  const text = clean(c.text);
  if (text) r.text = text;
  return r;
}

const out = new Map();
const missing = [];
for (const id of ruleCardIds()) {
  // 表用剥前缀的基础 id；直接进核心系列的卡（如 CORE_CATA_002）没有裸 id，按别名回查
  const c = byId.get(id) ?? byId.get(`CORE_${id}`) ?? byId.get(`VAN_${id}`);
  if (!c) {
    missing.push(id);
    continue;
  }
  out.set(id, row(id, c));
}
for (const c of cards) {
  const secret = c.collectible && c.type === 'SPELL' && (c.mechanics ?? []).includes('SECRET');
  if (secret && !out.has(c.id)) out.set(c.id, row(c.id, c));
}

if (missing.length) {
  console.error(`规则表里有 ${missing.length} 个 id 在 cards.json 中不存在：`);
  for (const id of missing) console.error('  ' + id);
  process.exit(1);
}

const rows = [...out.values()].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
const today = new Date().toISOString().slice(0, 10);
const source = arg('--source') ?? (cardsPath ? path.basename(cardsPath) : url);
const doc = { source, generated: today, cards: rows };
fs.mkdirSync(path.dirname(outPath), { recursive: true });
// 生成物必须自带仓库格式（format:check 覆盖 fixtures/rules/），做法与 build-genpool.mjs 一致
const prettier = await import('prettier');
const prettierCfg = (await prettier.resolveConfig(outPath)) ?? {};
const text = await prettier.format(JSON.stringify(doc, null, 2) + '\n', {
  ...prettierCfg,
  filepath: outPath,
});
fs.writeFileSync(outPath, text);
console.log(`wrote ${rows.length} cards to ${path.relative(root, outPath)}`);
