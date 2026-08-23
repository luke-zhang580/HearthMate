/**
 * Firestone 公开统计端点配置：内置默认 + 用户覆盖 + 本机解包热修。
 */
import * as fs from 'node:fs';
import { PATCHES_CONFIG_URL } from './cloudSlices';
import type { FirestonePack } from './firestoneExtract';

/* ---------- 端点配置集中 + 用户覆盖（P2-20b） ---------- */

/**
 * Firestone 公开端点统一配置。路径为模板，占位符 {mmr}/{time}/{mode}/{format}/{rank}/{id}
 * 由白名单切片值填充（值全部来自 cloudSlices 白名单或数值 id，无需转义）。
 * 上游改路径时用户可在 userData/cloud-endpoints.json 覆盖任意字段过渡，无需等发版。
 */
export interface CloudEndpointsConfig {
  base: string;
  bgHeroOverviewPath: string;
  arenaCardsPath: string;
  arenaDraftPath: string;
  arenaClassesPath: string;
  constructedOverviewPath: string;
  constructedArchetypePath: string;
  arenaDiscoverPath: string;
}

/** 用户覆盖文件名（userData 下）；协调层用 loadCloudEndpointsConfig 读取后注入服务 */
export const CLOUD_ENDPOINTS_FILE = 'cloud-endpoints.json';

export const DEFAULT_CLOUD_ENDPOINTS: Readonly<CloudEndpointsConfig> = Object.freeze({
  base: 'https://static.zerotoheroes.com/api',
  bgHeroOverviewPath: 'bgs/hero-stats/{mmr}/{time}/overview-from-hourly.gz.json',
  arenaCardsPath: 'arena/stats/cards/{mode}/{time}/{context}.gz.json',
  arenaDraftPath: 'arena/stats/draft/{mode}/{time}/{context}.gz.json',
  arenaClassesPath: 'arena/stats/classes/{mode}/{time}/overview.gz.json',
  constructedOverviewPath:
    'constructed/stats/archetypes/{format}/{rank}/{time}/overview-from-hourly.gz.json',
  constructedArchetypePath:
    'constructed/stats/archetypes/{format}/{rank}/{time}/archetype/{id}.gz.json',
  arenaDiscoverPath: 'arena/stats/discover/latest.gz.json',
});

/** 每个路径字段必须保留的占位符；缺占位符会让切片系统失效，按非法覆盖处理。 */
const ENDPOINT_PATH_PLACEHOLDERS: Record<
  Exclude<keyof CloudEndpointsConfig, 'base'>,
  readonly string[]
> = {
  bgHeroOverviewPath: ['{mmr}', '{time}'],
  arenaCardsPath: ['{mode}', '{time}'],
  arenaDraftPath: ['{mode}', '{time}'],
  arenaClassesPath: ['{mode}', '{time}'],
  constructedOverviewPath: ['{format}', '{rank}', '{time}'],
  constructedArchetypePath: ['{format}', '{rank}', '{time}', '{id}'],
  arenaDiscoverPath: [],
};

function isValidEndpointBase(v: unknown): v is string {
  if (typeof v !== 'string' || v.length === 0 || v.length > 2048) return false;
  if (v.includes('?') || v.includes('#')) return false;
  try {
    return new URL(v).protocol === 'https:';
  } catch {
    return false;
  }
}

function isValidEndpointPath(v: unknown, placeholders: readonly string[]): v is string {
  if (typeof v !== 'string' || v.length === 0 || v.length > 2048) return false;
  // eslint-disable-next-line no-control-regex
  if (/[\s\u0000-\u001f]/.test(v)) return false;
  if (v.includes('://') || v.startsWith('/') || v.includes('..')) return false;
  return placeholders.every((p) => v.includes(p));
}

export interface CloudEndpointsLoadResult {
  config: CloudEndpointsConfig;
  /** 用户文件里被采纳的字段 */
  overridden: (keyof CloudEndpointsConfig)[];
  /** 用户文件里存在但校验失败、已回退内置的字段 */
  rejected: (keyof CloudEndpointsConfig)[];
}

/**
 * 读取用户端点覆盖文件（参考 metaStats 用户文件覆盖先例：用户值优先、内置兜底）。
 * 文件缺失/损坏 → 全内置；逐字段校验：base 必须 https 且无 query/hash，
 * 路径必须相对、无空白控制符/../、且保留该字段全部占位符；非法字段回退内置。
 */
