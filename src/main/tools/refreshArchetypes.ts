/**
 * archetypes.json 半自动刷新助手（D6）。用法：npm run refresh-archetypes
 *
 * 产出（不改动 data/archetypes.json 本体）：
 *   1. data/archetypes.draft.json —— 云端 top 原型草稿（含核心卡候选、携带率、双语卡名、职业推断）
 *   2. 终端对账报告 —— 本地疑似过期条目 / 云端有而本地没有的原型 / 本地核心卡未知 id
 * 人工据此增删 data/archetypes.json（权重、excludeCards、中文名仍由人定）。
 * 数据源与应用内云统计同一套 Firestone 公开端点（legend-diamond / last-patch 切片）。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import { fetchBytesLimited, fetchJsonLimited } from '../fetchSafe';
import { DEFAULT_CLOUD_ENDPOINTS, fillEndpointTemplate } from '../cloudEndpoints';
import { CONSTRUCTED_FORMAT, type ConstructedCardDataRow } from '../cloudParse';
import {
  coreCardCandidates,
  diffArchetypes,
  draftArchetype,
  localArchetypesLite,
  parseOverviewArchetypes,
} from '../archetypesRefresh';

const RANK = 'legend-diamond';
const TIME = 'last-patch';
const TOP_N = 24;
const MAX_BYTES = 32 * 1024 * 1024;
const FETCH_OPTS = { timeoutMs: 30_000, maxAttempts: 3, maxBytes: MAX_BYTES } as const;

function cloudUrl(pathTemplate: string, vars: Record<string, string>): string {
  return `${DEFAULT_CLOUD_ENDPOINTS.base}/${fillEndpointTemplate(pathTemplate, vars)}`;
}

/** .gz.json 端点：先按明文解析，失败再 gunzip（与 cloudStats 同口径） */
async function fetchMaybeGzJson(url: string): Promise<unknown> {
  const buf = await fetchBytesLimited(url, FETCH_OPTS);
  const text = buf.toString('utf8');
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return JSON.parse(
      zlib.gunzipSync(buf, { maxOutputLength: MAX_BYTES }).toString('utf8'),
    ) as unknown;
  }
}

interface HsjsonCard {
  id?: string;
  name?: string;
  cardClass?: string;
}

async function fetchHsjson(locale: string): Promise<Map<string, HsjsonCard>> {
  const url = `https://api.hearthstonejson.com/v1/latest/${locale}/cards.collectible.json`;
  const json = await fetchJsonLimited(url, FETCH_OPTS);
  const map = new Map<string, HsjsonCard>();
  if (Array.isArray(json)) {
    for (const c of json as HsjsonCard[]) {
      if (c && typeof c.id === 'string') map.set(c.id, c);
    }
  }
  return map;
}

async function main(): Promise<void> {
  console.log(`fetching HearthstoneJSON card DB (enUS/zhCN) ...`);
  const [en, zh] = await Promise.all([fetchHsjson('enUS'), fetchHsjson('zhCN')]);
  console.log(`  ${en.size} collectible cards`);
  const cardExists = (id: string): boolean => en.has(id);

  console.log(`fetching constructed archetype overview (${RANK}/${TIME}) ...`);
  const overview = await fetchMaybeGzJson(
    cloudUrl(DEFAULT_CLOUD_ENDPOINTS.constructedOverviewPath, {
      format: CONSTRUCTED_FORMAT,
      rank: RANK,
      time: TIME,
    }),
  );
  const top = parseOverviewArchetypes(overview).slice(0, TOP_N);
  if (top.length === 0) {
    console.error('overview 返回空原型列表——上游端点可能变更，中止（不产草稿）');
    process.exitCode = 1;
    return;
  }
  console.log(`  top ${top.length} archetypes by games`);

  const drafts = [];
  for (const a of top) {
    const detail = await fetchMaybeGzJson(
      cloudUrl(DEFAULT_CLOUD_ENDPOINTS.constructedArchetypePath, {
        format: CONSTRUCTED_FORMAT,
        rank: RANK,
        time: TIME,
        id: String(a.id),
      }),
    ).catch((err: unknown) => {
      console.warn(
        `  ! archetype ${a.name} detail failed:`,
        err instanceof Error ? err.message : err,
      );
      return null;
    });
    const rows =
      detail &&
      typeof detail === 'object' &&
      Array.isArray((detail as { cardsData?: unknown }).cardsData)
        ? ((detail as { cardsData: ConstructedCardDataRow[] }).cardsData ?? [])
        : [];
    const candidates = coreCardCandidates(rows, a.totalGames, cardExists);
    drafts.push(
      draftArchetype(a, candidates, {
        classOf: (id) => en.get(id)?.cardClass,
        nameEn: (id) => en.get(id)?.name,
        nameZh: (id) => zh.get(id)?.name,
      }),
    );
    process.stdout.write(`\r  details ${drafts.length}/${top.length}`);
  }
  console.log();

  const outPath = path.join(process.cwd(), 'data', 'archetypes.draft.json');
  fs.writeFileSync(
    outPath,
    JSON.stringify(
      {
        _draft: true,
        _comment:
          '由 npm run refresh-archetypes 生成的草稿，供人工合并进 archetypes.json 用；应用不读取本文件。perGame=平均每局携带份数；klass=null 表示职业推断不确定；zh 名待翻译。',
        generatedAt: new Date().toISOString(),
        slice: { format: CONSTRUCTED_FORMAT, rank: RANK, time: TIME },
        archetypes: drafts,
      },
      null,
      2,
    ),
  );
  console.log(`draft -> ${outPath}`);

  const localPath = path.join(process.cwd(), 'data', 'archetypes.json');
  const local = localArchetypesLite(JSON.parse(fs.readFileSync(localPath, 'utf8')));
  const report = diffArchetypes(local, top, cardExists);
  console.log('\n=== 对账报告（人工核对，脚本不改 archetypes.json）===');
  console.log(`本地条目 ${local.length}；云端 top ${top.length}`);
  if (report.likelyStale.length) {
    console.log(`\n疑似过期（云端 top 中找不到同名）：`);
    for (const s of report.likelyStale) console.log(`  - ${s.id}（${s.nameEn ?? '无 en 名'}）`);
  }
  if (report.missingLocally.length) {
    console.log(`\n云端有而本地没有（候选新增，见草稿）：`);
    for (const m of report.missingLocally)
      console.log(`  + ${m.name}（${m.totalGames} 局，cloudId=${m.cloudId}）`);
  }
  if (report.unknownCoreCards.length) {
    console.log(`\n本地 coreCards 中 HSJSON 查不到的 id：`);
    for (const u of report.unknownCoreCards) console.log(`  ? ${u.archetypeId}: ${u.cardId}`);
  } else {
    console.log('\n本地 coreCards 全部通过 HSJSON 校验');
  }
}

void main().catch((err: unknown) => {
  console.error(err);
  process.exitCode = 1;
});
