/**
 * 生成随包内置卡库快照（D1）：data/cards-snapshot-{zhCN,enUS}.json.gz。
 *
 * 首装且离线时 CardsDb 先解压这份快照顶上，界面不再整屏原始 cardId；随后后台照常拉最新卡库。
 * 裁剪规则**不在本脚本里重写**，直接复用运行期的 src/main/cardsSnapshot.ts（Node 的 TS 类型剥离
 * 可以直接 import 该文件，无需先 npm run build），否则快照与在线缓存的字段口径会悄悄漂移。
 *
 * 用法：
 *   node scripts/build-cards-snapshot.mjs                    # 联网拉 zhCN + enUS
 *   node scripts/build-cards-snapshot.mjs --locale zhCN      # 只出一份
 *   node scripts/build-cards-snapshot.mjs --cards-zhCN <f> --cards-enUS <f> --build 251952
 *                                                            # 离线夹具（不联网）
 *   --out <dir>      输出目录（缺省 <repo>/data，按脚本位置解析，不看 cwd）
 *   --max-mb <n>     单份上限（缺省 3）；超限视为失败，避免安装包悄悄变胖
 *
 * 网络不可用时脚本不抛栈：打印「快照未生成」并以退出码 1 结束，已有快照保持原样。
 */
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';

const gzip = promisify(zlib.gzip);
const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..');

const {
  mapHsjsonCards,
  encodeCardsSnapshot,
  cardsSnapshotFileName,
  parseHsjsonBuild,
  hsjsonCardsUrl,
  HSJSON_LATEST_INDEX_URL,
  CARDS_SNAPSHOT_VERSION,
} = await import(path.join(root, 'src', 'main', 'cardsSnapshot.ts'));

function arg(name) {
  const i = process.argv.indexOf(name);
  return i >= 0 ? process.argv[i + 1] : undefined;
}

const outDir = arg('--out') ?? path.join(root, 'data');
const maxBytes = Math.round(Number(arg('--max-mb') ?? 3) * 1024 * 1024);
const onlyLocale = arg('--locale');
const locales = (onlyLocale ? [onlyLocale] : ['zhCN', 'enUS']).filter(Boolean);

async function fetchText(url) {
  const res = await fetch(url, { headers: { 'User-Agent': 'Mozilla/5.0 HearthMate' } });
  if (!res.ok) throw new Error(`${url} -> HTTP ${res.status}`);
  return res.text();
}

/** build 号：离线夹具可用 --build 指定；否则读 /v1/latest/ 目录索引 */
async function resolveBuild() {
  const explicit = arg('--build');
  if (explicit) {
    const n = Number(explicit);
    if (!Number.isSafeInteger(n) || n <= 0) throw new Error('--build 须为正整数');
    return n;
  }
  const build = parseHsjsonBuild(await fetchText(HSJSON_LATEST_INDEX_URL));
  if (!build) throw new Error(`无法从 ${HSJSON_LATEST_INDEX_URL} 解析 build 号`);
  return build;
}

/** 某语言的原始 cards.json：优先 --cards-<locale> 夹具，否则联网 */
async function loadRawCards(locale) {
  const fixture = arg(`--cards-${locale}`);
  if (fixture) return JSON.parse(fs.readFileSync(fixture, 'utf8'));
  return JSON.parse(await fetchText(hsjsonCardsUrl(locale)));
}

async function main() {
  const build = await resolveBuild();
  const generatedAt = new Date().toISOString().slice(0, 10);
  fs.mkdirSync(outDir, { recursive: true });
  const report = [];
  for (const locale of locales) {
    const cards = mapHsjsonCards(await loadRawCards(locale));
    const gz = await gzip(
      Buffer.from(
        encodeCardsSnapshot({ v: CARDS_SNAPSHOT_VERSION, locale, build, generatedAt, cards }),
        'utf8',
      ),
      {
        level: zlib.constants.Z_BEST_COMPRESSION,
      },
    );
    if (gz.length > maxBytes) {
      throw new Error(
        `${locale} 快照 ${(gz.length / 1024 / 1024).toFixed(2)} MB 超出上限 ${(maxBytes / 1024 / 1024).toFixed(2)} MB`,
      );
    }
    const file = path.join(outDir, cardsSnapshotFileName(locale));
    fs.writeFileSync(file, gz);
    report.push({ locale, cards: cards.length, bytes: gz.length, file });
  }
  console.log(`HearthstoneJSON build ${build}（${generatedAt}）`);
  for (const r of report) {
    console.log(
      `  ${r.locale}: ${r.cards} 张，${(r.bytes / 1024 / 1024).toFixed(2)} MB → ${path.relative(root, r.file)}`,
    );
  }
}

try {
  await main();
} catch (err) {
  console.error('[cards-snapshot] 快照未生成：', err instanceof Error ? err.message : err);
  process.exitCode = 1;
}
