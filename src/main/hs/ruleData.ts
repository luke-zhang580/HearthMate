/**
 * 规则表的外置载入（C-12 续）。奥秘触发 / 复活与抽牌池 / 计数器 / 生成池 / oracle /
 * 手牌联动这些表每个新系列都要改，此前全写死在 TS 里——扩展、轮换、客户端更新都得发版。
 * 现在它们住在 `data/rules/*.json`，每份自带 `schema` / `gameBuild` / `generatedAt`，
 * 代码启动时读一次。
 *
 * 失败策略：读不到 / 解析失败 / schema 不符一律降级为空表并留痕（ruleDataIssues），
 * 绝不用半份表继续跑——奥秘助手宁可什么都不排除，也不能按残表误排除。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';

export interface RuleFileMeta {
  schema: string;
  /** 核对时所对照的游戏 / 客户端 build */
  gameBuild: string;
  /** 本文件生成时间 YYYY-MM-DD */
  generatedAt: string;
}

const issues: string[] = [];
/** 载入过程中出现的问题（文件缺失 / JSON 坏 / schema 不符）；正常为空 */
export function ruleDataIssues(): readonly string[] {
  return issues;
}

/**
 * data/rules 的位置：编译产物在 <appRoot>/dist/main/hs 或 <repo>/.test-dist/main/hs，
 * 两者都是三层，因此统一按 __dirname 上溯三级；再以 cwd 兜底（脚本 / 工具路径）。
 */
function candidateDirs(): string[] {
  const out = [path.resolve(__dirname, '..', '..', '..', 'data', 'rules')];
  const cwd = path.resolve(process.cwd(), 'data', 'rules');
  if (!out.includes(cwd)) out.push(cwd);
  return out;
}

let cachedGameBuild = '';

/** 读一份规则文件；失败返回 null 并记入 issues。 */
export function loadRuleFile<T extends object>(fileName: string, schema: string): T | null {
  let lastError = 'not found';
  for (const dir of candidateDirs()) {
    const file = path.join(dir, fileName);
    let text: string;
    try {
      text = fs.readFileSync(file, 'utf8');
    } catch (err) {
      lastError = (err as NodeJS.ErrnoException)?.code ?? String(err);
      continue;
    }
    let parsed: unknown;
    try {
      parsed = JSON.parse(text);
    } catch (err) {
      lastError = `bad JSON (${err instanceof Error ? err.message : String(err)})`;
      break;
    }
    if (!parsed || typeof parsed !== 'object') {
      lastError = 'not an object';
      break;
    }
    const meta = parsed as Partial<RuleFileMeta>;
    if (meta.schema !== schema) {
      lastError = `schema ${String(meta.schema)} ≠ ${schema}`;
      break;
    }
    if (typeof meta.gameBuild === 'string' && meta.gameBuild && !cachedGameBuild) {
      cachedGameBuild = meta.gameBuild;
    }
    return parsed as T;
  }
  issues.push(`${fileName}: ${lastError}`);
  console.warn(`[rules] ${fileName} 载入失败（${lastError}），该表按空表降级`);
  return null;
}

/** 规则表对应的游戏 build（ruleMeta 用它填 RuleTable.gameBuild）；未载入时空串 */
export function ruleGameBuild(): string {
  return cachedGameBuild;
}

/** 只留字符串键 → 字符串值的条目（载入的 JSON 是外部数据，不可信） */
export function stringRecord(raw: unknown): Record<string, string> {
  const out: Record<string, string> = {};
  if (!raw || typeof raw !== 'object') return out;
  for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
    if (typeof v === 'string' && v) out[k] = v;
  }
  return out;
}

/** 只留字符串数组条目 */
export function stringListRecord(raw: unknown): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  if (!raw || typeof raw !== 'object') return out;
  for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
    if (Array.isArray(v)) out[k] = v.filter((item): item is string => typeof item === 'string');
  }
  return out;
}

/** 只留对象值条目（过滤器类表：结构由各消费方自行收窄） */
export function objectRecord<T>(raw: unknown): Record<string, T> {
  const out: Record<string, T> = {};
  if (!raw || typeof raw !== 'object') return out;
  for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
    if (v && typeof v === 'object' && !Array.isArray(v)) out[k] = v as T;
  }
  return out;
}

/** 字符串数组 → 只读 Set */
export function stringSet(raw: unknown): ReadonlySet<string> {
  return new Set(
    Array.isArray(raw) ? raw.filter((item): item is string => typeof item === 'string') : [],
  );
}
