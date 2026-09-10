import { HttpStatusError } from './fetchSafe';

/**
 * 发行版本比较（无 electron 依赖，便于单测）。
 * 只认 major.minor.patch，可选 v 前缀与 -pre 标识；解析失败视为不更新。
 */
export function isNewerVersion(remote: string, local: string): boolean {
  const parse = (v: string): [number, number, number, string] | null => {
    const m = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$/.exec(v.trim());
    return m ? [Number(m[1]), Number(m[2]), Number(m[3]), m[4] ?? ''] : null;
  };
  const r = parse(remote);
  const l = parse(local);
  if (!r || !l) return false;
  for (let i = 0; i < 3; i++) {
    const rv = r[i] as number;
    const lv = l[i] as number;
    if (rv !== lv) return rv > lv;
  }
  // 同核心版本：稳定版高于预发行；两个预发行按标识符字典序做保守比较。
  if (!r[3] && l[3]) return true;
  if (r[3] && !l[3]) return false;
  return r[3] > l[3];
}

/** GitHub latest tag：比本地新则返回规范化 `vX.Y.Z`；否则 undefined */
export function newerReleaseTag(tagName: unknown, localVersion: string): string | undefined {
  const tag = typeof tagName === 'string' ? tagName.trim() : '';
  if (!tag) return undefined;
  const remote = tag.replace(/^v/i, '');
  const local = localVersion.replace(/^v/i, '');
  if (!remote || !isNewerVersion(remote, local)) return undefined;
  return `v${remote}`;
}

/** GitHub latest 发行接口；仅放行 `owner/repo`，空串与脏路径不发网 */
export function githubReleasesLatestUrl(ownerRepo: string): string | undefined {
  const repo = ownerRepo.trim();
  if (!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repo)) return undefined;
  return `https://api.github.com/repos/${repo}/releases/latest`;
}

export function githubReleaseTagName(data: unknown): unknown {
  if (!data || typeof data !== 'object' || Array.isArray(data)) return undefined;
  return (data as { tag_name?: unknown }).tag_name;
}

export function updateCheckAllowed(url: string | undefined, checkUpdates: boolean): url is string {
  return !!url && checkUpdates;
}

export function githubReleaseShouldNotify(tag: string | undefined): tag is string {
  return !!tag;
}

export const GITHUB_RELEASES_USER_AGENT = 'HearthMate';

export function githubReleasesFetchHeaders(): { Accept: string; 'User-Agent': string } {
  return { Accept: 'application/vnd.github+json', 'User-Agent': GITHUB_RELEASES_USER_AGENT };
}

export function updateSourceConfigured(ownerRepo: string): boolean {
  return !!githubReleasesLatestUrl(ownerRepo);
}

/** 运行期覆盖更新检查源的环境变量名（开发 / 自建发布仓库时用） */
export const UPDATE_REPO_ENV = 'HEARTHMATE_UPDATE_REPO';

/** package.json 里的构建期常量 `hearthmate.updateRepo`；缺省 / 非字符串回空串 */
export function readPackageUpdateRepo(json: string): string {
  try {
    const pkg = JSON.parse(json) as { hearthmate?: { updateRepo?: unknown } };
    const v = pkg.hearthmate?.updateRepo;
    return typeof v === 'string' ? v.trim() : '';
  } catch {
    return '';
  }
}

/**
 * 更新检查源解析（E-07 / ROADMAP D3）：环境变量 HEARTHMATE_UPDATE_REPO 优先，其次 package.json 的
 * `hearthmate.updateRepo`（打包时随 package.json 进 asar，即构建期常量）。两者都必须是 `owner/repo`
 * 形状，否则视为未配置（回空串 → 不检查更新，设置页开关呈禁用态）。读取 package.json 失败同样回空串。
 */
export function resolveUpdateRepo(
  env: Record<string, string | undefined>,
  readPackageJson: () => string,
): string {
  const fromEnv = (env[UPDATE_REPO_ENV] ?? '').trim();
  if (fromEnv) return updateSourceConfigured(fromEnv) ? fromEnv : '';
  let pkgJson: string;
  try {
    pkgJson = readPackageJson();
  } catch {
    return '';
  }
  const fromPkg = readPackageUpdateRepo(pkgJson);
  return updateSourceConfigured(fromPkg) ? fromPkg : '';
}

/** package.json 的 version 字段；缺省/非法回退 0.0.0 */
export function readPackageVersion(json: string): string {
  try {
    const pkg = JSON.parse(json) as { version?: unknown };
    return typeof pkg.version === 'string' && pkg.version.trim() ? pkg.version.trim() : '0.0.0';
  } catch {
    return '0.0.0';
  }
}

/** 启动后延迟检查，避免抢启动带宽 */
export const UPDATE_CHECK_DELAY_MS = 10_000;
/** GitHub latest 检查单次超时（挂起不得占住整次启动后检查） */
export const UPDATE_CHECK_TIMEOUT_MS = 12_000;

export function updateCheckErrorMessage(err: unknown): string {
  if (err instanceof Error) {
    const msg = err.message.trim();
    if (msg) return msg;
    return 'update check failed';
  }
  const text = String(err).trim();
  return text || 'update check failed';
}

export interface GithubUpdateCheckResult {
  available?: string;
  error?: string;
}

/**
 * 拉取 GitHub latest 并比较本地版本。失败只回 error，不抛。
 * fetchJson 由调用方注入（生产走 fetchJsonLimited）。
 */
export async function runGithubUpdateCheck(opts: {
  url: string;
  localVersion: string;
  maxBytes: number;
  fetchJson: (
    url: string,
    policy: {
      maxBytes: number;
      timeoutMs: number;
      headers: Record<string, string>;
      maxAttempts: number;
    },
  ) => Promise<unknown>;
}): Promise<GithubUpdateCheckResult> {
  try {
    const data = await opts.fetchJson(opts.url, {
      maxBytes: opts.maxBytes,
      timeoutMs: UPDATE_CHECK_TIMEOUT_MS,
      headers: githubReleasesFetchHeaders(),
      maxAttempts: 1,
    });
    return { available: newerReleaseTag(githubReleaseTagName(data), opts.localVersion) };
  } catch (err) {
    // 404 = 仓库尚无发行版（或仓库私有）：不算失败，不给用户报「更新检查失败」
    if (err instanceof HttpStatusError && err.status === 404) return {};
    return { error: updateCheckErrorMessage(err) };
  }
}
