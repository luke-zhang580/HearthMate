/**
 * 设置页「计数器」组：57 个专用计数器的「我方 / 对手」三态下拉。
 *
 * IR-E-22：这张表的构建、校验与待确认层原先写在入口 app.ts，设置页经宿主回调
 * `syncCounterModesUi` 反向调用；现在归设置页自己（appSettings 直接 import）。
 *
 * IR-E-04 / D2-30 #3：行按 tone 分进 index.html 里现成的五个 `details.fold[data-tone]`
 * （回合 / 对局 / 资源 / 部落 / 卡牌，规范 §5.7；此前五个折叠全仓无人填充、展开是空的，
 * 57 行全部平铺在 `#counter-modes`）。默认只展开含「已改动」项的小节——
 * 「已改动」= 既不是出厂的 `auto`，也不是旧版界面模式开关批量写过的值
 * （shared/uiMode.uiModeCounterModes：普通 = auto、专家 = always；IR2-G-03 起模式开关不再写计数器，
 * 这条基线只为不把旧数据里被批量抬成 always 的格子算成手调），即用户逐项手调出来的值。
 */
import { currentState as liveState } from './shared/context.js';
import { fmt, fmtPlural, t, tOr } from './shared/i18n.js';
import { setTip } from './ui/tip.js';
import { toast } from './ui/toast.js';
import {
  COUNTER_TONES,
  SPECIAL_COUNTER_IDS,
  SPECIAL_COUNTER_TONE,
  counterSideAvailable,
  counterVisSelectValue,
  type CounterTone,
} from '../../shared/counters.js';
import { uiModeCounterModes } from '../../shared/uiMode.js';

interface SettingsCountersHost {
  api: MainApi;
}

let host: SettingsCountersHost | null = null;

/** appSettings.initAppSettings 调：写入走同一座宿主桥 */
export function initSettingsCounters(h: SettingsCountersHost): void {
  host = h;
}

type Side = 'mine' | 'opp';
const SIDES: readonly Side[] = ['mine', 'opp'];

/** 小节标题的文案键（静态表：动态拼键要进 i18n 审计的动态族登记） */
const TONE_LABEL_KEYS: Readonly<Record<CounterTone, string>> = {
  turn: 'settings.counterTone.turn',
  match: 'settings.counterTone.match',
  resource: 'settings.counterTone.resource',
  tribe: 'settings.counterTone.tribe',
  card: 'settings.counterTone.card',
};

/** 三态下拉的选项文案键 */
const VIS_LABEL_KEYS: Readonly<Record<CounterVis, string>> = {
  auto: 'settings.counter.auto',
  always: 'settings.counter.always',
  never: 'settings.counter.never',
};

/** dataset 回读时收窄为已知计数器 id */
function isCounterModeId(id: string): id is SpecialCounterId {
  return (SPECIAL_COUNTER_IDS as readonly string[]).includes(id);
}

/**
 * 单格改动的本地待确认层（R-16）：主进程 counterModes 为全键 Record，每次提交都要重建全表；
 * 连续改两格时第二次若以尚未回流的 state 为底会把第一格改回旧值。
 * 待确认值在 state 追平（syncCounterModesUi 看到同值）或提交失败时清除。
 */
const pendingCounterModes = new Map<string, CounterVis>();

function counterModeKey(id: SpecialCounterId, side: Side): string {
  return `${id}.${side}`;
}

/**
 * 当前生效值：待确认层优先于 state。
 * 界面模式补丁（appSettings.uiModePatch，引导第 5 步与设置页开关共用）也按它读（IR-E-22），
 * 否则两处一处叠待确认层、一处不叠，连续改动时会把刚改的一格冲回旧值。
 */
export function counterModeValue(
  s: AppSettings | undefined,
  id: SpecialCounterId,
  side: Side,
): CounterVis {
  const pending = pendingCounterModes.get(counterModeKey(id, side));
  if (pending) return pending;
  return counterVisSelectValue(s?.counterModes?.[id]?.[side] ?? '');
}

function sideLabel(side: Side): string {
  return t(side === 'mine' ? 'settings.counter.mine' : 'settings.counter.opp');
}

