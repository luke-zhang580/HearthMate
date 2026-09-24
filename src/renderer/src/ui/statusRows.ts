/**
 * 状态页「云端数据」与「原型库」两行的取舍（D-04 / D12）。
 *
 * 抽成模块而不是留在 app.ts 里，是为了能在 happy-dom 里直接驱动这两行：app.ts 是入口模块，
 * import 即 `main()`、即 `api.getState()`，测试里没有宿主桥可用。这里只做「说哪一句、
 * 什么色档、行显不显」的决定，六态写行仍由 app.ts 的 setV 完成（图标 / `.kv` 行类都在那儿）。
 */
import { cloudStatusClock } from '../../../shared/overlay.js';

/** 行尾修复动作（与 app.ts 的 KvAct 同形） */
interface StatusRowAct {
  labelKey: string;
  run: () => void;
}

/** 六态写行；与 app.ts 的 setV 同签名 */
type StatusRowWriter = (sel: string, text: string, cls?: string, act?: StatusRowAct | null) => void;

interface StatusRowsI18n {
  t(key: string): string;
  fmt(key: string, vars: Record<string, string | number>): string;
  /** 带复数的 fmt（英文 n = 1 取 `.one`） */
  fmtPlural(key: string, n: number, vars?: Record<string, string | number>): string;
  /** epoch ms → 本地时间串（app.ts 用 state.lang 作 locale） */
  localTime(ms: number): string;
}

interface CloudStatsRowInput {
  /** 任一端点降级（网络 / 结构校验失败） */
  degraded: boolean;
  /** 数据源自报更新时间 */
  updatedAt?: number;
  /** 本地最近一次**抓到新鲜数据**的时刻 */
  fetchedAt?: number;
  /** 全部端点 stale 回落时所用那份缓存的落盘时间 */
  staleAt?: number;
}

/**
 * 云端数据行。四档顺序即优先级：
 *   degraded → 离线缓存 → 已启用（更新于 …）→ 拉取中。
 *
 * 「离线缓存」这一档（D-04）必须排在时间戳那一档前面：staleAt 有值且 fetchedAt 缺省，说明
 * 本轮一次也没抓到新鲜数据，手上只有一份过期缓存；此时即使数据源自报了 updatedAt，
 * 也不能写成「更新于 …」——那正是契约（hm_core::types 的 HsVM.cloudStatsStaleAt 注释）上明令禁止的「用 stale 时间冒充抓取时间」。
 */
export function renderCloudStatsRow(
  write: StatusRowWriter,
  i18n: Omit<StatusRowsI18n, 'fmtPlural'>,
  input: CloudStatsRowInput,
): void {
  if (input.degraded) {
    write('#st-cloud', i18n.t('status.cloudStats.degraded'), 'err');
    return;
  }
  if (input.staleAt != null && input.fetchedAt == null) {
    write(
      '#st-cloud',
      i18n.fmt('status.cloudStats.stale', { t: i18n.localTime(input.staleAt) }),
      'warn',
    );
    return;
  }
  // 「更新于」的时间口径单源：源自报优先、否则本地抓取时刻（shared/overlay.cloudStatusClock）
  const clock = cloudStatusClock(input.updatedAt, input.fetchedAt);
  if (clock != null) {
    write('#st-cloud', i18n.fmt('status.cloudStats.on', { t: i18n.localTime(clock) }), 'ok');
    return;
  }
  write('#st-cloud', i18n.t('status.cloudStats.pending'), 'warn');
}

/**
 * 原型库行（D12）：只在过期时露出。补丁号缺失时用破折号占位而不是隐藏整行——
 * 「原型库待更新」这个结论本身不依赖补丁号，藏起来等于把警告吞掉。
 */
export function renderArchetypesRow(
  write: StatusRowWriter,
  i18n: Omit<StatusRowsI18n, 'fmtPlural'>,
  input: { stale: boolean; patch?: string },
  /** 「原型库待更新」的去向（F2-14：打开「关于」看版本来源） */
  act?: StatusRowAct | null,
): void {
  const row = document.querySelector('#st-archetypes-row');
  if (!input.stale) {
    row?.classList.add('hidden');
    return;
  }
  row?.classList.remove('hidden');
  write(
    '#st-archetypes',
    i18n.fmt('status.archetypes.stale', { p: input.patch ?? '—' }),
    'warn',
    act ?? null,
  );
}

