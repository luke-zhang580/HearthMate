/**
 * onAppReady 步骤：统计数据源——对手原型库、本地 meta 表现、Firestone 云统计服务
 * （端点模板 = 内置默认 + Firestone 解包 + 用户覆盖文件）。返回原型库供 Tracker 构造。
 */
import { ArchetypeDb } from '../archetypes';
import {
  CloudStatsService,
  CLOUD_ENDPOINTS_FILE,
  DEFAULT_CLOUD_ENDPOINTS,
  cloudEndpointsFromFirestonePack,
  cloudSliceFromSettings,
  cloudStatsShouldEnable,
  loadCloudEndpointsConfig,
  mergeCloudEndpoints,
} from '../cloudStats';
import { defaultFetch } from '../fetchSafe';
import { userDataFile, userThenBundledJson } from '../fsSafe';
import type { AppContext } from '../mainContext';
import { MetaStatsDb } from '../metaStats';

export function initStatsServices(
  ctx: AppContext,
  deps: { userData: string; appPath: string },
): ArchetypeDb {
  const { userData, appPath } = deps;
  // 对手原型：优先用户目录，其次应用内置快照（社区可直接编辑）
  const archetypes = new ArchetypeDb();
  archetypes.loadFromFiles(userThenBundledJson(userData, appPath, 'archetypes.json'));
  // 本地 meta 表现：用户目录优先，内置模板兜底（cards 为空则功能隐藏）
  ctx.metaStats = new MetaStatsDb();
  // D5：内置样本 meta 默认不上屏，只有显式打开演示模式才显示
  ctx.metaStats.loadFromFiles(userThenBundledJson(userData, appPath, 'meta-stats.json'), {
    demoMode: ctx.settings.all.metaDemoMode,
  });
  // Firestone 公开统计（默认开启；缓存目录 cloud-cache）
  // 端点模板：内置默认 + 用户覆盖文件（cloud-endpoints.json，逐字段校验非法回退）。
  // 上游改路径时用户可热修而不必等版本更新（P2-20b）。
  const fromPack = cloudEndpointsFromFirestonePack(ctx.firestonePack);
  const endpointsLoad = loadCloudEndpointsConfig(
    userDataFile(userData, CLOUD_ENDPOINTS_FILE),
    mergeCloudEndpoints(DEFAULT_CLOUD_ENDPOINTS, fromPack.config),
  );
  if (fromPack.applied.length) {
    console.warn('[cloud] firestone unpack endpoints', { applied: fromPack.applied });
  }
  if (endpointsLoad.overridden.length || endpointsLoad.rejected.length) {
    console.warn('[cloud] endpoints override', {
      overridden: endpointsLoad.overridden,
      rejected: endpointsLoad.rejected,
    });
  }
  ctx.cloudStats = new CloudStatsService(userDataFile(userData, 'cloud-cache'), {
    enabled: cloudStatsShouldEnable(ctx.settings.all.cloudStatsEnabled),
    endpoints: endpointsLoad.config,
    // M4：延迟解析，拿到的是 main.ts 装上的 Electron net.fetch（认系统代理）
    fetchFn: (url, init) => defaultFetch()(url, init),
  });
  ctx.cloudStats.configureSlice(cloudSliceFromSettings(ctx.settings.all));
  return archetypes;
}