function visSelect(id: SpecialCounterId, side: Side): HTMLSelectElement {
  const sel = document.createElement('select');
  sel.dataset.counterId = id;
  sel.dataset.counterSide = side;
  sel.setAttribute('aria-label', `${t(`counter.${id}`)} ${sideLabel(side)}`);
  for (const vis of ['auto', 'always', 'never'] as const) {
    const opt = document.createElement('option');
    opt.value = vis;
    opt.textContent = t(VIS_LABEL_KEYS[vis]);
    sel.append(opt);
  }
  sel.value = 'auto';
  sel.addEventListener('change', () => {
    const picked: CounterVis = counterVisSelectValue(sel.value);
    const key = counterModeKey(id, side);
    pendingCounterModes.set(key, picked);
    // 以「state ⊕ 待确认层」为底重建全表：只有本格与其它未回流的改动是差量，其余沿用当前值
    const next = {} as CounterModes;
    for (const cid of SPECIAL_COUNTER_IDS) {
      next[cid] = {
        mine: counterModeValue(liveState()?.settings, cid, 'mine'),
        opp: counterModeValue(liveState()?.settings, cid, 'opp'),
      };
    }
    const failed = (): void => {
      pendingCounterModes.delete(key);
      const s = liveState()?.settings;
      if (s) syncCounterModesUi(s);
      counterModeSaveFailed(sel);
    };
    if (!host) {
      failed();
      return;
    }
    host.api
      .setSetting({ counterModes: next })
      .then((res) => {
        if (!res.ok) failed();
      })
      .catch(failed);
    // 小节标题里的「已改动 n 项」跟着本地待确认层先变，不等 IPC 往返
    const s = liveState()?.settings;
    if (s) syncToneFolds(s);
  });
  return sel;
}

/** 计数器格保存失败：toast 报错 + 就地留一条 tooltip（不再直写 .title，§0.1 #15） */
function counterModeSaveFailed(sel: HTMLSelectElement): void {
  const msg = tOr('settings.saveFailed', 'Failed to save setting');
  setTip(sel, msg);
  toast('err', msg);
}

/** 某个 tone 小节的行容器；旧 HTML 没有五个折叠时返回 null（行退回 `#counter-modes` 平铺） */
function toneRowsHost(tone: CounterTone): HTMLElement | null {
  return document.querySelector<HTMLElement>(`.counter-tone-rows[data-tone="${tone}"]`);
}

function toneFold(tone: CounterTone): HTMLDetailsElement | null {
  return document.querySelector<HTMLDetailsElement>(`details.fold[data-tone="${tone}"]`);
}

/** 搜索命中：作者样式给 .cm-row 写了 display: contents，光靠 hidden 属性盖不住，同时挂 .hidden */
function setRowHidden(row: HTMLElement, hide: boolean): void {
  row.hidden = hide;
  row.classList.toggle('hidden', hide);
}

function ensureCounterModesUi(): void {
  const head = document.getElementById('counter-modes');
  if (!head || head.childElementCount > 0) return;
  // 表头（计数器 / 我方 / 对手）留在 #counter-modes；行分进五个 tone 小节
  const first = document.createElement('span');
  first.className = 'cm-head';
  head.append(first, document.createElement('span'), document.createElement('span'));
  for (const id of SPECIAL_COUNTER_IDS) {
    const label = document.createElement('span');
    label.className = 'cm-label';
    label.dataset.counterLabel = id;
    label.id = `cm-label-${id}`;
    const mineSel = visSelect(id, 'mine');
    const oppSel = visSelect(id, 'opp');
    // 对手侧不可得 / 单例计数器：与悬浮层同表（shared/counters.counterSideAvailable，C-22）；
    // `drawn` 的对手抽牌张数可得，此前设置页多禁了一项
    if (!counterSideAvailable(id, 'opp')) oppSel.disabled = true;
    const row = document.createElement('div');
    row.className = 'cm-row';
    row.dataset.counterRow = id;
    row.dataset.counterTone = SPECIAL_COUNTER_TONE[id];
    row.append(label, mineSel, oppSel);
    (toneRowsHost(SPECIAL_COUNTER_TONE[id]) ?? head).append(row);
  }
  const search = document.getElementById('counter-modes-search') as HTMLInputElement | null;
  search?.addEventListener('input', () => applyCounterSearch(search.value));
}

/** 计数器搜索：只露命中的行；搜索期间有命中的小节自动展开、无命中的小节整节收起 */
function applyCounterSearch(raw: string): void {
  const q = raw.trim().toLowerCase();
  document.querySelectorAll<HTMLElement>('[data-counter-row]').forEach((row) => {
    const id = row.dataset.counterRow ?? '';
    const name = t(`counter.${id}`).toLowerCase();
    setRowHidden(row, !!q && !name.includes(q) && !id.toLowerCase().includes(q));
  });
  for (const tone of COUNTER_TONES) {
    const fold = toneFold(tone);
    if (!fold) continue;
    const any = !!fold.querySelector('[data-counter-row]:not(.hidden)');
    fold.classList.toggle('hidden', !!q && !any);
    if (q && any) fold.open = true;
  }
}

/** 小节标题 / 「已改动 n 项」是否已按首帧设置定过展开态：之后尊重用户手动开合 */
let toneFoldsInitialized = false;

/** 某一格是不是用户手调出来的（见文件头：非 auto、也不是模式开关会写的值） */
function sideChanged(value: CounterVis, baseline: CounterVis): boolean {
  return value !== 'auto' && value !== baseline;
}