/**
 * 常驻循环行（AR-05）：日志轮询 / 穿透 / 内存读取等后台循环 panic 后会被退避重启，
 * 只在重启过（`restarts > 0`）时露出「追踪线程已重启 N 次」——此前一次 panic 就永久停摆且毫无提示。
 */
export function renderLoopHealthRow(
  write: StatusRowWriter,
  i18n: Pick<StatusRowsI18n, 't' | 'fmt' | 'fmtPlural'>,
  input: { restarts: number },
): void {
  const row = document.querySelector('#st-loops-row');
  if (!(input.restarts > 0)) {
    row?.classList.add('hidden');
    return;
  }
  row?.classList.remove('hidden');
  // 走复数（D1-10）：英文此前读作「restarted 1 times」
  write('#st-loops', i18n.fmtPlural('status.loopRestarts', input.restarts), 'warn');
}

/** `HsVM.netHealth` 里状态页要用的两项（WP-4F / F1-08） */
interface NetHealthRowInput {
  /** 离线快照模式 */
  slow: boolean;
  /** 国服官网卡库兜底已开启、但最近一次请求失败的原因 */
  cnFallbackError?: string;
}

/**
 * 网络行（WP-4F / F1-08）：离线快照模式、或国服官网卡库兜底不可用时露出，一切正常时收起。
 *
 * 离线快照模式影响所有数据源，排在前面、按 warn；只有国服兜底不可用时按 err——那是用户
 * 自己打开的功能没生效，要如实说，不能静默。两件事同时成立时两句都写。
 */
export function renderNetHealthRow(
  write: StatusRowWriter,
  i18n: Pick<StatusRowsI18n, 't' | 'fmt'>,
  input: NetHealthRowInput | undefined,
  /** 行尾去向：离线快照模式 → 代理设置；国服兜底不可用 → 兜底开关 */
  act?: StatusRowAct | null,
): void {
  const row = document.querySelector('#st-net-row');
  if (!input || (!input.slow && !input.cnFallbackError)) {
    row?.classList.add('hidden');
    return;
  }
  row?.classList.remove('hidden');
  const parts: string[] = [];
  if (input.slow) parts.push(i18n.t('status.net.slow'));
  if (input.cnFallbackError) {
    parts.push(i18n.fmt('status.net.cnFallbackUnavailable', { err: input.cnFallbackError }));
  }
  write('#st-net', parts.join(' · '), input.slow ? 'warn' : 'err', act ?? null);
}

/** `HsVM.restoreNotice` 里状态页要用的部分（B4-08） */
interface RestoreRowInput {
  kind: 'applied' | 'deferred' | 'failed' | 'discarded';
  attempts: number;
  error?: string;
}

/**
 * 「从备份恢复」结论行（IR2-E-09）：延期 / 标记被丢弃 / 失败都意味着「你要的恢复没有发生」，
 * 此前只有一条 6 秒的 warn toast（且每次会话只弹一次），错过即无处可查，状态页还是「一切正常」。
 * 现在本次会话里一直挂在「数据」组：延期 / 丢弃按 warn、失败按 err，计入结论条与侧栏胶囊；
 * 成功（applied）只 toast，不占行。文案与 toast 同键，全文在行的 tip 里。
 */
export function renderRestoreRow(
  write: StatusRowWriter,
  i18n: Pick<StatusRowsI18n, 'fmt'>,
  notice: RestoreRowInput | undefined,
  act?: StatusRowAct | null,
): void {
  const row = document.querySelector('#st-restore-row');
  if (!notice || notice.kind === 'applied') {
    row?.classList.add('hidden');
    return;
  }
  row?.classList.remove('hidden');
  const vars = { n: String(notice.attempts), error: notice.error ?? '' };
  if (notice.kind === 'failed') {
    write('#st-restore', i18n.fmt('status.restoreNotice.failed', vars), 'err', act ?? null);
    return;
  }
  const key =
    notice.kind === 'deferred' ? 'status.restoreNotice.deferred' : 'status.restoreNotice.discarded';
  write('#st-restore', i18n.fmt(key, vars), 'warn', act ?? null);
}