export function loadCloudEndpointsConfig(
  file: string,
  defaults: CloudEndpointsConfig = DEFAULT_CLOUD_ENDPOINTS,
): CloudEndpointsLoadResult {
  const config: CloudEndpointsConfig = { ...defaults };
  const overridden: (keyof CloudEndpointsConfig)[] = [];
  const rejected: (keyof CloudEndpointsConfig)[] = [];
  let raw: unknown;
  try {
    if (!fs.existsSync(file)) return { config, overridden, rejected };
    raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch {
    return { config, overridden, rejected };
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw))
    return { config, overridden, rejected };
  const o = raw as Record<string, unknown>;
  if (o.base !== undefined) {
    if (isValidEndpointBase(o.base)) {
      config.base = o.base;
      overridden.push('base');
    } else {
      rejected.push('base');
    }
  }
  for (const key of Object.keys(ENDPOINT_PATH_PLACEHOLDERS) as Array<
    Exclude<keyof CloudEndpointsConfig, 'base'>
  >) {
    const value = o[key];
    if (value === undefined) continue;
    if (isValidEndpointPath(value, ENDPOINT_PATH_PLACEHOLDERS[key])) {
      config[key] = value;
      overridden.push(key);
    } else {
      rejected.push(key);
    }
  }
  return { config, overridden, rejected };
}

/** 模板占位符填充；未知占位符原样保留（便于测试与排错时暴露配置问题） */
export function fillEndpointTemplate(template: string, vars: Record<string, string>): string {
  return template.replace(/\{(\w+)\}/g, (whole, key: string) => vars[key] ?? whole);
}

/** 解包路径已带 ?v=6 时不再追加，避免 `?v=4?v=4`。 */
export function appendQueryIfBare(url: string, query: string): string {
  if (!url || url.includes('?')) return url;
  const q = query.replace(/^\?/, '');
  return q ? `${url}?${q}` : url;
}

export function firestonePatchesUrl(pack: FirestonePack | undefined): string | undefined {
  const u = pack?.endpoints?.patches?.trim();
  return u === PATCHES_CONFIG_URL ? u : undefined;
}

const FIRESTONE_API_PREFIX = 'https://static.zerotoheroes.com/api/';

const FIRESTONE_PLACEHOLDERS: ReadonlyArray<readonly [string, string]> = [
  ['%modeFilter%', '{mode}'],
  ['%timePeriod%', '{time}'],
  ['%timeSuffix%', '{time}'],
  ['%context%', '{context}'],
  ['%mmr-folder%', '{mmr}'],
  ['%anomaly%', ''],
  ['%format%', '{format}'],
  ['%rank%', '{rank}'],
];

const FIRESTONE_ENDPOINT_FIELDS: ReadonlyArray<{
  pack: keyof NonNullable<FirestonePack['endpoints']>;
  config: Exclude<keyof CloudEndpointsConfig, 'base'>;
}> = [
  { pack: 'arenaCards', config: 'arenaCardsPath' },
  { pack: 'arenaDraft', config: 'arenaDraftPath' },
  { pack: 'arenaClasses', config: 'arenaClassesPath' },
  { pack: 'discoveryPool', config: 'arenaDiscoverPath' },
  { pack: 'bgHero', config: 'bgHeroOverviewPath' },
];

/**
 * 把本机 Firestone 解包里的绝对 URL（含 %modeFilter% / ?v=6）转成我们的相对路径模板。
 * 不认 GitHub，只认解包；占位符对不上或非 zerotoheroes CDN 则丢弃。
 */
export function firestoneUrlToCloudPath(raw: string): { base: string; path: string } | undefined {
  const url = raw.trim().replace(/[`'"]/g, '');
  if (!url.startsWith(FIRESTONE_API_PREFIX)) return undefined;
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== 'https:' || parsed.hostname !== 'static.zerotoheroes.com') {
      return undefined;
    }
  } catch {
    return undefined;
  }
  let path = url.slice(FIRESTONE_API_PREFIX.length);
  for (const [from, to] of FIRESTONE_PLACEHOLDERS) path = path.split(from).join(to);
  path = path.replace(/\/{2,}/g, '/');
  if (!path || path.includes('%') || path.startsWith('/') || path.includes('..')) return undefined;
  return { base: 'https://static.zerotoheroes.com/api', path };
}

export function cloudEndpointsFromFirestonePack(pack: FirestonePack | undefined): {
  config: Partial<CloudEndpointsConfig>;
  applied: (keyof CloudEndpointsConfig)[];
} {
  const config: Partial<CloudEndpointsConfig> = {};
  const applied: (keyof CloudEndpointsConfig)[] = [];
  if (!pack?.endpoints) return { config, applied };
  for (const { pack: packKey, config: configKey } of FIRESTONE_ENDPOINT_FIELDS) {
    const raw = pack.endpoints[packKey];
    if (!raw) continue;
    const parsed = firestoneUrlToCloudPath(raw);
    if (!parsed) continue;
    if (!isValidEndpointPath(parsed.path, ENDPOINT_PATH_PLACEHOLDERS[configKey])) continue;
    config[configKey] = parsed.path;
    applied.push(configKey);
  }
  if (applied.length && isValidEndpointBase(FIRESTONE_API_PREFIX.replace(/\/+$/, ''))) {
    config.base = 'https://static.zerotoheroes.com/api';
  }
  return { config, applied };
}

export function mergeCloudEndpoints(
  defaults: CloudEndpointsConfig,
  patch: Partial<CloudEndpointsConfig>,
): CloudEndpointsConfig {
  return { ...defaults, ...patch };
}