/** 按 tone 统计总数与「已改动」行数（一行两侧任一侧改过即算一项） */
function toneCounts(s: AppSettings): {
  total: Map<CounterTone, number>;
  changed: Map<CounterTone, number>;
  changedAll: number;
} {
  const baseline = uiModeCounterModes(s.uiMode === 'expert' ? 'expert' : 'normal', () => 'auto');
  const total = new Map<CounterTone, number>();
  const changed = new Map<CounterTone, number>();
  let changedAll = 0;
  for (const id of SPECIAL_COUNTER_IDS) {
    const tone = SPECIAL_COUNTER_TONE[id];
    total.set(tone, (total.get(tone) ?? 0) + 1);
    const differs = SIDES.some(
      (side) =>
        counterSideAvailable(id, side) &&
        sideChanged(counterModeValue(s, id, side), baseline[id][side]),
    );
    if (differs) {
      changed.set(tone, (changed.get(tone) ?? 0) + 1);
      changedAll += 1;
    }
  }
  return { total, changed, changedAll };
}

/**
 * 五个小节的标题（「回合（6）· 已改动 1 项」）与组内总述（「已改动 n 项 · 其余 m 项沿用模式默认」）；
 * 首帧按「有改动才展开」定开合态（规范 §5.7「默认只展开『已改动 n 项』」）。
 */
function syncToneFolds(s: AppSettings): void {
  const { total, changed, changedAll } = toneCounts(s);
  let folds = 0;
  for (const tone of COUNTER_TONES) {
    const fold = toneFold(tone);
    if (!fold) continue;
    folds += 1;
    const n = changed.get(tone) ?? 0;
    const vars = { tone: t(TONE_LABEL_KEYS[tone]), total: total.get(tone) ?? 0 };
    const summary = fold.querySelector<HTMLElement>(':scope > summary');
    if (summary) {
      summary.textContent = n
        ? fmtPlural('settings.counterTone.summaryChanged', n, vars)
        : fmt('settings.counterTone.summary', vars);
    }
    fold.dataset.changed = String(n);
    if (!toneFoldsInitialized) fold.open = n > 0;
  }
  if (folds) toneFoldsInitialized = true;
  const note = document.getElementById('counter-modes-changed');
  if (note) {
    note.textContent = fmtPlural('settings.counterChanged', changedAll, {
      rest: SPECIAL_COUNTER_IDS.length - changedAll,
    });
  }
}

/** 换语言：表头 / 行名 / 选项 / 可访问名 / 小节标题整体重写（app.ts applyI18n 调） */
export function refreshCounterModesLabels(): void {
  const head = document.getElementById('counter-modes');
  if (!head) return;
  const heads = head.querySelectorAll(
    ':scope > .cm-head, :scope > span:nth-child(2), :scope > span:nth-child(3)',
  );
  if (heads[0]) heads[0].textContent = '';
  if (heads[1]) heads[1].textContent = sideLabel('mine');
  if (heads[2]) heads[2].textContent = sideLabel('opp');
  document.querySelectorAll<HTMLElement>('[data-counter-label]').forEach((el) => {
    el.textContent = t(`counter.${el.dataset.counterLabel}`);
  });
  document.querySelectorAll<HTMLSelectElement>('select[data-counter-id]').forEach((sel) => {
    const id = sel.dataset.counterId ?? '';
    const side: Side = sel.dataset.counterSide === 'opp' ? 'opp' : 'mine';
    sel.setAttribute('aria-label', `${t(`counter.${id}`)} ${sideLabel(side)}`);
    sel.querySelectorAll('option').forEach((opt) => {
      opt.textContent = t(VIS_LABEL_KEYS[counterVisSelectValue((opt as HTMLOptionElement).value)]);
    });
  });
  const s = liveState()?.settings;
  if (s && toneFoldsInitialized) syncToneFolds(s);
}

/** 按 state 回显全部下拉（设置页 render 与模式切换后调） */
export function syncCounterModesUi(s: AppSettings): void {
  ensureCounterModesUi();
  refreshCounterModesLabels();
  document.querySelectorAll<HTMLSelectElement>('select[data-counter-id]').forEach((sel) => {
    const id = sel.dataset.counterId ?? '';
    const side: Side = sel.dataset.counterSide === 'opp' ? 'opp' : 'mine';
    if (!isCounterModeId(id)) {
      sel.value = 'auto';
      return;
    }
    // state 已追平待确认值 → 撤掉该格的本地层
    const key = counterModeKey(id, side);
    const pending = pendingCounterModes.get(key);
    const fromState = s.counterModes?.[id]?.[side];
    if (pending && counterVisSelectValue(fromState ?? '') === pending) {
      pendingCounterModes.delete(key);
    }
    sel.value = counterModeValue(s, id, side);
  });
  syncToneFolds(s);
}
