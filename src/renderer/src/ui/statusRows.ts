/**
 * 状态页「云端数据」与「原型库」两行的取舍（D-04 / D12）。
 *
 * 抽成模块而不是留在 app.ts 里，是为了能在 happy-dom 里直接驱动这两行：app.ts 是入口模块，
 * import 即 `main()`、即 `api.getState()`，测试里没有宿主桥可用。这里只做「说哪一句、
 * 什么色档、行显不显」的决定，六态写行仍由 app.ts 的 setV 完成（图标 / `.kv` 行类都在那儿）。
 */
import { cloudStatusClock } from '../../../shared/overlay.js';
import { cnFallbackErrText } from './errText.js';

/** 行尾修复动作（与 app.ts 的 KvAct 同形） */
interface StatusRowAct {
  labelKey: string;
  run: () => void;
}

/** 六态写行；与 app.ts 的 setV 同签名（动作可以是一个或一组） */
type StatusRowWriter = (
  sel: string,
  text: string,
  cls?: string,
  act?: StatusRowAct | readonly StatusRowAct[] | null,
) => void;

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
 * degraded 按 info 写、不计入待处理（IR2-G-02）：云统计是可选的联网增强，连不上时功能降级而非
 * 不可用；失败本身并进「数据 · 网络」一行（renderNetHealthRow）按 warn 计一次，这里只指个去向，
 * 免得一次断网在状态页记成好几条「错误」。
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
    write('#st-cloud', i18n.t('status.cloudStats.degraded'), 'info');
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
  /** 行尾动作：文案叫人「反复出现请导出诊断包反馈」，就给导出键（IR2-G-14） */
  act?: StatusRowAct | null,
): void {
  const row = document.querySelector('#st-loops-row');
  if (!(input.restarts > 0)) {
    row?.classList.add('hidden');
    return;
  }
  row?.classList.remove('hidden');
  // 走复数（D1-10）：英文此前读作「restarted 1 times」
  write('#st-loops', i18n.fmtPlural('status.loopRestarts', input.restarts), 'warn', act ?? null);
}

/** 网络行的输入：`HsVM.netHealth` 两项 + 各路可选联网增强的失败（IR2-G-02） */
interface NetHealthRowInput {
  /** 离线快照模式 */
  slow: boolean;
  /** 国服官网卡库兜底已开启、但最近一次请求失败的原因 */
  cnFallbackError?: string;
  /** 卡牌衍生关系联网刷新失败：宿主原文（英文系统串），只进悬停 */
  relatedError?: string;
  /** 云统计任一端点降级 */
  cloudDegraded?: boolean;
  /** 更新检查失败：宿主原文，只进悬停 */
  updateCheckError?: string;
}

/**
 * 网络行（WP-4F / F1-08 + IR2-G-02）：离线快照模式、国服官网卡库兜底不可用、以及衍生关系 /
 * 云统计 / 更新检查这几项可选联网增强失败时露出，一切正常时收起。
 *
 * 一律按 warn：这些都是联网增强，卡牌数据已从随包快照加载，记牌与战绩不受影响。此前衍生关系、
 * 云统计、更新检查、国服兜底各自判 err，一次断网就让侧栏胶囊变红「N 项错误」，结论条首句还是
 * `getaddrinfo ENOTFOUND …` 这类英文系统串。现在同类合并为一行，正文只说「哪几项暂不可用」，
 * 宿主原文作为返回值交给调用方挂进悬停。
 *
 * @returns 悬停用的原始诊断（没有则空串）；行收起时也返回空串
 */
export function renderNetHealthRow(
  write: StatusRowWriter,
  i18n: Pick<StatusRowsI18n, 't' | 'fmt'>,
  input: NetHealthRowInput | undefined,
  /** 行尾去向：重试 / 代理设置 / 兜底开关（调用方按成因给） */
  act?: StatusRowAct | readonly StatusRowAct[] | null,
): string {
  const row = document.querySelector('#st-net-row');
  const items: string[] = [];
  if (input?.relatedError) items.push(i18n.t('status.net.item.related'));
  if (input?.cloudDegraded) items.push(i18n.t('status.net.item.cloud'));
  if (input?.updateCheckError) items.push(i18n.t('status.net.item.update'));
  if (!input || (!input.slow && !input.cnFallbackError && !items.length)) {
    row?.classList.add('hidden');
    return '';
  }
  row?.classList.remove('hidden');
  const parts: string[] = [];
  if (input.slow) parts.push(i18n.t('status.net.slow'));
  if (input.cnFallbackError) {
    // IR2-E-35 残留（r8）：宿主给的是英文 Display 串（`cn cards request failed: error sending request …`），
    // 正文只写短因，原文随返回值进悬停
    parts.push(
      i18n.fmt('status.net.cnFallbackUnavailable', {
        err: cnFallbackErrText(input.cnFallbackError, (key) => i18n.t(key)),
      }),
    );
  }
  if (items.length)
    parts.push(i18n.fmt('status.net.enhancementsDown', { items: items.join(' / ') }));
  write('#st-net', parts.join(' · '), 'warn', act ?? null);
  return [input.cnFallbackError, input.relatedError, input.updateCheckError]
    .filter(Boolean)
    .join('\n');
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
