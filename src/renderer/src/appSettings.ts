/**
 * 主窗设置页。
 */
import { currentState as liveState } from './shared/context.js';
import { btnLabel, onAsync, pageStickyOffsetPx, svgIcon } from './shared/dom.js';
import { t, tOr, fmt, fmtOr, fmtPlural } from './shared/i18n.js';
import { contentFpVolatile as contentFp } from './shared/schedule.js';
import {
  beginSettingWrite,
  createSettingWriteBook,
  finishSettingWrite,
  settingWriteFingerprint,
} from '../../shared/settingWrite.js';
import {
  maybeRefetchMatches,
  onStreamerMatchesOptimistic,
  onStreamerMatchesRollback,
} from './appMatches.js';
import { confirmByKey, confirmModal, promptModal } from './ui/modal.js';
import { setButtonLoading, toast, toastErr, toastOk, withButtonLoading } from './ui/toast.js';
import { openBackupsFolder, runBackupData, runRestoreData } from './ui/backup.js';
import { setTip } from './ui/tip.js';
import { hotkeyFailuresOf, hotkeyRowErrorText } from './ui/hostIssues.js';
import { bindSeg, labelSeg, syncSeg } from './ui/seg.js';
import {
  applySkinFromSettings,
  clearSkin,
  onSkinImageFailed,
  prefersLightScheme,
  skinImageCss,
} from './skin.js';
import type { SkinApplyInput } from './skin.js';
import {
  baseSwitchPatch,
  classColor,
  deriveSimple,
  presetBgColor,
  presetSkin,
  resolveColor,
  resolveSkinBase,
  validateSkin,
  DEFAULT_SKIN,
  PRESET_IDS,
  SKIN_SETTING_DEFAULTS,
  SKIN_PRESETS,
} from '../../shared/skin.js';
import type { PresetId, SkinIssue, SkinJson, UserSkinPreset } from '../../shared/skin.js';
import {
  hsPathShapeValid,
  OVERLAY_LAYOUT_RESET_PATCH,
  proxyUrlShapeValid,
  snapshotFitsLimit,
} from '../../shared/settingsMeta.js';
import { fillAllSettingRows } from './settingsRows.js';
import { counterModeValue, initSettingsCounters, syncCounterModesUi } from './settingsCounters.js';
import {
  UI_MODE_SHOW_KEYS,
  uiModeCounterModes,
  uiModeShowPatch,
  type UiMode,
} from '../../shared/uiMode.js';

interface AppSettingsHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  scheduleRender(): void;
  getHttpOverlayUrl(): string | null;
  setHttpOverlayUrl(url: string | null): void;
  clearHttpOverlayUrlKey(): void;
  maskedHttpOverlayUrl(url: string): string;
  replaceState(next: AppState): void;
}

let ui: AppSettingsHost;
let lastSettingsFp = '';
const settingWrites = createSettingWriteBook();
let settingsChromeReady = false;

export function initAppSettings(h: AppSettingsHost): void {
  ui = h;
  // 计数器组（IR-E-22：原在 app.ts）走同一座宿主桥
  initSettingsCounters({ api: h.api });
}

function setIfIdle(el: HTMLInputElement | HTMLSelectElement, value: string): void {
  if (document.activeElement !== el) el.value = value;
}

/**
 * 滑杆已填段百分比（IR-E2-01）：min/max 就地读 DOM 属性（appendControl 建行时已写），
 * 与 CSS 里 `--fill, 50%` 的缺省同一份口径——没算出来之前视觉上不变。
 */
function rangeFillPercent(el: HTMLInputElement): string {
  const min = Number.parseFloat(el.min);
  const max = Number.parseFloat(el.max);
  const value = Number.parseFloat(el.value);
  if (!Number.isFinite(min) || !Number.isFinite(max) || max <= min || !Number.isFinite(value))
    return '50%';
  // 取整到 1%：160px 的轨道上 1% ≈ 1.6px，肉眼看不出锯齿，但能避开浮点误差
  // （比如 0.6/0.30000000000000004 这类算不出整数 50 的减法链）
  const pct = Math.round(((value - min) / (max - min)) * 100);
  return `${Math.min(100, Math.max(0, pct))}%`;
}

/** 滑条 + 百分比标签成对回写：拖动中（滑条持焦）两者一起跳过，
    避免 bindRange input 里写入的本地预览标签被旧 settings 覆盖回旧值 */
function setRangeIfIdle(
  input: HTMLInputElement,
  label: HTMLElement | null,
  value: string,
  labelText: string,
): void {
  if (document.activeElement === input) return;
  input.value = value;
  input.style.setProperty('--fill', rangeFillPercent(input));
  if (label) label.textContent = labelText;
}

/**
 * range 数值标签文案：默认百分比；px 型滑杆（底图模糊 0–20）按 px 显示，
 * 否则 6 会写成「600%」。applyDataSettingsFromState 与 bindRangeInput 共用一份口径。
 */
function rangeLabelText(el: HTMLInputElement, value: number): string {
  return PX_RANGE_KEYS.has(el.dataset.setting ?? '')
    ? `${Math.round(value)}px`
    : `${Math.round(value * 100)}%`;
}

/** 以 px 显示数值的滑杆（其余一律百分比） */
const PX_RANGE_KEYS = new Set(['skinBgBlur']);

/** range 百分比标签：优先 #${id}-v（现有约定），否则相邻兄弟（与 bindRangeInput 一致） */
function rangeLabelFor(el: HTMLInputElement): HTMLElement | null {
  if (el.id) {
    const byId = document.getElementById(`${el.id}-v`);
    if (byId) return byId;
  }
  const next = el.nextElementSibling;
  return next instanceof HTMLElement ? next : null;
}

function settingField(s: AppSettings, key: string): unknown {
  return (s as unknown as Record<string, unknown>)[key];
}

/**
 * data-setting 声明式回写：按控件类型从 state 批量铺值。
 * 跳过：密钥（占位符语义）、streamerMode（隐私 fail-close，见手工段）。
 */
function applyDataSettingsFromState(s: AppSettings): void {
  document.querySelectorAll<HTMLElement>('[data-setting]').forEach((el) => {
    const key = el.dataset.setting ?? '';
    if (!key || key === 'streamerMode') return;
    if (!(el instanceof HTMLInputElement) && !(el instanceof HTMLSelectElement)) return;
    if (el instanceof HTMLInputElement && el.type === 'password') return;

    if (settingWrites.pending.has(key)) return;
    const raw = settingField(s, key);
    if (el instanceof HTMLSelectElement) {
      setIfIdle(el, raw == null ? '' : String(raw));
      return;
    }
    switch (el.type) {
      case 'checkbox':
        el.checked = Boolean(raw);
        return;
      case 'range': {
        const n = typeof raw === 'number' ? raw : Number(raw);
        const value = Number.isFinite(n) ? n : 0;
        setRangeIfIdle(el, rangeLabelFor(el), String(value), rangeLabelText(el, value));
        return;
      }
      case 'number':
        setIfIdle(el, raw == null || raw === '' ? (el.dataset.settingDefault ?? '') : String(raw));
        return;
      default:
        setIfIdle(el, raw == null ? '' : String(raw));
    }
  });
}

const flashTimers = new WeakMap<HTMLElement, number>();

/** 控件文案短暂换成提示再还原（无全局 toast 时的轻量反馈） */
function flashElementText(el: HTMLElement, message: string, ms = 1600): void {
  const prev = flashTimers.get(el);
  if (prev != null) window.clearTimeout(prev);
  // 图标是兄弟 <svg>，文案在内层 <span>：只改文案槽，避免抹掉图标（FINAL-SPEC §2.4）
  const slot = btnLabel(el);
  if (slot.dataset.flashOrig == null) slot.dataset.flashOrig = slot.textContent ?? '';
  slot.textContent = message;
  flashTimers.set(
    el,
    window.setTimeout(() => {
      flashTimers.delete(el);
      const i18nKey = slot.dataset.i18n;
      slot.textContent = i18nKey ? t(i18nKey) : (slot.dataset.flashOrig ?? '');
      delete slot.dataset.flashOrig;
    }, ms),
  );
}

/** 成功反馈：同 notifyErr 的降级口径（按钮文字不再变，只在无 toast 宿主时才回退） */
function notifyOk(text: string, fallbackEl?: HTMLElement | null): void {
  if (document.getElementById('toast-host')) {
    toastOk(text);
    return;
  }
  if (fallbackEl) flashElementText(fallbackEl, text);
}

/** 有 toast 宿主就走 toast（§4.3），否则退回按钮 / 标签文字替换 */
function notifyErr(text: string, fallbackEl?: HTMLElement | null): void {
  if (document.getElementById('toast-host')) {
    toastErr(text);
    return;
  }
  if (fallbackEl) flashElementText(fallbackEl, text);
  else console.warn('[settings]', text);
}

function flashSettingFailed(key: string): void {
  const msg = tOr('settings.saveFailed', 'Failed to save setting');
  if (document.getElementById('toast-host')) {
    toastErr(tOr('toast.settingFailed', msg));
    return;
  }
  const el =
    document.querySelector<HTMLElement>(`[data-setting="${CSS.escape(key)}"]`) ??
    (key === 'lang' ? document.getElementById('set-lang') : null);
  if (!el) return;
  const label = el
    .closest('label')
    ?.querySelector('span:not(.switch):not(.switch-knob):not(.range-wrap)');
  if (label instanceof HTMLElement) {
    flashElementText(label, msg);
    return;
  }
  if (el instanceof HTMLInputElement || el instanceof HTMLSelectElement) {
    el.setCustomValidity(msg);
    el.reportValidity();
    window.setTimeout(() => el.setCustomValidity(''), 2000);
  }
}

/* ---------- 设置页 ---------- */
export function renderSettings(): void {
  if (!liveState()) return;
  const fp = contentFp({
    lang: liveState()!.lang,
    settings: liveState()!.settings,
    httpReady: liveState()!.hs.httpOverlayReady ?? null,
    httpUrl: ui.getHttpOverlayUrl(),
    updateSrc: liveState()!.hs.updateSourceConfigured ?? null,
    hotkeyErr: liveState()!.hs.hotkeyRegisterError ?? null,
    hotkeyFails: liveState()!.hs.hotkeyRegisterFailures ?? null,
    hsPathRejected: liveState()!.hs.hsPathRejected ?? null,
    // 「本版本新增」按应用版本判（IR2-G-16）
    appVersion: liveState()!.hs.appVersion ?? null,
    writes: settingWriteFingerprint(settingWrites),
  });
  if (fp === lastSettingsFp) return;
  lastSettingsFp = fp;
  const s = liveState()!.settings;
  ensureSettingsChrome();
  // 「新」角标 / chip 先定，后面的形态切换与过滤才按新口径算
  syncNewInUi(liveState()!.hs.appVersion);
  // 形态先定（普通模式要搬行、建「显示内容」行），再铺值 —— 新建的行才吃得到这一轮回显
  applyUiModeLayout(s);
  refreshSettingsFilterLanguage(liveState()!.lang);
  applyDataSettingsFromState(s);
  syncSettingErrorUi();
  // 外观组 / 依赖联动 / 密钥 / 热键：新节点缺失时各自静默跳过（独立面板窗与旧 HTML）
  syncDepDisabled(s);
  syncAppearanceUi(s);
  applyLiveSkin(s);
  syncHotkeyUi();
  syncSecretUi(s);
  syncHsPathUi(s);
  syncProxyUrlUi(s);
  syncGuideUi(s);

  // 语言不是 AppSettings 的 data-setting 键，走专用 setLang
  setIfIdle(ui.$('#set-lang') as HTMLSelectElement, s.lang);
  syncCounterModesUi(s);
  // 更新源未配置时禁用更新检查开关并给出提示（checked 已由声明式回写）
  const updEl = ui.$('#set-updates') as HTMLInputElement;
  const updateSrcOk = !!liveState()!.hs.updateSourceConfigured;
  updEl.disabled = !updateSrcOk;
  const updHint = ui.$('#set-updates-nosource');
  updHint.classList.toggle('hidden', updateSrcOk);
  if (!updateSrcOk) {
    updHint.textContent = tOr(
      'settings.checkUpdates.noSource',
      'Update source not configured; this feature is unavailable',
    );
  }
  ui.$('#set-record-friendly-label').textContent = tOr(
    'settings.recordFriendly',
    'Count friendly matches in stats',
  );
  ui.$('#set-record-friendly-hint').textContent = tOr(
    'settings.recordFriendlyHint',
    'When off, matches against friends are no longer recorded in stats',
  );
  // 主播模式：隐私 fail-close，不进声明式循环
  (ui.$('#set-streamer-mode') as HTMLInputElement).checked = !!s.streamerMode;
  // 密钥：只回显主进程下发的占位/掩码，不走声明式以免覆盖编辑中的明文
  setIfIdle(ui.$('#set-obs-password') as HTMLInputElement, s.obsPassword);
  setIfIdle(ui.$('#set-twitch-oauth') as HTMLInputElement, s.twitchOauth);
  const urlEl = ui.$('#set-http-overlay-url');
  if (s.httpOverlayEnabled && !liveState()!.hs.httpOverlayReady) {
    urlEl.textContent = t('status.httpOverlay.failed');
    urlEl.className = 'v err';
  } else if (s.httpOverlayEnabled && ui.getHttpOverlayUrl()) {
    urlEl.textContent = ui.maskedHttpOverlayUrl(ui.getHttpOverlayUrl()!);
    urlEl.className = 'v ok';
  } else {
    // 未启用，或就绪但地址拉取中/失败：显示空占位
    urlEl.textContent = '—';
    urlEl.className = 'v';
  }
  const httpActionsDisabled = !s.httpOverlayEnabled || !ui.getHttpOverlayUrl();
  (ui.$('#btn-http-overlay-copy') as HTMLButtonElement).disabled = httpActionsDisabled;
  (ui.$('#btn-http-overlay-rotate') as HTMLButtonElement).disabled = httpActionsDisabled;
}

/** 设置页：语言、data-setting 驱动的声明式绑定、HTTP 浏览器源与复位按钮 */
/**
 * 清除战绩的结果文案（M-01）：成功带备份路径，各失败原因各自成句，绝不静默。
 * 入参是宿主回包的契约类型（`ClearMatchesReply`，Rust 生成；WASM 批 0 ①起不再在这里手写一份形状）
 */
function clearMatchesResultText(res: ClearMatchesReply): string {
  if (res.ok) {
    return res.backupPath
      ? fmtPlural('settings.clearMatches.ok', res.cleared, { path: res.backupPath })
      : fmtPlural('settings.clearMatches.okNoBackup', res.cleared);
  }
  if (res.error === 'backup') return t('settings.clearMatches.backupFailed');
  if (res.error === 'flush') return t('settings.clearMatches.flushFailed');
  const base = res.backupPath
    ? fmt('settings.clearMatches.writeFailed', { path: res.backupPath })
    : t('settings.clearMatches.err');
  if (!res.steps?.length && !res.backups?.length) return base;
  return `${base} ${fmt('settings.clearMatches.steps', {
    steps: (res.steps ?? []).join(', ') || '—',
    paths: (res.backups ?? []).join('; ') || res.backupPath || '—',
  })}`;
}

/** 点「清除全部战绩」：modal 二次确认 → 禁用按钮 → 等主进程清除结果 → 回写提示 */
async function runClearMatches(): Promise<void> {
  const btn = ui.$('#btn-clear-matches') as HTMLButtonElement;
  const msg = ui.$('#clear-matches-msg');
  // 破坏性动作：.btn.danger + modal 二次确认（§4.3）。主进程不再另弹原生确认框，
  // 这里是唯一的一道确认；正文写清备份与回滚口径。
  if (!(await confirmByKey('clearMatches', true))) return;
  try {
    const res = await withButtonLoading(btn, () => ui.api.clearMatches());
    const text = clearMatchesResultText(res);
    // IR2-E-41：结果只写一处。成功走 toast（带「撤销」），行内清空——此前行内与 15 秒 toast
    // 各写一遍、toast 正好盖住行内；失败只写行内（紧挨着按钮，带路径的长句也放得下）
    setClearMatchesMsg(msg, res.ok ? '' : text);
    // 确认在上面的 modal 里做完了，主进程不再回 'cancel'：走到这里就是真失败
    if (res.ok && res.undoBackup) {
      // F2-13：清除前另写了标准备份包，toast 直接给「撤销」（两段式恢复，会自动重启）
      toast('ok', text, {
        action: { label: t('settings.clearMatches.undo'), onClick: () => void undoClearMatches() },
        durationMs: 15_000,
      });
    } else if (res.ok) toastOk(text);
    else if (!msg) notifyErr(text, btn);
  } catch (err) {
    console.warn('[settings] clear matches failed', err);
    setClearMatchesMsg(msg, t('settings.clearMatches.err'));
    if (!msg) notifyErr(t('settings.clearMatches.err'), btn);
  }
}

/**
 * 「数据与备份」一行（IR2-G-05）：立即备份 / 从备份恢复 / 打开备份目录，动作在 ui/backup.ts。按用户裁决
 * 备份 / 恢复只留这一处（战绩页页头、状态页结论条「更多」里的入口已去掉）；普通模式平铺也带这一行（NORMAL_ROWS）。
 */
function bindDataBackupRow(): void {
  const backup = document.getElementById('btn-settings-backup') as HTMLButtonElement | null;
  if (backup && !backup.dataset.bound) {
    backup.dataset.bound = '1';
    onAsync(backup, 'click', () => runBackupData(ui.api, backup));
  }
  const restore = document.getElementById('btn-settings-restore') as HTMLButtonElement | null;
  if (restore && !restore.dataset.bound) {
    restore.dataset.bound = '1';
    onAsync(restore, 'click', () => runRestoreData(ui.api, restore));
  }
  const open = document.getElementById('btn-settings-open-backups') as HTMLButtonElement | null;
  if (open && !open.dataset.bound) {
    open.dataset.bound = '1';
    onAsync(open, 'click', () => openBackupsFolder(ui.api));
  }
}

/** 「清除全部战绩」旁的行内结果槽：只放失败原因；空串 = 清空（IR2-E-41） */
function setClearMatchesMsg(msg: HTMLElement | null, text: string): void {
  if (!msg) return;
  msg.className = 'hint';
  msg.textContent = text;
}

/** 清除战绩的「撤销」：恢复最新一份清除前备份包（主进程确认后暂存并自动重启换入，F2-13） */
async function undoClearMatches(): Promise<void> {
  // IR2-E-41：撤销的结果由下面的 toast 说；行内不能还挂着「已清除 30 条」
  setClearMatchesMsg(document.getElementById('clear-matches-msg'), '');
  try {
    const res = await ui.api.restoreData({ preClear: true });
    if (res.ok) toast('ok', fmtPlural('status.restoreDone', res.restored?.length ?? 0));
    else if (res.error === 'empty') toast('err', t('status.restoreEmpty'));
    else if (res.error !== 'cancel') toast('err', t('status.restoreFailed'));
  } catch (err) {
    console.warn('[settings] undo clear matches failed', err);
    toast('err', t('status.restoreFailed'));
  }
}

export function bindSettingsEvents(): void {
  // 绑定发生在第一次 renderSettings 之前，行必须先生成出来，否则这里全是 null
  fillAllSettingRows();
  // 启动期断言：每个 data-setting 必须命中设置 schema 已知键（拼错即抛，防静默失效）
  if (liveState()) assertDataSettingsKnown(liveState()!.settings);

  // 语言不是 AppSettings 补丁键，走专用 setLang IPC，不进 data-setting 循环
  (ui.$('#set-lang') as HTMLSelectElement).addEventListener('change', (e) => {
    const select = e.target as HTMLSelectElement;
    // set-lang 现在返回 {ok,error}（M-07）：保存失败要回退到 state 里的当前语言并提示（R-07）
    const failed = (reason: unknown) => {
      console.warn('[settings] set-lang failed', reason);
      const cur = liveState()?.settings.lang;
      if (cur) select.value = cur;
      flashSettingFailed('lang');
    };
    ui.api
      .setLang(select.value)
      .then((res) => {
        if (res && res.ok === false) failed(res.error);
        else noteApplyErrors(res);
      })
      .catch(failed);
  });
  bindDataSettings();

  onAsync(ui.$('#btn-http-overlay-copy'), 'click', async () => {
    const url = ui.getHttpOverlayUrl();
    if (!url) return;
    const btn = ui.$('#btn-http-overlay-copy') as HTMLButtonElement;
    try {
      await navigator.clipboard.writeText(url);
      notifyOk(tOr('settings.httpOverlay.copied', 'Copied'), btn);
    } catch {
      /* 剪贴板失败时不暴露 token 到 DOM：只给 toast / 按钮文案，不写进页面 */
      notifyErr(tOr('settings.httpOverlay.copyFailed', 'Copy failed'), btn);
    }
  });
  onAsync(ui.$('#btn-http-overlay-rotate'), 'click', async () => {
    if (!ui.getHttpOverlayUrl()) return;
    const button = ui.$('#btn-http-overlay-rotate') as HTMLButtonElement;
    if (!(await confirmByKey('rotateToken', true))) return;
    setButtonLoading(button, true);
    try {
      const result = await ui.api.rotateHttpOverlayToken();
      if (result.ok) {
        ui.setHttpOverlayUrl(result.url ?? null);
        ui.clearHttpOverlayUrlKey();
        ui.scheduleRender();
        toastOk(tOr('toast.saved', 'Saved'));
      } else {
        notifyErr(tOr('settings.saveFailed', 'Failed to save setting'), button);
      }
    } catch {
      notifyErr(tOr('settings.saveFailed', 'Failed to save setting'), button);
    } finally {
      setButtonLoading(button, false);
      button.disabled = !liveState()?.settings.httpOverlayEnabled || !ui.getHttpOverlayUrl();
    }
  });

  // 手动清除战绩（M-01）：二次确认在上面的 modal 里；结果文案含备份路径
  ui.$('#btn-clear-matches').addEventListener('click', () => void runClearMatches());

  onAsync(ui.$('#btn-reset-overlay'), 'click', async () => {
    if (!(await confirmByKey('resetLayout', false))) return;
    const btn = ui.$('#btn-reset-overlay');
    await ui.api
      .setSetting({ ...OVERLAY_LAYOUT_RESET_PATCH })
      .then((res) => {
        if (res && res.ok === false) {
          console.warn('[settings] reset overlay failed', res.error);
          notifyErr(tOr('settings.saveFailed', 'Failed to save setting'), btn);
        } else {
          toastOk(tOr('toast.saved', 'Saved'));
        }
      })
      .catch((err: unknown) => {
        console.warn('[settings] reset overlay failed', err);
        notifyErr(tOr('settings.saveFailed', 'Failed to save setting'), btn);
      });
  });

  bindSettingsHeader();
  bindAppearanceEvents();
  bindDataBackupRow();
  bindHotkeyCapture();
  bindSecretEyes();
  bindHsPathValidation();
  bindProxyUrlValidation();
  bindGuideEvents();
  // 底图加载失败 → 回退纯色并提示（§7.6）
  onSkinImageFailed(() => toast('warn', tOr('skin.imageFailed', 'Background image failed')));
}

/** data-setting 写回：键已过启动断言，值类型由主进程 settingsSchema 校验兜底 */
function writeSetting(key: string, value: unknown): void {
  const seq = beginSettingWrite(settingWrites, key, value);
  setSaveDot(key, 'saving');
  lastSettingsFp = '';
  void ui.api
    .setSetting({ [key]: value } as Partial<AppSettings>)
    .then((res) => {
      const outcome = finishSettingWrite(
        settingWrites,
        key,
        seq,
        !(res && res.ok === false),
        res && res.ok === false ? (res.error ?? 'write') : undefined,
      );
      if (outcome === 'stale') return;
      setSaveDot(key, outcome === 'fail' ? 'err' : 'ok');
      if (outcome === 'fail') {
        console.warn('[settings] setSetting failed', key, res?.error);
        flashSettingFailed(key);
      } else {
        noteApplyErrors(res);
      }
      // P3-2：宿主皮肤闸摘掉了 skinAdvancedJson（只写这一键时回 invalid）——列出原因
      noteSkinIssues(res);
      lastSettingsFp = '';
      ui.scheduleRender();
    })
    .catch((err: unknown) => {
      const outcome = finishSettingWrite(settingWrites, key, seq, false, 'write');
      if (outcome === 'stale') return;
      setSaveDot(key, 'err');
      console.warn('[settings] setSetting failed', key, err);
      flashSettingFailed(key);
      lastSettingsFp = '';
      ui.scheduleRender();
    });
}

function ensureSettingsChrome(): void {
  // 行先落地：普通模式搬行、依赖灰显、深链、搜索过滤全按 id / 选择器找节点（fill 自身幂等）
  fillAllSettingRows();
  if (settingsChromeReady) return;
  const card = document.querySelector('.card.settings');
  if (!card) return;
  const children = [...card.children];
  let fold: HTMLDetailsElement | null = null;
  for (const el of children) {
    if (el.matches('h2.settings-group')) {
      fold = document.createElement('details');
      fold.className = 'settings-fold';
      fold.open = true;
      const sum = document.createElement('summary');
      sum.className = 'settings-group';
      const key = (el as HTMLElement).dataset.i18n;
      if (key) sum.dataset.i18n = key;
      sum.textContent = el.textContent;
      fold.append(sum);
      el.replaceWith(fold);
    } else if (fold) {
      fold.append(el);
    }
  }
  bindSettingsHeader();
  settingsChromeReady = true;
}

let filterQuery = '';
let filterNewOnly = false;
let lastFilterLang = '';

/**
 * applyI18n 会覆盖高亮槽的 textContent，但旧 data-hl-text 仍在；切语言后先丢掉旧语种原文，
 * 再按当前查询重建 mark，避免下一次过滤把旧文案写回来。
 */
function refreshSettingsFilterLanguage(lang: string): void {
  if (lang === lastFilterLang) return;
  lastFilterLang = lang;
  document
    .querySelectorAll<HTMLElement>(
      '.settings .lbl, .settings .hnt, .settings .name, .settings .desc',
    )
    .forEach((slot) => delete slot.dataset.hlText);
  applySettingsFilter();
}

/**
 * 一个折叠组里的「过滤单元」：整行优先，行内的 hint 不单独隐藏
 *（`.setting-row.row` 同时命中两个选择器，querySelectorAll 只会返回一次）。
 */
function settingUnits(fold: HTMLElement): HTMLElement[] {
  const all = [
    ...fold.querySelectorAll<HTMLElement>(
      '.setting-row, .row, .hint, .btn-row, .counter-modes-wrap, .skin-presets, .fold',
    ),
  ];
  return all.filter((unit) => !all.some((other) => other !== unit && other.contains(unit)));
}

/**
 * 匹配面：可见文本 + `data-keywords` 别名（§5.7）+ `data-keywords-key` 指向的别名文案
 * （settingsMeta.keywordsKey，按当前语言取；IR2-G-06）。
 */
function unitText(unit: HTMLElement): string {
  const aliasKey = unit.dataset.keywordsKey;
  const alias = aliasKey ? t(aliasKey) : '';
  return `${unit.textContent ?? ''} ${unit.dataset.keywords ?? ''} ${alias}`.toLowerCase();
}

function filterSettings(raw: string): void {
  filterQuery = raw.trim().toLowerCase();
  applySettingsFilter();
}

/** 过滤宿主：专家模式是 7 个折叠组，普通模式折叠组整体退场，只过滤平铺容器里那 12 行 */
function filterHosts(): HTMLElement[] {
  if (!normalLayoutOn) return [...document.querySelectorAll<HTMLElement>('.settings-fold')];
  const host = byId(NORMAL_HOST_ID);
  return host ? [host] : [];
}

/** 单个单元是否命中当前查询面（搜索词 + 「本版本新增」两项条件同时成立） */
function unitMatches(unit: HTMLElement, q: string): boolean {
  return (!q || unitText(unit).includes(q)) && (!filterNewOnly || unitIsNew(unit));
}

/** 单元是不是「本版本新增」：只认 syncNewInUi 按应用版本打上的 data-new-current（IR2-G-16） */
function unitIsNew(unit: HTMLElement): boolean {
  return unit.hasAttribute('data-new-current') || !!unit.querySelector('[data-new-current]');
}

/** 版本号里的 major.minor.patch（`v0.9.1-beta.2` → `0.9.1`）；取不到返回空串 */
function versionCore(version: string | undefined): string {
  return /(\d+\.\d+\.\d+)/.exec(version ?? '')?.[1] ?? '';
}

/**
 * 「本版本新增」与「新」角标（IR2-G-16）：只认 `newIn` 等于当前应用版本的行。此前过滤只看
 * 有没有 `data-new-in`——标 0.9.1 的十行在 0.9.0 里算「本版本」，升级之后也永远算，
 * 被标记的行上也没有任何可见标记。一行都不命中时 chip 整个藏起来（并退出「只看新增」）。
 */
function syncNewInUi(appVersion: string | undefined): void {
  const current = versionCore(appVersion);
  let any = false;
  document.querySelectorAll<HTMLElement>('[data-new-in]').forEach((row) => {
    const isNew = !!current && versionCore(row.dataset.newIn) === current;
    if (isNew) {
      row.dataset.newCurrent = '';
      any = true;
    } else {
      delete row.dataset.newCurrent;
    }
    row.querySelector<HTMLElement>(':scope > .new-in')?.classList.toggle('hidden', !isNew);
  });
  const chip = byId('btn-settings-new');
  if (!chip) return;
  setHidden(chip, !any);
  if (any || !filterNewOnly) return;
  filterNewOnly = false;
  chip.classList.remove('active');
  chip.setAttribute('aria-pressed', 'false');
  applySettingsFilter();
}

/**
 * 普通模式下被整组藏起来的设置里还有多少条命中。
 * 普通模式的过滤面只有平铺容器那 12 行，搜「备份」「OBS」「内存」一律 0 命中、
 * 页面整片空白——不告诉用户「东西在专家模式里」，等于让搜索假装这些设置不存在。
 * 深链临时露出的那一组（data-hm-revealed）已经可见，不算在内。
 */
function hiddenMatchCount(q: string): number {
  if (!normalLayoutOn) return 0;
  let n = 0;
  for (const fold of document.querySelectorAll<HTMLElement>(
    '.settings-fold:not([data-hm-revealed])',
  )) {
    for (const unit of settingUnits(fold)) if (unitMatches(unit, q)) n += 1;
  }
  return n;
}

function applySettingsFilter(): void {
  const q = filterQuery;
  const filtering = !!q || filterNewOnly;
  let shown = 0;
  filterHosts().forEach((host) => {
    let any = false;
    for (const unit of settingUnits(host)) {
      const show = unitMatches(unit, q);
      setHidden(unit, !show);
      if (show) {
        any = true;
        shown += 1;
      }
      highlightUnit(unit, show ? q : '');
    }
    // 平铺容器本身不整体收起：普通模式只有它一个宿主，收了就是白屏
    if (!(host instanceof HTMLDetailsElement)) return;
    setHidden(host, filtering && !any);
    if (filtering && any) host.open = true;
  });
  syncFilterNote(filtering, shown, hiddenMatchCount(q));
}

const FILTER_NOTE_ID = 'settings-filter-note';

/**
 * 过滤脚注：空态 +「另有 N 项在专家模式下 · 切换」。
 * 挂在 `.card.settings` 末尾而不是任何一个过滤宿主里——它自己不是一条设置，
 * 进了 settingUnits 会被当成 `.hint` 单元参与匹配、并把宿主的 any 判成真。
 */
function ensureFilterNote(): HTMLElement | null {
  const existing = byId(FILTER_NOTE_ID);
  if (existing) return existing;
  const card = settingsCard();
  if (!card) return null;
  const note = document.createElement('div');
  note.id = FILTER_NOTE_ID;
  note.className = 'settings-filter-note hidden';
  card.append(note);
  return note;
}

function syncFilterNote(filtering: boolean, shown: number, hidden: number): void {
  const note = ensureFilterNote();
  if (!note) return;
  if (!filtering || (shown > 0 && hidden === 0)) {
    note.classList.add('hidden');
    if (note.childElementCount) note.replaceChildren();
    return;
  }
  note.replaceChildren();
  const text = document.createElement('span');
  // `.hint` 是全局的（tokens.css），`.hnt` 只在 .setting-row 里有规则；两个都挂，
  // 与 index.html 里 `<p class="hnt hint">` 同一写法。脚注不在任何过滤宿主里，
  // 所以带 .hint 也不会被 settingUnits 当成一个「设置单元」扫进去。
  text.className = 'hnt hint';
  text.textContent =
    hidden > 0 ? fmtPlural('settings.filterMoreInExpert', hidden) : t('settings.filterEmpty');
  note.append(text);
  if (hidden > 0) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'btn ghost';
    const label = document.createElement('span');
    label.textContent = t('settings.filterSwitchExpert');
    btn.append(label);
    // 切过去后 renderSettings 会按新 state 重排，applySettingsFilter 随之重跑，
    // 当前查询原样保留 —— 用户刚打的那几个字不该被模式切换吃掉
    btn.addEventListener('click', () => writeUiMode('expert'));
    note.append(btn);
  }
  note.classList.remove('hidden');
}

/** 命中词高亮：只动 label / hint 这类纯文本槽，原文存 data-hl-text 以便还原 */
function highlightUnit(unit: HTMLElement, q: string): void {
  unit.querySelectorAll<HTMLElement>('.lbl, .hnt, .name, .desc').forEach((slot) => {
    const original = slot.dataset.hlText ?? slot.textContent ?? '';
    const idx = q ? original.toLowerCase().indexOf(q) : -1;
    if (idx < 0) {
      if (slot.dataset.hlText != null) {
        slot.textContent = original;
        delete slot.dataset.hlText;
      }
      return;
    }
    slot.dataset.hlText = original;
    const hit = document.createElement('mark');
    hit.textContent = original.slice(idx, idx + q.length);
    slot.replaceChildren(
      document.createTextNode(original.slice(0, idx)),
      hit,
      document.createTextNode(original.slice(idx + q.length)),
    );
  });
}

/** 顶部页头：搜索框（Esc 清空）、「本版本新增」chip、左侧分组导航 */
function bindSettingsHeader(): void {
  const search = document.getElementById('settings-search') as HTMLInputElement | null;
  if (search && !search.dataset.bound) {
    search.dataset.bound = '1';
    search.addEventListener('input', () => filterSettings(search.value));
    search.addEventListener('keydown', (e) => {
      if ((e as KeyboardEvent).key !== 'Escape') return;
      search.value = '';
      filterSettings('');
    });
  }
  const newBtn = document.getElementById('btn-settings-new');
  if (newBtn && !newBtn.dataset.bound) {
    newBtn.dataset.bound = '1';
    newBtn.addEventListener('click', () => {
      filterNewOnly = !filterNewOnly;
      newBtn.classList.toggle('active', filterNewOnly);
      newBtn.setAttribute('aria-pressed', String(filterNewOnly));
      applySettingsFilter();
    });
  }
  bindSettingsNav();
}

function foldOf(group: string): HTMLDetailsElement | null {
  return document.querySelector<HTMLDetailsElement>(
    `.settings-fold[data-group="${CSS.escape(group)}"]`,
  );
}

function markNav(group: string): void {
  document.querySelectorAll<HTMLElement>('.settings-nav .nav-btn[data-group]').forEach((btn) => {
    const on = btn.dataset.group === group;
    btn.classList.toggle('active', on);
    if (on) btn.setAttribute('aria-current', 'page');
    else btn.removeAttribute('aria-current');
  });
}

/** 设置页的粘顶偏移（IR-E2-10：与卡组库共用 `pageStickyOffsetPx`，别再各自硬编码）。 */
function settingsStickyOffsetPx(): number {
  return pageStickyOffsetPx('tab-settings');
}

/**
 * 点左栏分组后的「导航锁」（IR2-E-14）：smooth 滚动途中 IntersectionObserver 会按观察带把高亮
 * 改回途经 / 停靠处的别组——「数据」组短且在页底，滚到底时观察带（视口上 40%）里只剩「主播工具」
 * 的尾巴，点「数据」最终高亮「主播工具」。锁定期间忽略观察回调；滚动还在进行就顺延，停下后才解锁。
 */
let navLockUntil = 0;
const NAV_LOCK_MS = 900;
const NAV_LOCK_SETTLE_MS = 200;

/** 设置页的滚动容器（#content）是否已滚到底；没有可滚动余量（内容不足一屏）不算到底 */
function settingsScrolledToBottom(): boolean {
  const scroller = document.getElementById('content');
  if (!scroller || scroller.scrollHeight <= scroller.clientHeight) return false;
  return scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 2;
}

/** 最后一个露着的分组（滚到底时高亮它：再短的末组也够不到观察带） */
function lastVisibleGroup(folds: readonly HTMLElement[]): string {
  for (let i = folds.length - 1; i >= 0; i -= 1) {
    const fold = folds[i]!;
    if (!fold.hidden && !fold.classList.contains('hidden')) return fold.dataset.group ?? '';
  }
  return '';
}

function bindSettingsNav(): void {
  const nav = document.querySelector<HTMLElement>('.settings-nav');
  if (!nav || nav.dataset.bound) return;
  nav.dataset.bound = '1';
  nav.querySelectorAll<HTMLButtonElement>('.nav-btn[data-group]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const group = btn.dataset.group ?? '';
      const fold = foldOf(group);
      if (!fold) return;
      fold.open = true;
      fold.style.scrollMarginTop = `${settingsStickyOffsetPx()}px`;
      navLockUntil = Date.now() + NAV_LOCK_MS;
      fold.scrollIntoView({ behavior: 'smooth', block: 'start' });
      markNav(group);
    });
  });
  const folds = [...document.querySelectorAll<HTMLElement>('.settings-fold[data-group]')];
  // 滚动中顺延导航锁；没锁时滚到底就高亮最后一组（观察带够不到页底的短组，IR2-E-14）
  document.getElementById('content')?.addEventListener(
    'scroll',
    () => {
      const now = Date.now();
      if (now < navLockUntil) {
        navLockUntil = Math.max(navLockUntil, now + NAV_LOCK_SETTLE_MS);
        return;
      }
      if (!document.querySelector('#tab-settings.active') || !settingsScrolledToBottom()) return;
      const last = lastVisibleGroup(folds);
      if (last) markNav(last);
    },
    { passive: true },
  );
  if (!folds.length || typeof IntersectionObserver !== 'function') return;
  // 页头高与栅格间距分别是 56 / 16；观察线与 sticky/锚点共用计算值，避免 56/72 漂移。
  const stickyOffset = settingsStickyOffsetPx();
  const io = new IntersectionObserver(
    (entries) => {
      if (Date.now() < navLockUntil) return;
      if (settingsScrolledToBottom()) {
        const last = lastVisibleGroup(folds);
        if (last) {
          markNav(last);
          return;
        }
      }
      const top = entries
        .filter((e) => e.isIntersecting)
        .sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top)[0];
      const group = (top?.target as HTMLElement | undefined)?.dataset.group;
      if (group) markNav(group);
    },
    { rootMargin: `-${stickyOffset}px 0px -60% 0px`, threshold: 0 },
  );
  folds.forEach((fold) => io.observe(fold));
}

function syncSettingErrorUi(): void {
  document.querySelectorAll<HTMLElement>('[data-setting]').forEach((el) => {
    const key = el.dataset.setting ?? '';
    const err = key ? settingWrites.errors.get(key) : undefined;
    el.classList.toggle('setting-error', !!err);
    setTip(el, err ? tOr('settings.saveFailed', 'Failed to save setting') : '');
    const row = el.closest('.setting-row, .row');
    // data-local 的错误行由热键 / 安装目录校验自己维护，写回事务不得清掉它
    let hint = row?.querySelector<HTMLElement>('.setting-error-msg:not([data-local])');
    if (err) {
      if (!hint && row) {
        hint = document.createElement('span');
        hint.className = 'setting-error-msg hint';
        row.append(hint);
      }
      if (hint) hint.textContent = tOr('settings.saveFailed', 'Failed to save setting');
    } else {
      hint?.remove();
    }
  });
}

/** 启动期断言：拼错的 data-setting 直接抛错，绝不静默失效（P2-17） */
export function assertDataSettingsKnown(settings: AppSettings): void {
  const known = new Set(Object.keys(settings));
  document.querySelectorAll<HTMLElement>('[data-setting]').forEach((el) => {
    const key = el.dataset.setting ?? '';
    if (!known.has(key)) {
      throw new Error(
        `[settings] data-setting 键「${key}」不在设置 schema 中（元素 #${el.id || '?'}）`,
      );
    }
  });
}

/**
 * data-setting 驱动的设置绑定（P2-17）：控件类型决定绑定方式——
 * checkbox 直写布尔、range 本地预览+去抖提交、select 直写、
 * password 走密钥保存流程、number 解析失败回退 data-setting-default、
 * 其余文本 trim 后写入。streamerMode 例外：隐私 fail-close 路径见 bindPrivacyEvents。
 */
export function bindDataSettings(): void {
  document.querySelectorAll<HTMLElement>('[data-setting]').forEach((el) => {
    const key = el.dataset.setting ?? '';
    if (key === 'streamerMode') return;
    if (el instanceof HTMLSelectElement) {
      el.addEventListener('change', () => writeSetting(key, el.value));
      return;
    }
    if (!(el instanceof HTMLInputElement)) return;
    switch (el.type) {
      case 'checkbox':
        el.addEventListener('change', () => writeSetting(key, el.checked));
        return;
      case 'range':
        bindRangeInput(el, key);
        return;
      case 'password':
        bindSecretInput(el, key);
        return;
      case 'number':
        el.addEventListener('change', () => {
          const n = parseInt(el.value, 10);
          writeSetting(
            key,
            Number.isFinite(n) ? n : parseInt(el.dataset.settingDefault ?? '0', 10),
          );
        });
        return;
      default:
        // 只读捕获框（热键）由 bindHotkeyCapture 负责写回，不挂通用 change
        if (!el.readOnly) el.addEventListener('change', () => writeSetting(key, el.value.trim()));
    }
  });
}

/** 滑条：input 只做本地预览（百分比标签，查找口径与 rangeLabelFor 单源，R-21），change/去抖后才持久化 */
function bindRangeInput(el: HTMLInputElement, key: string): void {
  const label = rangeLabelFor(el);
  let timer: number | null = null;
  const commit = () => {
    timer = null;
    writeSetting(key, parseFloat(el.value));
  };
  el.addEventListener('input', () => {
    if (label) label.textContent = rangeLabelText(el, parseFloat(el.value));
    el.style.setProperty('--fill', rangeFillPercent(el));
    if (timer != null) window.clearTimeout(timer);
    timer = window.setTimeout(commit, 200);
  });
  el.addEventListener('change', () => {
    if (timer != null) window.clearTimeout(timer);
    commit();
  });
}

/** 密钥输入（OBS 密码 / Twitch OAuth）：成功后回显掩码，失败保留原值并提示 */
function bindSecretInput(input: HTMLInputElement, key: string): void {
  // 失败提示不再挂死在控件上：再次输入即清除（R-26）
  input.addEventListener('input', () => input.setCustomValidity(''));
  onAsync(input, 'change', async () => {
    input.setCustomValidity('');
    try {
      const res = await ui.api.setSetting({ [key]: input.value } as Partial<AppSettings>);
      if (!res.ok) throw new Error(res.error ?? 'write');
      input.value = '••••••';
    } catch {
      input.setCustomValidity(
        tOr(
          'settings.secretSaveFailed',
          'Failed to save the secret; previous value unchanged, please retry',
        ),
      );
      input.reportValidity();
    }
  });
}

/** 隐私域：主播模式开关。开启必须本地 fail-close——先清 DOM/缓存，再等主进程持久化与脱敏快照 */
export function bindPrivacyEvents(): void {
  // 与 bindSettingsEvents 同理：行由 SETTING_ROWS 生成，不先落地这里就是 null（fill 幂等）
  fillAllSettingRows();
  const input = ui.$('#set-streamer-mode') as HTMLInputElement;
  input.addEventListener('change', () => {
    const checked = input.checked;
    const cur = liveState();
    if (!checked || !cur) {
      writeSetting('streamerMode', checked);
      return;
    }
    const before = cur;
    const opponent = t('mask.opponent');
    let bgIndex = 0;
    ui.replaceState({
      ...cur,
      settings: { ...cur.settings, streamerMode: true },
      opp: cur.opp.name ? { ...cur.opp, name: opponent } : cur.opp,
      bg: cur.bg
        ? {
            ...cur.bg,
            heroes: cur.bg.heroes.map((hero) => {
              if (!/#\d+/.test(hero.name)) return hero;
              bgIndex++;
              return {
                ...hero,
                name: t('mask.opponentN').split('{n}').join(String(bgIndex)),
              };
            }),
          }
        : null,
    });
    onStreamerMatchesOptimistic();
    ui.scheduleRender();
    const rollback = () => {
      input.checked = false;
      const now = liveState();
      if (!now) return;
      ui.replaceState({
        ...now,
        settings: { ...now.settings, streamerMode: false },
        opp: before.opp.name ? { ...now.opp, name: before.opp.name } : now.opp,
        bg: now.bg
          ? {
              ...now.bg,
              heroes: now.bg.heroes.map((hero) => {
                const original = before.bg?.heroes.find(
                  (candidate) =>
                    candidate.heroCardId === hero.heroCardId && candidate.isMine === hero.isMine,
                );
                return { ...hero, name: original?.name ?? hero.name };
              }),
            }
          : null,
      });
      onStreamerMatchesRollback();
      ui.scheduleRender();
      void maybeRefetchMatches(true);
      // IR-E-14：此前只把勾取消、什么都不说——开关自己弹回去，用户不知道隐私保护没生效
      notifyErr(t('settings.streamerMode.enableFailed'), input);
    };
    void ui.api
      .setSetting({ streamerMode: true })
      .then((result) => {
        if (!result.ok) rollback();
      })
      .catch(rollback);
  });
}

/* ═══════════════════ 通用小件（图标 / 保存点 / 行内错误） ═══════════════════ */

/** 图标节点；单源：shared/dom.svgIcon */
const icon: (name: string, cls?: string) => SVGSVGElement = svgIcon;

/** 行内定位小件：新 DOM 缺失时一律返回 null，调用方直接跳过（旧 HTML / 独立面板窗） */
function byId<T extends HTMLElement = HTMLElement>(id: string): T | null {
  const el = document.getElementById(id);
  return el instanceof HTMLElement ? (el as T) : null;
}

type SaveDotState = 'saving' | 'ok' | 'err';
const saveDotTimers = new Map<string, number>();

/**
 * 每行右侧 16px 保存点（§4.3「状态点」，启用孤儿键 `settings.saving`）：
 * 写入中 `i-loading`、成功 `i-ok-f` 1.2s 后淡出、失败 `i-err-f` 常驻。
 */
function setSaveDot(key: string, state: SaveDotState): void {
  const target = document.querySelector<HTMLElement>(`[data-setting="${CSS.escape(key)}"]`);
  const dot = target?.closest('.setting-row, .row')?.querySelector<HTMLElement>('.save-dot');
  if (!dot) return;
  const prev = saveDotTimers.get(key);
  if (prev != null) window.clearTimeout(prev);
  const iconName = state === 'saving' ? 'i-loading' : state === 'ok' ? 'i-ok-f' : 'i-err-f';
  dot.className = `save-dot ${state === 'saving' ? 'info' : state}`;
  dot.replaceChildren(icon(iconName));
  setTip(
    dot,
    state === 'err'
      ? tOr('settings.saveFailed', 'Failed to save setting')
      : tOr('settings.saving', 'Saving…'),
  );
  if (state !== 'ok') return;
  saveDotTimers.set(
    key,
    window.setTimeout(() => {
      saveDotTimers.delete(key);
      dot.className = 'save-dot';
      dot.replaceChildren();
      setTip(dot, '');
    }, 1200),
  );
}

/** 行内错误（`.setting-error-msg` + `i-err-f`）；`data-local` 标记不被写回事务清掉 */
function setRowError(anchor: HTMLElement | null, text: string): void {
  const row = anchor?.closest('.setting-row, .row');
  if (!row) return;
  let msg = row.querySelector<HTMLElement>('.setting-error-msg[data-local]');
  if (!text) {
    msg?.remove();
    return;
  }
  if (!msg) {
    msg = document.createElement('span');
    msg.className = 'setting-error-msg';
    msg.dataset.local = '1';
    row.append(msg);
  }
  msg.replaceChildren(icon('i-err-f'), document.createTextNode(text));
}

/* ═══════════════════ 批量写回（预设 / 信息量档位 / 全部重置） ═══════════════════ */

function noteApplyErrors(res: { applyErrors?: string[] } | undefined): void {
  if (!res?.applyErrors?.length) return;
  toast(
    'warn',
    fmtOr('toast.settingApplyFailed', 'Saved, but some features did not apply: {steps}', {
      steps: res.applyErrors.join(', '),
    }),
  );
}

/**
 * 宿主皮肤闸摘掉了补丁里的 `skinAdvancedJson`（P3-2，回包 `skinIssues`）：该键没写，逐条列原因
 * （与「校验」同一组提示行）。没摘返回 false。
 */
function noteSkinIssues(res: { skinIssues?: SkinIssue[] } | undefined): boolean {
  const issues = res?.skinIssues;
  if (!issues?.length) return false;
  showSkinMsg('err', skinIssueText(issues[0]!));
  renderSkinNotes([], issues);
  return true;
}

/** 一次 IPC 写多键：每键各自记账与保存点，语义与 writeSetting 一致 */
function writeSettings(patch: Partial<AppSettings>): Promise<boolean> {
  const keys = Object.keys(patch);
  if (!keys.length) return Promise.resolve(true);
  const seqs = new Map<string, number>();
  for (const key of keys) {
    seqs.set(key, beginSettingWrite(settingWrites, key, (patch as Record<string, unknown>)[key]));
    setSaveDot(key, 'saving');
  }
  lastSettingsFp = '';
  // `rejected`：宿主皮肤闸摘掉的那一键（其余键已写）——按失败记账（P3-2）
  const settle = (ok: boolean, error?: string, rejected?: string): boolean => {
    let failed = false;
    for (const key of keys) {
      const keyOk = ok && key !== rejected;
      const outcome = finishSettingWrite(
        settingWrites,
        key,
        seqs.get(key) ?? 0,
        keyOk,
        keyOk ? error : (error ?? 'invalid'),
      );
      if (outcome === 'stale') continue;
      setSaveDot(key, outcome === 'fail' ? 'err' : 'ok');
      if (outcome === 'fail') failed = true;
    }
    if (failed) notifyErr(tOr('toast.settingFailed', 'Failed to save setting'));
    lastSettingsFp = '';
    ui.scheduleRender();
    return ok && !failed;
  };
  return ui.api
    .setSetting(patch)
    .then((res) => {
      const ok = !(res && res.ok === false);
      // P3-2：宿主皮肤闸摘掉了 skinAdvancedJson（其余键照写）——这一键按失败记账并列出原因，
      // 调用方（恢复上一个等）据此不再提示「已保存」
      const screened = noteSkinIssues(res);
      const rejected = ok && screened ? 'skinAdvancedJson' : undefined;
      const saved = settle(ok, ok ? undefined : (res?.error ?? 'write'), rejected);
      if (saved) noteApplyErrors(res);
      return saved;
    })
    .catch((err: unknown) => {
      console.warn('[settings] setSetting batch failed', keys, err);
      settle(false, 'write');
      return false;
    });
}

/**
 * `prevSettingsSnapshot` 两类快照（IR-E-02 → IR2-G-25）：外观预设 / 「全部重置外观」写 `skin`，
 * 引导选档 / 专家开关写 `mode`；皮肤画廊「恢复上一个」与系统组「恢复上次设置」各读各的。
 *
 * IR-E-02 用同一个槽位 + `__kind` 标记解决了「越界读」，但仍是单槽：选一次皮肤预设就把引导 / 专家
 * 开关留下的快照覆盖掉，系统组「恢复上次设置」静默变灰（IR2-G-25）。现在同一个 JSON 里按类分键
 * `{"__v":2,"mode":{…},"skin":{…}}`，写一类时保留另一类。Rust 侧只把它当 ≤16 KB 的 JSON 对象文本，
 * 不解释内容，不需要改 schema。旧格式（`{"__kind":"mode",…}`）照常读成对应那一类（R2）。
 */
type SnapshotKind = 'mode' | 'skin';
const SNAPSHOT_KINDS: readonly SnapshotKind[] = ['mode', 'skin'];
type SnapshotSlot = Partial<Record<SnapshotKind, Record<string, unknown>>>;

const isPlainObject = (v: unknown): v is Record<string, unknown> =>
  !!v && typeof v === 'object' && !Array.isArray(v);

/** 解析槽位：新格式按类取；旧格式按 `__kind` 归到那一类；认不出（含 IR-E-02 之前的无标记快照）当空 */
function parseSnapshotSlot(raw: string): SnapshotSlot {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw || '{}');
  } catch {
    return {};
  }
  if (!isPlainObject(parsed)) return {};
  if (parsed.__v === 2) {
    const slot: SnapshotSlot = {};
    for (const kind of SNAPSHOT_KINDS) {
      const part = parsed[kind];
      if (isPlainObject(part)) slot[kind] = part;
    }
    return slot;
  }
  const legacy = parsed.__kind;
  if (legacy !== 'mode' && legacy !== 'skin') return {};
  const { __kind: _kind, ...rest } = parsed;
  return { [legacy]: rest };
}

/** 槽位 → JSON；两类都空时写 `{}`（与旧的「清空槽位」同值） */
function serializeSnapshotSlot(slot: SnapshotSlot): string {
  const out: Record<string, unknown> = { __v: 2 };
  let any = false;
  for (const kind of SNAPSHOT_KINDS) {
    const part = slot[kind];
    if (!part || !Object.keys(part).length) continue;
    out[kind] = part;
    any = true;
  }
  return any ? JSON.stringify(out) : '{}';
}

/**
 * 把 `kind` 这一类换成 `body`、另一类原样保留，返回新槽位 JSON（IR2-G-25）。上限按 UTF-8 字节计、
 * 与 Rust 净化同口径（IR-G1c-09）：两类合起来超限时先舍掉另一类；这一类自己都放不下返回 null
 * （调用方提示用户，槽位保持原样——不写半截，也不拿 `{}` 把另一类冲掉）。
 */
export function composeSnapshot(
  prevRaw: string,
  kind: SnapshotKind,
  body: Record<string, unknown>,
): string | null {
  const slot = parseSnapshotSlot(prevRaw);
  slot[kind] = body;
  const json = serializeSnapshotSlot(slot);
  if (snapshotFitsLimit(json)) return json;
  const alone = serializeSnapshotSlot({ [kind]: body });
  return snapshotFitsLimit(alone) ? alone : null;
}

/** 快照超限：这次不保留「恢复上一个」，并告诉用户（IR-G1c-09：此前静默放弃） */
function noteSnapshotTooLarge(): void {
  toast(
    'warn',
    tOr('toast.snapshotTooLarge', 'Too many settings changed to keep an undo snapshot this time'),
  );
}

/**
 * 被改动键的快照（§5.2 / §7.8「恢复上一个」），写进 `kind` 那一类、另一类保留。超 16 KB 直接放弃、
 * 不写半截；上限按 UTF-8 字节计，与 Rust 净化同口径（IR-G1c-09，`snapshotFitsLimit`），超限时提示用户
 * 并返回原槽位不变。
 */
function snapshotOf(s: AppSettings, keys: readonly string[], kind: SnapshotKind): string {
  const body: Record<string, unknown> = {};
  for (const key of keys) {
    if (key === 'prevSettingsSnapshot') continue;
    body[key] = settingField(s, key);
  }
  const json = composeSnapshot(s.prevSettingsSnapshot, kind, body);
  if (json !== null && snapshotFitsLimit(json)) return json;
  noteSnapshotTooLarge();
  return s.prevSettingsSnapshot || '{}';
}

/** 按 `kind` 取快照；槽位里没有这一类（或是另一侧写的旧格式）一律当空，不越界读 */
function readSnapshot(s: AppSettings, kind: SnapshotKind): Record<string, unknown> {
  return parseSnapshotSlot(s.prevSettingsSnapshot)[kind] ?? {};
}

function hasSnapshot(s: AppSettings, kind: SnapshotKind): boolean {
  return Object.keys(readSnapshot(s, kind)).some((key) => key in s);
}

/**
 * 「恢复上一个 / 恢复上次设置」：把匹配 `kind` 的快照键写回，并只清掉这一类（另一类留着，IR2-G-25）。
 * 只在写入确认成功后才提示与刷新皮肤（IR-E-02 附带修：此前写入结果返回前就弹了「已保存」）；
 * 写入失败保留快照原样，允许用户再点一次。
 */
async function restorePrev(kind: SnapshotKind): Promise<void> {
  const s = liveState()?.settings;
  if (!s) return;
  const snap = readSnapshot(s, kind);
  const keys = Object.keys(snap).filter((key) => key in s && key !== 'prevSettingsSnapshot');
  if (!keys.length) return;
  const patch: Record<string, unknown> = {};
  for (const key of keys) patch[key] = snap[key];
  const rest = parseSnapshotSlot(s.prevSettingsSnapshot);
  delete rest[kind];
  patch.prevSettingsSnapshot = serializeSnapshotSlot(rest);
  const ok = await writeSettings(patch as Partial<AppSettings>);
  if (!ok) return;
  applyLiveSkin({ ...s, ...patch } as AppSettings);
  toastOk(tOr('toast.saved', 'Saved'));
}

/* ═══════════════════ 外观组 · 皮肤（§5.7 / §7.1 / §7.3 / §7.8） ═══════════════════ */

const SKIN_KEYS = [
  'skinPreset',
  'skinBase',
  'skinBgMode',
  'skinBgColor',
  'skinBgImage',
  'skinBgMask',
  'skinBgBlur',
  'skinBgFit',
  'skinAccent',
  'skinClassScheme',
  'skinSemanticScheme',
  'skinAdvancedJson',
] as const;

/** 12 个 skin* 键的出厂值：shared/skin.SKIN_SETTING_DEFAULTS（与 Rust AppSettings::default 同值，sharedModules.test「IR-G3-02 ③」+ settings_compat 闭环） */
const SKIN_DEFAULTS: Pick<AppSettings, (typeof SKIN_KEYS)[number]> = SKIN_SETTING_DEFAULTS;

function skinInput(s: AppSettings): SkinApplyInput {
  return {
    skinPreset: s.skinPreset,
    // `auto` 在入口就落档：预设缩略图与 `.skin-preview` 直接吃 deriveSimple，
    // 不经渲染层注入点，不在这里解析就会一律按深色画。resolveSkinBase 幂等，重复解析无害。
    skinBase: resolveSkinBase(s.skinBase, prefersLightScheme()),
    skinBgMode: s.skinBgMode,
    skinBgColor: s.skinBgColor,
    skinBgImage: s.skinBgImage,
    skinBgMask: s.skinBgMask,
    skinBgBlur: s.skinBgBlur,
    skinBgFit: s.skinBgFit,
    skinAccent: s.skinAccent,
    skinClassScheme: s.skinClassScheme,
    skinSemanticScheme: s.skinSemanticScheme,
    skinAdvancedJson: s.skinAdvancedJson,
    overlayOpacity: s.overlayOpacity,
  };
}

/** 上次注入的皮肤输入指纹：拖滑杆 / render 循环里重复注入同一套 token 没有意义 */
let lastSkinSig = '';

/** 注入皮肤并把回退原因渲染成 `.note.warn`（§7.8）；注入失败不阻断设置页 */
function applyLiveSkin(s: AppSettings): void {
  const input = skinInput(s);
  // IR-E-11：指纹只按皮肤输入算，不含语言——切语言时皮肤 token 本身没变，
  // renderSkinNotes 被短路跳过，回退提示（.note.warn/.err）停在切语言前的那门语言。
  const sig = `${liveState()?.lang ?? ''}|${JSON.stringify(input)}`;
  if (sig === lastSkinSig) return;
  lastSkinSig = sig;
  try {
    const res = applySkinFromSettings(input);
    renderSkinNotes(res.warnings, res.errors);
  } catch (err) {
    console.warn('[settings] apply skin failed', err);
  }
  renderSkinPreview();
}

function skinNoteHost(): HTMLElement | null {
  const existing = byId('skin-warn-host');
  if (existing) return existing;
  const msg = byId('skin-msg');
  const fold = document.querySelector<HTMLElement>('.settings-fold[data-group="appearance"]');
  if (!msg && !fold) return null;
  const host = document.createElement('div');
  host.id = 'skin-warn-host';
  if (msg) msg.after(host);
  else fold!.append(host);
  return host;
}

/**
 * 皮肤提示码 → 当前语言的一句话（D1-09）：shared/skin 只产出 `{code, params}`，
 * 模板在 `skin.issue.<code>`；带计数的走复数（英文 n = 1 取 `.one`）。
 */
function skinIssueText(i: SkinIssue): string {
  const key = `skin.issue.${i.code}`;
  const params = i.params ?? {};
  return typeof params.n === 'number' ? fmtPlural(key, params.n, params) : fmt(key, params);
}

/** 回退原因行：errors 走 `.note.err`，warnings 走 `.note.warn`（§7.8） */
function renderSkinNotes(warnings: SkinIssue[], errors: SkinIssue[]): void {
  const host = skinNoteHost();
  if (!host) return;
  host.replaceChildren();
  const rows: [string, SkinIssue[]][] = [
    ['err', errors],
    ['warn', warnings],
  ];
  for (const [kind, list] of rows) {
    for (const item of list) {
      const note = document.createElement('p');
      note.className = `note ${kind}`;
      note.append(
        icon(kind === 'err' ? 'i-err-f' : 'i-warn-f'),
        document.createTextNode(skinIssueText(item)),
      );
      host.append(note);
    }
  }
}

function isPresetId(id: string): id is PresetId {
  return Object.prototype.hasOwnProperty.call(SKIN_PRESETS, id);
}

/** `charcoal-gold` → `skin.preset.charcoalGold.*` */
function presetLabel(id: string): { name: string; desc: string } {
  const camel = id.replace(/-([a-z])/g, (_m, c: string) => c.toUpperCase());
  return {
    name: tOr(`skin.preset.${camel}.name`, id),
    desc: tOr(`skin.preset.${camel}.desc`, ''),
  };
}

/**
 * 预览 / 缩略图里的一个色块。
 * 几何与配色都在 main.css 的 `.skin-prev-*` / `.skin-thumb-*`；真正随皮肤变的颜色
 * （边框、职业色）经 CSS 变量传进来，不再把整条 cssText 写在 TS 里。
 */
function box(className: string, vars?: Record<string, string>): HTMLElement {
  const el = document.createElement('span');
  el.className = className;
  for (const [k, v] of Object.entries(vars ?? {})) el.style.setProperty(k, v);
  return el;
}

/** 纯 CSS 变量渲染的缩略图（§7.1-1：无图片、无 <img>，颜色绑定该预设 token） */
function paintThumb(thumb: HTMLElement, skin: SkinJson): void {
  const base = skin.base;
  const bg = resolveColor(skin.surface.baseColor, base, SKIN_DEFAULTS.skinBgColor);
  const side = resolveColor(skin.surface.sidebarColor, base, bg);
  const elevated = resolveColor(skin.surface.elevatedColor, base, bg);
  const line = resolveColor(skin.surface.line, base, 'rgba(255,255,255,.08)');
  const accent = resolveColor(skin.accent.color, base, SKIN_DEFAULTS.skinAccent);
  thumb.style.setProperty('--p-base', bg);
  thumb.style.setProperty('--hm-base', bg);
  thumb.style.setProperty('--hm-base-sidebar', side);
  thumb.style.setProperty('--hm-base-elevated', elevated);
  thumb.style.setProperty('--hm-accent', accent);
  // 随皮肤变的两个量经变量传给 CSS：描边色、职业色条
  thumb.style.setProperty('--p-line', line);
  thumb.style.setProperty('--p-overlay', `rgb(${skin.overlay.surfaceRgb} / .92)`);
  thumb.style.setProperty('--p-klass', classColor('MAGE', skin.semantic.classScheme, base));
  thumb.replaceChildren(
    box('skin-thumb-sidebar'),
    box('skin-thumb-card'),
    box('skin-thumb-panel'),
    box('skin-thumb-klass'),
    box('skin-thumb-dot'),
  );
}

function cardShell(name: string, desc: string): { card: HTMLButtonElement; thumb: HTMLElement } {
  const card = document.createElement('button');
  card.type = 'button';
  // 用 <button> 拿键盘可达性；UA 按钮外观由 main.css 的 .skin-card 清掉
  card.className = 'skin-card';
  const thumb = document.createElement('span');
  thumb.className = 'thumb';
  const nameEl = document.createElement('span');
  nameEl.className = 'name';
  nameEl.textContent = name;
  const descEl = document.createElement('span');
  descEl.className = 'desc';
  descEl.textContent = desc;
  card.append(thumb, nameEl, descEl);
  return { card, thumb };
}

/** 预设 → 简单层键（画廊点一下就要真的换色，故连同 base / accent / 底图一起写） */
function presetPatch(id: PresetId): Partial<AppSettings> {
  const skin = presetSkin(id);
  const base = skin.base;
  const img = skin.surface.image;
  return {
    skinPreset: id,
    skinBase: base,
    skinAccent: resolveColor(skin.accent.color, base, SKIN_DEFAULTS.skinAccent),
    skinBgColor: resolveColor(skin.surface.baseColor, base, SKIN_DEFAULTS.skinBgColor),
    skinClassScheme: skin.semantic.classScheme,
    skinSemanticScheme: skin.semantic.semanticScheme,
    skinBgMode: img.src ? 'image' : 'color',
    skinBgImage: img.src,
    skinBgMask: img.mask,
    skinBgBlur: img.blur,
    skinBgFit: img.fit,
  };
}

/** 应用预设前先把当前 skin 存进「上一个」槽（§7.4 回滚入口） */
function applyPreset(id: string): void {
  const s = liveState()?.settings;
  if (!s || !isPresetId(id)) return;
  const patch = presetPatch(id);
  patch.prevSettingsSnapshot = snapshotOf(s, [...SKIN_KEYS], 'skin');
  void writeSettings(patch);
  applyLiveSkin({ ...s, ...patch } as AppSettings);
}

let userSkinPresets: UserSkinPreset[] = [];
let userSkinPresetsLoaded = false;

/**
 * 外观组的皮肤 IPC 一律经这里：宿主拒绝（IPC 抛错 / 阻塞体 panic）按失败回 null。
 * 此前预设选 / 改名 / 删 / 存、选图、导入导出都不接 catch，拒绝经 onAsync 落到全局
 * unhandledrejection，顶部弹「Unexpected error」致命横幅（IR-E-14）。
 */
async function skinCall<T>(run: () => Promise<T>): Promise<T | null> {
  try {
    return await run();
  } catch (err) {
    console.warn('[settings] skin ipc failed', err);
    return null;
  }
}

async function reloadUserSkinPresets(): Promise<boolean> {
  const list = ui.api.skinPresetList;
  // 测试宿主的假 api 没有这条通道时，保留内置预设而不是让整个设置页报错。
  if (typeof list !== 'function') return false;
  const res = await skinCall(() => list.call(ui.api));
  // 失败文案按动作各一句（IR-E-15：此前一律「设置保存失败」，而这里根本没在保存）
  if (!res || !res.ok) {
    notifyErr(t('skin.err.presetLoad'));
    return false;
  }
  userSkinPresets = res.presets;
  userSkinPresetsLoaded = true;
  const s = liveState()?.settings;
  if (s) renderPresetGallery(s);
  return true;
}

async function selectUserSkinPreset(id: string): Promise<void> {
  const res = await skinCall(() => ui.api.skinPresetSelect(id));
  if (!res || !res.ok) {
    notifyErr(t('skin.err.presetSelect'));
    return;
  }
  const s = liveState()?.settings;
  if (s) {
    applyLiveSkin({
      ...s,
      skinPreset: `custom:${id}`,
      skinAdvancedJson: res.json,
      skinBgImage: res.image,
      skinBgMode: res.image ? 'image' : 'color',
    } as AppSettings);
  }
  toastOk(tOr('toast.saved', 'Saved'));
}

async function renameUserSkin(preset: UserSkinPreset): Promise<void> {
  const name = await promptModal({
    title: tOr('skin.presetName', 'Preset name'),
    value: preset.name,
    maxLength: 64,
  });
  if (!name || name === preset.name) return;
  const res = await skinCall(() => ui.api.skinPresetRename({ id: preset.id, name }));
  if (!res || !res.ok) {
    notifyErr(t('skin.err.presetRename'));
    return;
  }
  await reloadUserSkinPresets();
}

async function removeUserSkin(preset: UserSkinPreset): Promise<void> {
  if (
    !(await confirmModal({
      title: tOr('skin.deletePreset', 'Delete preset'),
      body: preset.name,
      danger: true,
    }))
  )
    return;
  const res = await skinCall(() => ui.api.skinPresetDelete(preset.id));
  if (!res || !res.ok) {
    notifyErr(t('skin.err.presetDelete'));
    return;
  }
  await reloadUserSkinPresets();
  toastOk(tOr('toast.cleared', 'Cleared'));
}

function renderPresetGallery(s: AppSettings): void {
  const host = byId('skin-presets');
  if (!host) return;
  const custom = s.skinPreset.startsWith('custom:') ? s.skinPreset.slice('custom:'.length) : '';
  const userSig = userSkinPresets
    .map((item) => `${item.id}:${item.name}:${item.updatedAt}`)
    .join('|');
  // 快照本身要进签名（IR-E-02）：否则换了一次预设之后，槽位缩略图还画着更早那次的快照
  const sig = `${liveState()?.lang ?? ''}|${custom}|${userSig}|${userSkinPresetsLoaded ? 1 : 0}|${s.prevSettingsSnapshot}`;
  if (host.dataset.sig !== sig) {
    host.dataset.sig = sig;
    host.replaceChildren();

    // 首位「恢复上一个」槽（IR-E-02：只认 kind='skin' 的快照，模式 / 专家开关写的槽位在这里形同空）
    const restore = cardShell(tOr('skin.restorePrev', 'Restore previous'), '');
    restore.card.dataset.role = 'restore';
    const snap = readSnapshot(s, 'skin');
    paintThumb(
      restore.thumb,
      Object.keys(snap).length
        ? deriveSimple(skinInput({ ...s, ...snap } as AppSettings))
        : DEFAULT_SKIN,
    );
    restore.card.append(icon('i-undo'));
    restore.card.addEventListener('click', () => void restorePrev('skin'));
    host.append(restore.card);

    for (const id of PRESET_IDS) {
      const label = presetLabel(id);
      const { card, thumb } = cardShell(label.name, label.desc);
      card.dataset.preset = id;
      paintThumb(thumb, presetSkin(id));
      setTip(card, label.desc || label.name);
      card.addEventListener('click', () => applyPreset(id));
      host.append(card);
    }

    for (const preset of userSkinPresets) {
      const wrap = document.createElement('span');
      wrap.className = 'skin-user-preset';
      const { card, thumb } = cardShell(preset.name, tOr('skin.userPreset', 'User preset'));
      card.dataset.preset = `custom:${preset.id}`;
      paintThumb(thumb, preset.id === custom ? effectiveSkin(s) : DEFAULT_SKIN);
      card.addEventListener('click', () => void selectUserSkinPreset(preset.id));
      const actions = document.createElement('span');
      actions.className = 'skin-user-actions';
      const rename = document.createElement('button');
      rename.type = 'button';
      rename.className = 'btn ghost';
      rename.textContent = tOr('skin.renamePreset', 'Rename');
      rename.addEventListener('click', () => void renameUserSkin(preset));
      const remove = document.createElement('button');
      remove.type = 'button';
      remove.className = 'btn ghost danger';
      remove.textContent = tOr('skin.deletePreset', 'Delete');
      remove.addEventListener('click', () => void removeUserSkin(preset));
      actions.append(rename, remove);
      wrap.append(card, actions);
      host.append(wrap);
    }
  }
  host.querySelectorAll<HTMLElement>('.skin-card').forEach((card) => {
    card.classList.toggle(
      'selected',
      !!card.dataset.preset && card.dataset.preset === s.skinPreset,
    );
  });
  const restoreBtn = host.querySelector<HTMLButtonElement>('.skin-card[data-role="restore"]');
  if (restoreBtn) restoreBtn.disabled = !hasSnapshot(s, 'skin');
  // IR2-E-33：选中项滚进画廊可视区——选了「象牙」（排在后面的唯一浅色预设）后，1280 宽看不到
  // 任何选中标记、1000 宽只露前 3 张。只在选中项变了时滚一次：每轮 render 都滚会跟用户手动横拖打架
  const selected = host.querySelector<HTMLElement>('.skin-card.selected');
  const selectedKey = selected?.dataset.preset ?? '';
  if (selected && selectedKey !== lastRevealedPreset && revealInScroller(host, selected)) {
    lastRevealedPreset = selectedKey;
  }
}

/** 上次滚进画廊可视区的预设（IR2-E-33） */
let lastRevealedPreset = '';

/**
 * 把横向滚动容器里的一项滚进可视区（只动容器自己的 scrollLeft，不牵动页面竖向滚动——
 * scrollIntoView 会把整页也拽过去）。容器没有布局（设置页没露出来）时返回 false，下一轮再试。
 */
function revealInScroller(host: HTMLElement, item: HTMLElement): boolean {
  const box = host.getBoundingClientRect();
  if (box.width <= 0) return false;
  const rect = item.getBoundingClientRect();
  if (rect.left < box.left) host.scrollLeft -= box.left - rect.left;
  else if (rect.right > box.right) host.scrollLeft += rect.right - box.right;
  return true;
}

/** `#skin-preview`：同一批 token 渲染的迷你主窗卡片 + 迷你悬浮面板（纯 div + 变量） */
function renderSkinPreview(): void {
  const host = byId('skin-preview');
  if (!host) return;
  const wrap = box('skin-prev-wrap');
  const card = box('skin-prev-card');
  card.append(
    box('skin-prev-title'),
    box('skin-prev-chip'),
    box('skin-prev-line skin-prev-line-1'),
    box('skin-prev-line skin-prev-line-2'),
    box('skin-prev-line skin-prev-line-3'),
  );
  const panel = box('skin-prev-panel');
  panel.append(
    box('skin-prev-panel-title'),
    box('skin-prev-row'),
    box('skin-prev-row'),
    box('skin-prev-row'),
    box('skin-prev-ok'),
  );
  wrap.append(card, panel);
  host.replaceChildren(wrap);
}

/** 外观组控件回显（缺节点即跳过） */
function syncAppearanceUi(s: AppSettings): void {
  renderPresetGallery(s);
  syncSeg(byId('set-skin-base'), s.skinBase);
  syncSeg(byId('set-skin-bg-mode'), s.skinBgMode);

  syncEffectiveBgColorUi(s);

  const thumb = byId('skin-bg-thumb');
  if (thumb) {
    const src = s.skinBgImage.replace(/["\\\n\r]/g, '');
    // 尺寸与描边在 main.css 的 .skin-bg-thumb；这里只喂「哪张图」这一个动态量
    thumb.classList.toggle('has-image', !!src);
    thumb.style.backgroundImage = skinImageCss(src);
  }
  const remove = byId<HTMLButtonElement>('btn-skin-bg-remove');
  if (remove && s.skinBgMode === 'image') remove.disabled = !s.skinBgImage;

  const blurV = byId('set-skin-bg-blur-v');
  if (blurV && document.activeElement !== byId('set-skin-bg-blur')) {
    blurV.textContent = `${Math.round(s.skinBgBlur)}px`;
  }

  // 只画六个预置色点；「恢复默认」是图标按钮（.color-reset，IR2-E-05），不再拿出厂色当底色
  document.querySelectorAll<HTMLElement>('.color-dot[data-color]').forEach((dot) => {
    const color = dot.dataset.color ?? '';
    dot.style.background = color;
    const on = color.toLowerCase() === s.skinAccent.toLowerCase();
    dot.setAttribute('aria-pressed', String(on));
  });

  const json = byId<HTMLTextAreaElement>('set-skin-json');
  if (json && document.activeElement !== json && !settingWrites.pending.has('skinAdvancedJson')) {
    json.value = s.skinAdvancedJson || '{}';
  }
}

/**
 * 「纯色」取色器回显**实际生效**的底色（IR-H-09）：出厂底色与基底明暗相反时 deriveSimple
 * 让位给基底（D2-01），页面已是浅底，控件却仍回显存盘的 #151517（黑）。让位时取色器与 hex
 * 改显示生效底色，hex 旁标注「跟随基底」；用户自己挑的底色（不让位）照旧回显存盘值。
 * 拖动取色器期间（控件持焦）不回写，免得把正在挑的颜色扳回去。
 */
function syncEffectiveBgColorUi(s: AppSettings): void {
  const skin = deriveSimple(skinInput(s));
  const effective = resolveColor(skin.surface.baseColor, skin.base, s.skinBgColor);
  const yielded =
    s.skinBgMode === 'color' && effective.toLowerCase() !== s.skinBgColor.toLowerCase();
  const input = byId<HTMLInputElement>('set-skin-bg-color');
  if (input && yielded && document.activeElement !== input) input.value = effective;
  const hex = byId('skin-bg-hex');
  if (hex) {
    hex.textContent = yielded ? fmt('skin.bgFollowsBase', { color: effective }) : s.skinBgColor;
  }
}

/* ---------- 高级层 JSON（§7.2 / §7.8：只在 validateSkin.ok 时落盘） ---------- */

function skinMsgEl(): HTMLElement | null {
  return byId('skin-msg');
}

function showSkinMsg(kind: 'ok' | 'warn' | 'err', text: string): void {
  const msg = skinMsgEl();
  if (!msg) return;
  msg.className = `form-msg ${kind}`;
  const name = kind === 'ok' ? 'i-ok-f' : kind === 'warn' ? 'i-warn-f' : 'i-err-f';
  msg.replaceChildren(icon(name), document.createTextNode(text));
}

function advancedText(): string {
  const ta = byId<HTMLTextAreaElement>('set-skin-json');
  return ta ? ta.value : (liveState()?.settings.skinAdvancedJson ?? '{}');
}

/**
 * 校验高级层文本；`save=true` 时只有 ok 才落盘（§7.8「应用失败不落盘」）。
 * @returns 是否通过校验
 */
function validateAdvanced(save: boolean): boolean {
  const s = liveState()?.settings;
  if (!s) return false;
  const text = advancedText();
  const res = validateSkin(text, deriveSimple(skinInput(s)));
  if (!res.ok) {
    const first = res.errors[0];
    showSkinMsg('err', first ? skinIssueText(first) : tOr('settings.saveFailed', 'Invalid'));
    renderSkinNotes([], res.errors);
    return false;
  }
  if (res.warnings.length) {
    showSkinMsg('warn', fmtPlural('skin.msg.warn', res.warnings.length));
  } else {
    // 带计数的键走复数（IR-H2-10：英文「Valid · 1 tokens overridden」）
    showSkinMsg('ok', fmtPlural('skin.msg.ok', Object.keys(res.tokens).length));
  }
  renderSkinNotes(res.warnings, []);
  if (save) {
    writeSetting('skinAdvancedJson', text);
    applyLiveSkin({ ...s, skinAdvancedJson: text } as AppSettings);
  }
  return true;
}

/** 当前生效的完整 skin（简单层 + 通过校验的高级层），用于导出与另存 */
function effectiveSkin(s: AppSettings): SkinJson {
  const simple = deriveSimple(skinInput(s));
  const advanced = validateSkin(s.skinAdvancedJson || '{}', simple);
  return advanced.ok ? advanced.skin : simple;
}

/** 新增命名预设；当前正选中用户槽时覆盖该槽，否则创建新槽。 */
async function saveCurrentAsPreset(): Promise<void> {
  const s = liveState()?.settings;
  if (!s) return;
  const skin = effectiveSkin(s);
  const selectedId = s.skinPreset.startsWith('custom:')
    ? s.skinPreset.slice('custom:'.length)
    : undefined;
  const selected = userSkinPresets.find((item) => item.id === selectedId);
  const suggested = selected?.name ?? skin.name ?? tOr('skin.userPreset', 'User preset');
  const name = await promptModal({
    title: tOr('skin.presetName', 'Preset name'),
    value: suggested,
    maxLength: 64,
  });
  if (!name) return;
  const json = JSON.stringify(skin, null, 2);
  const check = validateSkin(json, skin);
  if (!check.ok) {
    const first = check.errors[0];
    notifyErr(first ? skinIssueText(first) : tOr('settings.saveFailed', 'Failed to save setting'));
    return;
  }
  const res = await skinCall(() =>
    ui.api.skinPresetSave({
      ...(selected ? { id: selected.id } : {}),
      name,
      json,
      image: s.skinBgImage,
    }),
  );
  if (!res || !res.ok) {
    notifyErr(t('skin.err.presetSave'));
    return;
  }
  await reloadUserSkinPresets();
  await selectUserSkinPreset(res.preset.id);
}

/** 「全部重置外观」：12 个 skin* 键回默认（破坏性 → modal 二次确认，§4.3） */
async function resetAppearance(): Promise<void> {
  if (
    !(await confirmModal({
      title: tOr('skin.resetAll', 'Reset appearance'),
      // IR-E-01：不再借用「此操作不可撤销」——重置前写了快照，画廊「恢复上一个」能撤回
      body: tOr(
        'modal.resetAppearance.body',
        'Appearance goes back to defaults. You can undo it from the gallery below.',
      ),
      confirmLabel: tOr('modal.resetAppearance.confirm', 'Reset'),
      danger: true,
    }))
  ) {
    return;
  }
  const s = liveState()?.settings;
  const patch: Partial<AppSettings> = { ...SKIN_DEFAULTS };
  if (s) patch.prevSettingsSnapshot = snapshotOf(s, [...SKIN_KEYS], 'skin');
  void writeSettings(patch);
  clearSkin();
  lastSkinSig = '';
  if (s) applyLiveSkin({ ...s, ...patch } as AppSettings);
  toastOk(tOr('toast.saved', 'Saved'));
}

/** 底图选择失败原因 → 已有文案；没有对应键就退回 `toast.imageFailed` */
function skinImageErrText(reason: string): string {
  return tOr(`skin.${reason}`, tOr('toast.imageFailed', 'Image failed'));
}

function bindAppearanceEvents(): void {
  bindSkinSeg('set-skin-base', 'skinBase');
  bindSkinSeg('set-skin-bg-mode', 'skinBgMode');
  bindSkinLivePreview();
  bindColorDots();
  if (!userSkinPresetsLoaded) void reloadUserSkinPresets();

  onAsync(byId('btn-skin-bg-pick'), 'click', async () => {
    const btn = byId<HTMLButtonElement>('btn-skin-bg-pick');
    const res = await withButtonLoading(btn, () => skinCall(() => ui.api.skinPickImage()));
    if (!res) {
      notifyErr(skinImageErrText('imageFailed'), btn);
      return;
    }
    if (!res.ok) {
      if (res.error !== 'cancel') notifyErr(skinImageErrText(res.error), btn);
      return;
    }
    const s = liveState()?.settings;
    if (s) applyLiveSkin({ ...s, skinBgImage: res.url, skinBgMode: 'image' } as AppSettings);
    toastOk(tOr('toast.saved', 'Saved'));
  });

  onAsync(byId('btn-skin-bg-remove'), 'click', async () => {
    const btn = byId<HTMLButtonElement>('btn-skin-bg-remove');
    const res = await withButtonLoading(btn, () => skinCall(() => ui.api.skinRemoveImage()));
    if (!res || !res.ok) {
      notifyErr(skinImageErrText(res?.error ?? 'imageFailed'), btn);
      return;
    }
    const s = liveState()?.settings;
    if (s) applyLiveSkin({ ...s, skinBgImage: '', skinBgMode: 'color' } as AppSettings);
    toastOk(tOr('toast.cleared', 'Cleared'));
  });

  const json = byId<HTMLTextAreaElement>('set-skin-json');
  if (json && !json.dataset.bound) {
    json.dataset.bound = '1';
    // 失焦校验，通过才落盘（§7.2 编辑器约定）
    json.addEventListener('blur', () => void validateAdvanced(true));
  }

  byId('btn-skin-validate')?.addEventListener('click', () => void validateAdvanced(false));

  byId('btn-skin-format')?.addEventListener('click', () => {
    const ta = byId<HTMLTextAreaElement>('set-skin-json');
    if (!ta) return;
    try {
      ta.value = JSON.stringify(JSON.parse(ta.value.trim() || '{}'), null, 2);
      validateAdvanced(false);
    } catch (err) {
      showSkinMsg(
        'err',
        skinIssueText({ code: 'jsonParse', params: { why: (err as Error).message } }),
      );
    }
  });

  onAsync(byId('btn-skin-import'), 'click', async () => {
    const btn = byId<HTMLButtonElement>('btn-skin-import');
    const res = await withButtonLoading(btn, () => skinCall(() => ui.api.skinImport()));
    if (!res || !res.ok) {
      // 宿主给了原因码：`baddata` 是文件形状不对（扩展名 / 超长 / 不是 JSON / 顶层不是对象），其余是读文件失败
      const code = res && !res.ok ? res.error : '';
      if (code !== 'cancel') {
        notifyErr(t(code === 'baddata' ? 'skin.err.importBadData' : 'skin.err.import'), btn);
      }
      return;
    }
    const ta = byId<HTMLTextAreaElement>('set-skin-json');
    if (ta) ta.value = res.json;
    // R10-X1：宿主皮肤闸不收（`issues` 非空）时原文照样回来——照修前（6fd4357b）填进编辑框、逐条列原因、不落盘、
    // 不弹「已导入」。原因行仍由本地校验给（与修前逐条相同：按当前简单层的基底校验）；两侧引擎漂移到「本地放行、
    // 宿主不收」时以宿主为准、列宿主给的原因（落盘了也会被宿主闸摘掉）
    const hostIssues = res.issues ?? [];
    if (hostIssues.length) {
      if (validateAdvanced(false)) {
        showSkinMsg('err', skinIssueText(hostIssues[0]!));
        renderSkinNotes([], hostIssues);
      }
      return;
    }
    if (validateAdvanced(true)) toastOk(tOr('toast.imported', 'Imported'));
  });

  onAsync(byId('btn-skin-export'), 'click', async () => {
    const s = liveState()?.settings;
    if (!s) return;
    const btn = byId<HTMLButtonElement>('btn-skin-export');
    const skin = effectiveSkin(s);
    const res = await withButtonLoading(btn, () =>
      skinCall(() =>
        ui.api.skinExport({
          name: skin.name || s.skinPreset,
          json: JSON.stringify(skin, null, 2),
        }),
      ),
    );
    if (res && res.ok) toastOk(tOr('toast.exported', 'Exported'));
    else if (!res || res.error !== 'cancel') notifyErr(t('skin.err.export'), btn);
  });

  byId('btn-skin-generate')?.addEventListener('click', () => {
    const s = liveState()?.settings;
    const ta = byId<HTMLTextAreaElement>('set-skin-json');
    if (!s || !ta) return;
    ta.value = JSON.stringify(deriveSimple(skinInput(s)), null, 2);
    validateAdvanced(true);
  });

  byId('btn-skin-clear')?.addEventListener('click', () => {
    const ta = byId<HTMLTextAreaElement>('set-skin-json');
    if (ta) ta.value = '{}';
    validateAdvanced(true);
  });

  onAsync(byId('btn-skin-reset-all'), 'click', () => resetAppearance());
  onAsync(byId('btn-skin-save-preset'), 'click', () => saveCurrentAsPreset());
}

/** 外观组的两个 `.seg`：写枚举键 + 同步 aria-checked + 即时换肤 */
function bindSkinSeg(id: string, key: 'skinBase' | 'skinBgMode'): void {
  const seg = byId(id);
  labelSeg(seg);
  bindSeg(seg, {
    select: (value) => {
      syncSeg(seg, value);
      const s = liveState()?.settings;
      // 切基底时背景色与新基底明暗相反就一并换掉（D2-01：普通模式只露这一个外观控件，
      // 只写 skinBase 时出厂深色底不动，侧栏浅底浅字 1.05:1）
      const patch: Partial<AppSettings> =
        key === 'skinBase' && s
          ? (baseSwitchPatch(
              skinInput(s),
              value as AppSettings['skinBase'],
              prefersLightScheme(),
            ) as Partial<AppSettings>)
          : ({ [key]: value } as Partial<AppSettings>);
      if (Object.keys(patch).length > 1) void writeSettings(patch);
      else writeSetting(key, value);
      if (patch.skinBgColor) syncBgColorUi(patch.skinBgColor);
      if (s) applyLiveSkin({ ...s, ...patch } as AppSettings);
    },
  });
}

/** 背景色取色器与旁边 hex 文本的回显（程序改写 skinBgColor 时用） */
function syncBgColorUi(color: string): void {
  const input = byId<HTMLInputElement>('set-skin-bg-color');
  if (input) input.value = color;
  const hex = byId('skin-bg-hex');
  if (hex) hex.textContent = color;
}

/** 所有 skin* 控件：拖动 / 取色期间就即时换肤（落盘仍由声明式绑定负责） */
function bindSkinLivePreview(): void {
  document.querySelectorAll<HTMLElement>('[data-setting]').forEach((el) => {
    const key = el.dataset.setting ?? '';
    if (!key.startsWith('skin') || key === 'skinAdvancedJson' || el.dataset.skinLive) return;
    if (!(el instanceof HTMLInputElement) && !(el instanceof HTMLSelectElement)) return;
    el.dataset.skinLive = '1';
    const preview = (): void => {
      const s = liveState()?.settings;
      if (!s) return;
      const raw =
        el instanceof HTMLInputElement && el.type === 'range' ? parseFloat(el.value) : el.value;
      if (key === 'skinBgColor') {
        const hex = byId('skin-bg-hex');
        if (hex) hex.textContent = String(raw);
      }
      if (key === 'skinBgBlur') {
        const blurV = byId('set-skin-bg-blur-v');
        if (blurV) blurV.textContent = `${Math.round(Number(raw))}px`;
      }
      applyLiveSkin({ ...s, [key]: raw } as AppSettings);
    };
    el.addEventListener('input', preview);
    el.addEventListener('change', preview);
    // render 循环不再拿旧设置盖掉预览（IR-E-18，见 skin.applySkinIfChanged）；那么预览没落盘就离开
    // 控件（取色框按了取消）时由这里扳回已存的皮肤。写回在途（已 change）时不动，等 state 回流。
    el.addEventListener('blur', () => {
      const s = liveState()?.settings;
      if (s && !settingWrites.pending.has(key)) applyLiveSkin(s);
    });
  });
}

/** 六个预置色点 + 单项「恢复默认」图标按钮（背景色行的那颗写 skinBgColor） */
function bindColorDots(): void {
  document
    .querySelectorAll<HTMLElement>('.color-dot[data-color], .color-reset[data-color]')
    .forEach((dot) => {
      if (dot.dataset.bound) return;
      dot.dataset.bound = '1';
      const row = dot.closest('.setting-row, .row');
      const key = row?.querySelector('#set-skin-bg-color') ? 'skinBgColor' : 'skinAccent';
      dot.addEventListener('click', () => {
        const s = liveState()?.settings;
        let color = dot.dataset.color ?? '';
        // 背景色的「恢复默认」取当前预设在当前基底下的底色：浅色基底下复位成出厂深色没有意义（D2-01）
        if (key === 'skinBgColor' && dot.classList.contains('color-reset') && s)
          color = presetBgColor(s.skinPreset, resolveSkinBase(s.skinBase, prefersLightScheme()));
        if (!color) return;
        writeSetting(key, color);
        if (key === 'skinBgColor') syncBgColorUi(color);
        else {
          const input = byId<HTMLInputElement>('set-skin-accent');
          if (input) input.value = color;
        }
        if (s) applyLiveSkin({ ...s, [key]: color } as AppSettings);
      });
    });
}

/* ═══════════════════ 依赖子项（第 3 档：补 disabled 阻断键盘） ═══════════════════ */

const DEP_RULES: { cls: string; on: (s: AppSettings) => boolean }[] = [
  { cls: 'dep-overlay', on: (s) => s.overlayEnabled },
  { cls: 'dep-obs', on: (s) => s.obsEnabled },
  { cls: 'dep-twitch', on: (s) => s.twitchEnabled },
  { cls: 'dep-http', on: (s) => s.httpOverlayEnabled },
  { cls: 'dep-turn-sound', on: (s) => s.turnSound },
  { cls: 'dep-cloud', on: (s) => s.cloudStatsEnabled },
  // 「关闭窗口时最小化到托盘」只在托盘常驻时才有意义（r15 U3）
  { cls: 'dep-tray-resident', on: (s) => s.trayResident },
  // 「启动时最小化到托盘」只在关窗最小化到托盘时才有意义
  { cls: 'dep-tray', on: (s) => s.minimizeToTray },
  { cls: 'dep-streamer', on: (s) => s.streamerMode },
  // 代理地址只在「出网代理 = 手动指定」时生效（宿主只在 manual 时读它，IR2-G-17）
  { cls: 'dep-proxy-manual', on: (s) => s.proxyMode === 'manual' },
  // 背景两组没有 :has 规则，`.off` 由这里挂（CSS 只提供 `.dep.off`）
  { cls: 'dep-skin-color', on: (s) => s.skinBgMode === 'color' },
  { cls: 'dep-skin-image', on: (s) => s.skinBgMode === 'image' },
];

/**
 * 依赖联动：一行挂多个依赖类（如回合音量 `dep dep-turn-sound dep-overlay`）时取 AND——
 * 此前按 DEP_RULES 顺序逐条写，后写覆盖前写（IR-G1c-08）：悬浮层关着、回合提示音开着时
 * 回合音量被 dep-turn-sound 那条重新启用，键盘仍可改。依赖行套依赖行时内层还要叠外层的结论，
 * 所以按文档顺序（外层在前）落 DOM，内层最后写、且已把祖先算进去。
 */
function syncDepDisabled(s: AppSettings): void {
  const own = new Map<HTMLElement, boolean>();
  for (const rule of DEP_RULES) {
    const on = rule.on(s);
    document.querySelectorAll<HTMLElement>(`.${rule.cls}`).forEach((row) => {
      own.set(row, (own.get(row) ?? true) && on);
    });
  }
  const rows = [...own.keys()].sort((a, b) =>
    a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1,
  );
  for (const row of rows) {
    let on = own.get(row) ?? true;
    for (let p = row.parentElement; p && on; p = p.parentElement) {
      if (own.get(p) === false) on = false;
    }
    row.classList.toggle('off', !on);
    row.querySelectorAll<HTMLElement>('input, select, textarea, button').forEach((ctl) => {
      // 「更多说明 ⓘ」（IR2-G-20）不是这一行的控件，是「启用前须知」的出口（Twitch 令牌怎么取、OBS wss 说明）：
      // 总开关关着时恰恰最需要读它，不跟着置灰（NEW-ui-css-01；CSS 同步给它恢复指针事件）
      if (ctl.classList.contains('hnt-more')) return;
      if (
        ctl instanceof HTMLInputElement ||
        ctl instanceof HTMLSelectElement ||
        ctl instanceof HTMLTextAreaElement ||
        ctl instanceof HTMLButtonElement
      ) {
        ctl.disabled = !on;
      }
    });
  }
}

/* ═══════════════════ 热键捕获框（§5.7） ═══════════════════ */

let hotkeyCapturing = false;

/**
 * `KeyboardEvent.code` → 加速键主键名（IR2-C-02）。产出必须是 Rust `global-hotkey 0.8` 认的写法：
 * 它不认 Electron 的 `Return`，回车只能写 `Enter`（旧写法让含回车的热键永远注册失败，还被误报成
 * 「可能被其它程序占用」）。全部产出由 `src/test/hotkeyCapture.test.ts` 对拍 Rust
 * `hotkeys::tests::CAPTURE_MAIN_KEYS`（那张表逐项断言可解析）。
 */
export function mainKeyOf(e: Pick<KeyboardEvent, 'code'>): string {
  const code = e.code;
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit\d$/.test(code)) return code.slice(5);
  if (/^Numpad\d$/.test(code)) return `num${code.slice(6)}`;
  if (/^F\d{1,2}$/.test(code)) return code;
  return HOTKEY_NAMED_KEYS[code] ?? '';
}

/** 具名键的 `code` → 主键名（字母 / 数字 / 小键盘数字 / F 键之外的全部可捕获键）。 */
export const HOTKEY_NAMED_KEYS: Readonly<Record<string, string>> = {
  Space: 'Space',
  Enter: 'Enter',
  Tab: 'Tab',
  Backquote: '`',
  Minus: '-',
  Equal: '=',
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Semicolon: ';',
  Quote: "'",
  Comma: ',',
  Period: '.',
  Slash: '/',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  Insert: 'Insert',
};

/** KeyboardEvent → accelerator 字符串（Tauri global-shortcut 同一写法）；纯修饰键或裸字母（F 键除外）返回空串 */
export function accelFromEvent(
  e: Pick<KeyboardEvent, 'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey' | 'code'>,
): string {
  const mods: string[] = [];
  if (e.ctrlKey) mods.push('Ctrl');
  if (e.altKey) mods.push('Alt');
  if (e.shiftKey) mods.push('Shift');
  if (e.metaKey) mods.push('Super');
  const key = mainKeyOf(e);
  if (!key) return '';
  if (!mods.length && !/^F\d{1,2}$/.test(key)) return '';
  return [...mods, key].join('+');
}

/**
 * 热键捕获（O5：从一条整层热键扩到一组）。
 * 绑定面由 `[data-hotkey-capture]` 决定，写回的键取自同一元素的 `data-setting`，
 * 清除按钮用 `data-hotkey-clear="<input id>"` 关联——新增一行热键只改 HTML。
 */
function bindHotkeyCapture(): void {
  document
    .querySelectorAll<HTMLInputElement>('[data-hotkey-capture]')
    .forEach((el) => bindOneHotkeyInput(el));
  document.querySelectorAll<HTMLElement>('[data-hotkey-clear]').forEach((btn) => {
    if (btn.dataset.bound) return;
    btn.dataset.bound = '1';
    btn.addEventListener('click', () => {
      const el = byId<HTMLInputElement>(btn.dataset.hotkeyClear ?? '');
      const key = el?.dataset.setting;
      if (!el || !key) return;
      // 与捕获框里的 Backspace 同一条确认路径：清掉唯一的键盘通道前先问一句
      void confirmHotkeyClear(el, key as keyof AppSettings);
    });
  });
}

function bindOneHotkeyInput(input: HTMLInputElement): void {
  const settingKey = input.dataset.setting as keyof AppSettings | undefined;
  if (settingKey && !input.dataset.bound) {
    input.dataset.bound = '1';
    const stop = (): void => {
      hotkeyCapturing = false;
      input.classList.remove('is-capturing');
      input.placeholder = input.dataset.phOrig ?? '';
    };
    const start = (): void => {
      if (hotkeyCapturing) return;
      hotkeyCapturing = true;
      if (input.dataset.phOrig == null) input.dataset.phOrig = input.placeholder;
      input.placeholder = tOr('settings.hotkeyCapture', 'Press a key combination…');
      input.classList.add('is-capturing');
    };
    input.addEventListener('focus', start);
    input.addEventListener('click', start);
    input.addEventListener('blur', stop);
    input.addEventListener('keydown', (e) => {
      if (!hotkeyCapturing) return;
      e.preventDefault();
      if (e.key === 'Escape') {
        stop();
        input.blur();
        return;
      }
      if (e.key === 'Backspace' || e.key === 'Delete') {
        stop();
        // 本来就没设置：没有什么可清的，不弹确认（IR2-E-37）
        if (!input.value.trim()) {
          input.blur();
          return;
        }
        void confirmHotkeyClear(input, settingKey);
        return;
      }
      const accel = accelFromEvent(e);
      if (!accel) return;
      // IR2-G-22：与本应用另一行重复时就地说「已被『X』使用」且不写入——此前照写，宿主后注册
      // 的那一行报「可能被其它程序占用」，用户去找别的程序
      const clash = hotkeyClashLabel(input, accel);
      if (clash !== null) {
        hotkeyDupErrors.set(settingKey, accel);
        syncHotkeyUi();
        stop();
        input.blur();
        return;
      }
      hotkeyDupErrors.delete(settingKey);
      input.value = accel;
      writeSetting(settingKey, accel);
      syncHotkeyUi();
      stop();
      input.blur();
    });
  }
}

/**
 * 本应用内的热键重复（IR2-G-22）：按设置键记下被拒的组合（不是提示文案）。每次同步热键行都按各行当前值
 * 重判——占用它的那一行改成别的组合或清空后，提示随之撤下（r8：此前只记文案，要等本行下次录制或清空才消失）；
 * 仍冲突时按当前标签 / 语言重写提示。本行录进不重复的组合或被清空时直接删掉。
 */
const hotkeyDupErrors = new Map<string, string>();

/** 本行被拒组合的提示文案：冲突已不存在时删掉记录、返回空串 */
function hotkeyDupText(input: HTMLInputElement, key: string): string {
  const rejected = hotkeyDupErrors.get(key);
  if (!rejected) return '';
  const clash = hotkeyClashLabel(input, rejected);
  if (clash === null) {
    hotkeyDupErrors.delete(key);
    return '';
  }
  return fmt('settings.hotkeyDuplicate', { accel: rejected, name: clash });
}

/** 规范化加速键：修饰键排序 + 不分大小写（`Ctrl+Alt+H` 与 `alt+ctrl+h` 是同一组合） */
function normAccel(accel: string): string {
  const parts = accel
    .split('+')
    .map((p) => p.trim().toLowerCase())
    .filter(Boolean);
  const key = parts.pop() ?? '';
  return [...parts.sort(), key].join('+');
}

/** 另一行热键已占用这个组合时返回那一行的标签（没有标签退回组合本身），否则 null */
function hotkeyClashLabel(self: HTMLInputElement, accel: string): string | null {
  const want = normAccel(accel);
  for (const other of document.querySelectorAll<HTMLInputElement>('[data-hotkey-capture]')) {
    if (other === self) continue;
    const value = other.value.trim();
    if (!value || normAccel(value) !== want) continue;
    const label = other.closest('.setting-row, .row')?.querySelector('.lbl')?.textContent?.trim();
    return label || value;
  }
  return null;
}

/**
 * 确认框里点名的动作（IR2-G-07）：此前 7 行热键共用一句「将无法用快捷键显示 / 隐藏悬浮层」，
 * 清「切换到下一套卡组」也这么说。整层开关那一行的标签是「切换悬浮层全局热键」——说的是热键本身
 *（E-37 起已不带「留空禁用」），读进确认框不成一句动作，单给一句动作名；
 * 其余行的标签本身就是动作（「锁定 / 解锁鼠标穿透」「显隐：对手面板」「切换到下一套卡组」）。
 */
const HOTKEY_ACTION_KEYS: Partial<Record<keyof AppSettings, string>> = {
  hotkeyToggleOverlay: 'modal.hotkeyClear.actionOverlay',
};

function hotkeyActionLabel(input: HTMLInputElement | null, settingKey: keyof AppSettings): string {
  const own = HOTKEY_ACTION_KEYS[settingKey];
  if (own) return t(own);
  const lbl = input?.closest('.setting-row')?.querySelector('.lbl')?.textContent?.trim();
  return lbl || t('modal.hotkeyClear.actionOverlay');
}

/**
 * 清空热键前先确认。
 * 捕获框里 Backspace / Delete 原本当场落盘，而这个框是聚焦即进入捕获态的——
 * 想改键的人按退格是常见动作，一按就把唯一的键盘通道删了，且没有撤销入口。
 */
async function confirmHotkeyClear(
  input: HTMLInputElement | null,
  settingKey: keyof AppSettings = 'hotkeyToggleOverlay',
): Promise<void> {
  // IR2-E-37：没设置的行没有什么可清，不弹「清空热键」确认，也不发补丁
  if (input && !input.value.trim()) return;
  const confirmed = await confirmModal({
    title: t('modal.hotkeyClear.title'),
    body: fmt('modal.hotkeyClear.bodyFor', { action: hotkeyActionLabel(input, settingKey) }),
    confirmLabel: tOr('modal.hotkeyClear.confirm', t('modal.confirm')),
    danger: true,
  });
  if (!confirmed) {
    input?.focus();
    return;
  }
  if (input) input.value = '';
  hotkeyDupErrors.delete(settingKey);
  writeSetting(settingKey, '');
  syncHotkeyUi();
}

/**
 * 注册失败（被别的程序占用 / 与本应用另一项重复，IR2-J-12）：失败的那一行挂 `.setting-error-msg` + `i-err-f`。
 * IR-E-08：按设置键挂到各自那一行——此前只挂在「显示 / 隐藏悬浮层」行，把「锁定」设成被占用的
 * 组合，变红的却是好好的 Alt+H，而真正失败的那一行（普通模式下还不可见）什么都不说。
 */
function syncHotkeyUi(): void {
  const failures = hotkeyFailuresOf(liveState()?.hs);
  document.querySelectorAll<HTMLInputElement>('[data-hotkey-capture]').forEach((input) => {
    const key = input.dataset.setting ?? '';
    const failed = failures.find((f) => f.key === key);
    const dup = hotkeyDupText(input, key);
    input.classList.toggle('is-invalid', !!failed || !!dup);
    // IR2-J-12：宿主判为本应用内重复的，点名先占用这个组合的那一行（不说「被其它程序占用」）
    setRowError(input, failed ? hotkeyRowErrorText(failed) : dup);
    // IR2-E-37：没设置的行「清除」不可点（此前照样可点，还弹「清空热键」确认）；
    // 依赖未开（悬浮层关着）时仍由 syncDepDisabled 的结论说了算
    const clear = document.querySelector<HTMLButtonElement>(
      `[data-hotkey-clear="${CSS.escape(input.id)}"]`,
    );
    if (clear) clear.disabled = !!input.closest('.dep.off') || !input.value.trim();
  });
}

/* ═══════════════════ 密钥显隐与已设置态（§5.7） ═══════════════════ */

const SECRET_FIELDS: { eye: string; input: string; has: (s: AppSettings) => boolean }[] = [
  { eye: 'btn-obs-password-eye', input: 'set-obs-password', has: (s) => !!s.obsPassword },
  { eye: 'btn-twitch-oauth-eye', input: 'set-twitch-oauth', has: (s) => !!s.twitchOauth },
];

function bindSecretEyes(): void {
  for (const field of SECRET_FIELDS) {
    const btn = byId(field.eye);
    const input = byId<HTMLInputElement>(field.input);
    if (!btn || !input || btn.dataset.bound) continue;
    btn.dataset.bound = '1';
    btn.addEventListener('click', () => {
      const show = input.type === 'password';
      input.type = show ? 'text' : 'password';
      btn.replaceChildren(icon(show ? 'i-eye-off' : 'i-eye'));
      btn.setAttribute('aria-pressed', String(show));
    });
  }
}

function syncSecretUi(s: AppSettings): void {
  for (const field of SECRET_FIELDS) {
    const input = byId<HTMLInputElement>(field.input);
    const host = input?.closest('.ctl') ?? input?.parentElement ?? null;
    if (!host) continue;
    const set = field.has(s);
    let tag = host.querySelector<HTMLElement>('.secret-set');
    if (!tag && set) {
      tag = document.createElement('span');
      tag.className = 'hnt secret-set';
      host.append(tag);
    }
    if (!tag) continue;
    tag.textContent = tOr('settings.secretSet', 'Set');
    tag.hidden = !set;
  }
}

/* ═══════════════════ 炉石安装目录校验（§5.7） ═══════════════════ */

/** 安装目录不被采用的原因码 → 文案（F2-05）；未知码按「不是炉石目录」说（状态页「重新选择」也用它） */
export function hsPathRejectText(code: string): string {
  const known = code === 'shape' || code === 'missing' || code === 'notHs';
  return t(`settings.hsPath.reject.${known ? code : 'notHs'}`);
}

/**
 * 形状不对（即时）优先；形状对、但主进程说设置里的这条路径没被采用（目录不存在 / 不是炉石），
 * 就把原因就地说出来（F2-05：此前自定义路径不合格时静默跳过，状态页只剩「未找到」）。
 * 主进程的原因只对应已保存的值：输入框里正在改的另一串不套用它。
 */
function showHsPathState(input: HTMLInputElement, value: string): void {
  const ok = hsPathShapeValid(value);
  input.classList.toggle('is-invalid', !ok);
  if (!ok) {
    setRowError(input, tOr('settings.hsPathInvalid', 'Invalid install path'));
    return;
  }
  const saved = liveState()?.settings.hsPath ?? '';
  const reject = liveState()?.hs.hsPathRejected;
  const applies = !!reject && value.trim() !== '' && value.trim() === saved.trim();
  input.classList.toggle('is-invalid', applies);
  setRowError(input, applies ? hsPathRejectText(reject) : '');
}

function bindHsPathValidation(): void {
  const input = byId<HTMLInputElement>('set-hspath');
  if (!input || input.dataset.boundPath) return;
  input.dataset.boundPath = '1';
  const check = (): void => showHsPathState(input, input.value);
  input.addEventListener('input', check);
  input.addEventListener('change', check);
  bindHsPathBrowse(input);
}

/** 「浏览…」：主进程弹目录选择并校验；不合格就地说原因，不写设置（F2-05） */
function bindHsPathBrowse(input: HTMLInputElement): void {
  const btn = byId<HTMLButtonElement>('btn-hspath-browse');
  if (!btn || btn.dataset.bound) return;
  btn.dataset.bound = '1';
  btn.addEventListener('click', (e) => {
    // 按钮在 <label> 行里：别让这次点击顺带把焦点 / 激活转给输入框
    e.preventDefault();
    void withButtonLoading(btn, async () => {
      try {
        const res = await ui.api.pickHsInstallDir();
        if (res.ok) {
          if (res.path) input.value = res.path;
          input.classList.remove('is-invalid');
          setRowError(input, '');
          toastOk(fmt('settings.hsPath.picked', { path: res.path ?? '' }));
          return;
        }
        if (res.error === 'cancel') return;
        if (res.error === 'shape' || res.error === 'missing' || res.error === 'notHs') {
          input.classList.add('is-invalid');
          setRowError(
            input,
            fmt('settings.hsPath.rejectWithPath', {
              reason: hsPathRejectText(res.error),
              path: res.path ?? '',
            }),
          );
          return;
        }
        toast('err', tOr('settings.saveFailed', 'Failed to save setting'));
      } catch {
        toast('err', tOr('settings.saveFailed', 'Failed to save setting'));
      }
    });
  });
}

function syncHsPathUi(s: AppSettings): void {
  const input = byId<HTMLInputElement>('set-hspath');
  if (!input || document.activeElement === input) return;
  showHsPathState(input, s.hsPath);
}

/* ═══════════════════ 手动代理地址校验（IR2-G-17） ═══════════════════ */

/**
 * 「手动指定」下地址非法（ftp:// / socks6:// / 空）时就地说出来：宿主在用时净化失败会静默退回
 * 「跟随系统」（`resolve_proxy_config`，宁可走系统代理也不掐断出网），此前保存点照样显示成功，
 * 用户以为代理生效了。只在 manual 下判：其余模式宿主根本不读这个地址。
 */
function showProxyUrlState(input: HTMLInputElement, value: string, mode: string): void {
  const bad = mode === 'manual' && !proxyUrlShapeValid(value);
  input.classList.toggle('is-invalid', bad);
  setRowError(
    input,
    !bad ? '' : value.trim() ? t('settings.proxyUrlInvalid') : t('settings.proxyUrlEmpty'),
  );
}

function bindProxyUrlValidation(): void {
  const input = byId<HTMLInputElement>('set-proxy-url');
  if (!input || input.dataset.boundProxy) return;
  input.dataset.boundProxy = '1';
  const check = (): void =>
    showProxyUrlState(input, input.value, liveState()?.settings.proxyMode ?? '');
  input.addEventListener('input', check);
  input.addEventListener('change', check);
}

function syncProxyUrlUi(s: AppSettings): void {
  const input = byId<HTMLInputElement>('set-proxy-url');
  if (!input || document.activeElement === input) return;
  showProxyUrlState(input, s.proxyUrl, s.proxyMode);
}

/* ═══════════════════ 引导小节：界面模式 / 重新显示 / 恢复上次 ═══════════════════ */

/**
 * 模式 → 设置补丁。口径单源在 shared/uiMode.ts，包装也只此一份（IR-E-22）：引导第 5 步
 * （app.ts）与设置页开关都调它。此前两处各包一层，一处叠计数器的待确认层、一处不叠——
 * 这里统一按 settingsCounters.counterModeValue（state ⊕ 待确认层）读。
 *
 * IR2-G-03（用户裁决 09-24：恢复一键开启）：切到专家仍一键打开持续物 / 入场顺序 / 发现助手 /
 * 计数器等全部模块、计数器 `auto` 抬成 `always`（用户手调的 `never` 保留）；切回普通回到
 * `uiModeShowPatch('normal')` 与全 `auto`。接受覆盖逐项设置——被改动键的旧值进「恢复上次设置」
 * 的 `mode` 快照（writeUiMode），开关说明（settings.uiModeHint）写明会一并改模块开关。
 */
export function uiModePatch(mode: UiMode): Partial<AppSettings> {
  const s = liveState()?.settings;
  return {
    uiMode: mode,
    ...uiModeShowPatch(mode),
    counterModes: uiModeCounterModes(mode, (id, side) => counterModeValue(s, id, side)),
  } as Partial<AppSettings>;
}

/** 设置页里每次切换都改写，且改写前先把被改动键刷新进 prevSettingsSnapshot（§5.7） */
function writeUiMode(mode: UiMode): void {
  const s = liveState()?.settings;
  if (!s) return;
  const patch = uiModePatch(mode);
  patch.prevSettingsSnapshot = snapshotOf(s, Object.keys(patch), 'mode');
  void writeSettings(patch);
  const next = { ...s, ...patch } as AppSettings;
  syncCounterModesUi(next);
  // 切模式立刻重排成对应形态，不等 IPC 往返；写失败时下一轮 renderSettings 会按真实 state 扳回来
  applyUiModeLayout(next);
}

function bindGuideEvents(): void {
  const modeBox = byId<HTMLInputElement>('set-ui-mode');
  if (modeBox && !modeBox.dataset.bound) {
    modeBox.dataset.bound = '1';
    modeBox.addEventListener('change', () => {
      writeUiMode(modeBox.checked ? 'expert' : 'normal');
    });
  }
  const reshow = byId('btn-onboard-reshow');
  if (reshow && !reshow.dataset.bound) {
    reshow.dataset.bound = '1';
    reshow.addEventListener('click', () => {
      void writeSettings({ onboardingDone: false, onboardingStep: 0 });
      toastOk(tOr('toast.saved', 'Saved'));
    });
  }
  const restore = byId('btn-restore-prev');
  if (restore && !restore.dataset.bound) {
    restore.dataset.bound = '1';
    restore.addEventListener('click', () => void restorePrev('mode'));
  }
}

function syncGuideUi(s: AppSettings): void {
  const modeBox = byId<HTMLInputElement>('set-ui-mode');
  if (modeBox) modeBox.checked = s.uiMode === 'expert';
  const restore = byId<HTMLButtonElement>('btn-restore-prev');
  if (restore) restore.disabled = !hasSnapshot(s, 'mode');
}

/* ═══════════════════ 普通模式：设置页平铺（§5.2） ═══════════════════ */

/**
 * 「显示内容」档位收编的 13 个 show* 开关 = SHOW_KEYS 去掉 showSession。
 * showSession 同时管状态页的今日会话摘要，不只是悬浮层信息量，档位不碰它
 *（与 uiModePatch 里「普通特意不动 showSession」同一理由）。
 */
const DETAIL_KEYS: readonly string[] = UI_MODE_SHOW_KEYS.filter((key) => key !== 'showSession');

type DetailLevel = 'lite' | 'standard';

/** 高档位关掉的模块：越靠前越「专家」，lite 在此基础上再关干净 */
const DETAIL_EXPERT_ONLY: readonly string[] = [
  'showEffects',
  'showPlayOrder',
  'showDiscover',
  'showCounters',
];

/**
 * 两档语义（累进；档位越高开的模块越多）：
 * · lite     我方卡组面板（含墓地）+ 战棋面板 + 对手手牌标记 —— 其余 show* 关。
 *            墓地不藏进专家档；战棋面板与对手手牌标记是对局事实类（ROADMAP U2 / U10），
 *            两档都显示（IR-E-17 拍板：此前简洁档把它们一并关掉，战棋玩家选「简洁」整块面板消失）；
 * · standard 再加对手面板 / 奥秘 / 回合计时 / 牌库推算，
 *            持续物、入场顺序、发现助手、机制计数器 关（与 uiModeShowPatch('normal') 同口径）。
 * 「显示内容」行的说明（settings.overlayDensityHint）逐项写出简洁档关掉的四项，改这里要同步改文案。
 *
 * **没有「全部」档**：普通模式下关键牌 / 奥秘候选 / 对手手牌推测 / 调度助手 / 抽牌概率
 * 由渲染层直接不进面板，开关再全开也不会回来——那种「全部」名不副实，比少一个选择更伤。
 * 要那套完整界面就是专家模式（settings.uiModeHint 已经这么写）。
 *
 * 档位不写 counterModes：每个计数器的我方/对手模式是用户逐个调的，
 * 档位只决定「显不显示计数器区块」，越权覆盖会把人家调好的表冲掉。
 */
const DETAIL_ON: Record<DetailLevel, readonly string[]> = {
  lite: ['showGrave', 'showBgPanel', 'showOppHandMarkers'],
  standard: DETAIL_KEYS.filter((key) => !DETAIL_EXPERT_ONLY.includes(key)),
};

const DETAIL_LABELS: Record<DetailLevel, string> = {
  lite: 'settings.overlayDensity.lite',
  standard: 'settings.overlayDensity.standard',
};

const DETAIL_LEVELS: readonly DetailLevel[] = ['lite', 'standard'];

function detailPatch(level: DetailLevel): Partial<AppSettings> {
  const on = new Set<string>(DETAIL_ON[level]);
  const patch: Record<string, unknown> = {};
  for (const key of DETAIL_KEYS) patch[key] = on.has(key);
  return patch as Partial<AppSettings>;
}

/** 当前落在哪一档；逐个改出来的组合两档都不命中时返回空串（seg 全不高亮，不假装命中） */
function detailLevelOf(s: AppSettings): DetailLevel | '' {
  for (const level of DETAIL_LEVELS) {
    const on = new Set<string>(DETAIL_ON[level]);
    if (DETAIL_KEYS.every((key) => Boolean(settingField(s, key)) === on.has(key))) return level;
  }
  return '';
}

const DETAIL_ROW_SEL = '#set-detail-level';
let detailRow: HTMLElement | null = null;

/**
 * 「显示内容」行由本文件动态生成（index.html 里没有这一档）。
 * 挂 `dep dep-overlay`：悬浮层关掉时跟其它悬浮层项一起变灰禁用（syncDepDisabled + 页级 :has 规则）。
 * 不挂 data-setting——它一次写 13 个键，不是单键控件；保存点因此留空，
 * 失败反馈走 writeSettings 的 toast。
 */
function ensureDetailRow(): HTMLElement | null {
  if (detailRow) return detailRow;
  const row = document.createElement('div');
  row.className = 'setting-row row dep dep-overlay';
  const lbl = document.createElement('span');
  lbl.className = 'lbl';
  lbl.dataset.i18n = 'settings.overlayDensity';
  lbl.textContent = t('settings.overlayDensity');
  // 两档是累进的（标准 = 简洁 + 对手面板 / 奥秘 / 回合计时 / 牌库推算），标题看不出来，补一行说明
  const hnt = document.createElement('span');
  hnt.className = 'hnt';
  hnt.dataset.i18n = 'settings.overlayDensityHint';
  hnt.textContent = t('settings.overlayDensityHint');
  const ctl = document.createElement('span');
  ctl.className = 'ctl';
  const seg = document.createElement('span');
  seg.className = 'seg';
  seg.id = DETAIL_ROW_SEL.slice(1);
  seg.setAttribute('role', 'radiogroup');
  for (const level of DETAIL_LEVELS) {
    const item = document.createElement('button');
    item.type = 'button';
    item.className = 'seg-item';
    item.setAttribute('role', 'radio');
    item.dataset.value = level;
    const text = document.createElement('span');
    text.dataset.i18n = DETAIL_LABELS[level];
    text.textContent = t(DETAIL_LABELS[level]);
    item.append(text);
    seg.append(item);
  }
  ctl.append(seg);
  const dot = document.createElement('span');
  dot.className = 'save-dot';
  row.append(lbl, hnt, ctl, dot);
  bindDetailSeg(seg);
  labelSeg(seg);
  detailRow = row;
  return row;
}

/** 点一格 = 一次 IPC 写 13 个 show* 键（口径同 bindSkinSeg：先本地高亮再落盘） */
function bindDetailSeg(seg: HTMLElement): void {
  bindSeg(seg, {
    select: (value) => {
      const level = DETAIL_LEVELS.find((lv) => lv === value);
      if (!level) return;
      syncSeg(seg, level);
      void writeSettings(detailPatch(level));
    },
  });
}

function syncDetailUi(s: AppSettings): void {
  syncSeg(byId(DETAIL_ROW_SEL.slice(1)), detailLevelOf(s));
}

const NORMAL_HOST_ID = 'settings-normal';

/* ───────── 普通模式下仍在生效的专家设置（IR2-D-13） ───────── */

/**
 * 只在专家模式露出、却在普通模式照常生效的高影响设置：键、出厂值（与 Rust `AppSettings::default()`
 * 一致，mainR7aDom.test.ts 对拍 ts-default-settings.json）、设置行锚点。
 * 模式开关不回收前 11 项（切回普通只把模块开关 show* 按普通口径改写，IR2-G-03），用户切回普通模式后
 * 游戏画面上没有面板（都在独立面板窗里）、对手名一直被遮，普通设置页却找不到开关——所以在平铺页上明说
 * 「有 N 项专家设置正在生效」，并给一个就地露出这些行的「查看」。末 4 项模块开关切普通时会被关掉，
 * 只在旧数据 / 模式写入失败等情形下偏离，留在表里兜底。
 */
const EXPERT_ACTIVE: readonly { key: keyof AppSettings; factory: boolean; anchor: string }[] = [
  { key: 'extraWindows', factory: false, anchor: 'set-extra-windows' },
  { key: 'overlayHideWhenUnfocused', factory: true, anchor: 'set-hide-unfocused' },
  { key: 'streamerMode', factory: false, anchor: 'set-streamer-mode' },
  { key: 'streamerMaskAlways', factory: false, anchor: 'set-streamer-mask-always' },
  { key: 'recordFriendlyMatches', factory: true, anchor: 'set-record-friendly' },
  { key: 'autoDetectDeck', factory: true, anchor: 'set-autodetect' },
  { key: 'clipboardWatch', factory: false, anchor: 'set-clipboard' },
  { key: 'turnSound', factory: false, anchor: 'set-turn-sound' },
  { key: 'obsEnabled', factory: false, anchor: 'set-obs-enabled' },
  { key: 'twitchEnabled', factory: false, anchor: 'set-twitch' },
  { key: 'httpOverlayEnabled', factory: false, anchor: 'set-http-overlay' },
  { key: 'showEffects', factory: false, anchor: 'set-show-effects' },
  { key: 'showPlayOrder', factory: false, anchor: 'set-show-playorder' },
  { key: 'showDiscover', factory: false, anchor: 'set-show-discover' },
  { key: 'showCounters', factory: false, anchor: 'set-show-counters' },
];

/** 偏离出厂值的专家专属键 → 各自设置行的锚点（按表序） */
export function expertActiveAnchors(s: AppSettings | undefined): string[] {
  if (!s) return [];
  return EXPERT_ACTIVE.filter(({ key, factory }) => Boolean(settingField(s, key)) !== factory).map(
    ({ anchor }) => anchor,
  );
}

const EXPERT_ACTIVE_ROW_SEL = '#set-expert-active';
let expertActiveRow: HTMLElement | null = null;
/** 本次排版所依据的「正在生效的专家设置」（applyUiModeLayout 开头按传入的 settings 算） */
let expertActiveNow: string[] = [];

function anchorLabel(anchor: string): string {
  const row = document.getElementById(anchor)?.closest<HTMLElement>('.setting-row');
  return (row?.querySelector('.lbl')?.textContent ?? '').trim() || anchor;
}

/** 就地露出这些行（普通模式深链逃生口，同 revealSettingAnchor），滚到第一行 */
function revealExpertActive(): void {
  let first: HTMLElement | null = null;
  for (const anchor of expertActiveNow) {
    if (revealSettingAnchor(anchor) && !first) first = document.getElementById(anchor);
  }
  first?.closest<HTMLElement>('.setting-row')?.scrollIntoView({ block: 'center' });
}

/** 普通模式专属的一行（index.html 里没有它，同「显示内容」）；不挂 data-setting，它不写任何键 */
function ensureExpertActiveRow(): HTMLElement {
  if (expertActiveRow) return expertActiveRow;
  const row = document.createElement('div');
  row.className = 'setting-row row';
  row.id = EXPERT_ACTIVE_ROW_SEL.slice(1);
  const lbl = document.createElement('span');
  lbl.className = 'lbl';
  lbl.dataset.i18n = 'settings.expertActive';
  lbl.textContent = t('settings.expertActive');
  const hnt = document.createElement('span');
  hnt.className = 'hnt';
  const ctl = document.createElement('span');
  ctl.className = 'ctl';
  const view = document.createElement('button');
  view.type = 'button';
  view.className = 'btn secondary';
  view.id = 'btn-expert-active-view';
  const viewText = document.createElement('span');
  viewText.dataset.i18n = 'settings.expertActive.view';
  viewText.textContent = t('settings.expertActive.view');
  view.append(viewText);
  view.addEventListener('click', revealExpertActive);
  ctl.append(view);
  const dot = document.createElement('span');
  dot.className = 'save-dot';
  row.append(lbl, hnt, ctl, dot);
  expertActiveRow = row;
  return row;
}

/** 说明写出条数与各行的名字（取设置行标签本身，切语言跟着 applyI18n 走的标签一起变） */
function syncExpertActiveUi(): void {
  const row = expertActiveRow;
  if (!row || !expertActiveNow.length) return;
  const hnt = row.querySelector<HTMLElement>('.hnt');
  if (hnt) {
    hnt.textContent = fmtPlural('settings.expertActive.hint', expertActiveNow.length, {
      names: expertActiveNow.map(anchorLabel).join(t('list.sep')),
    });
  }
}

/** 普通模式保留的平铺行，数组顺序即页面顺序；专家模式开关固定收尾（要求 3） */
const NORMAL_ROWS: readonly string[] = [
  '#set-lang', // 语言
  '#set-autolaunch', // 开机自启动
  '#set-tray-resident', // 常驻托盘图标
  '#set-tray', // 关闭窗口时最小化到托盘
  '#set-overlay', // 显示悬浮层
  '#set-clickthrough', // 锁定悬浮层：锁上之后普通模式也得能在这里解（F2-02）
  '#set-opacity', // 悬浮层不透明度
  '#set-scale', // 悬浮层大小
  DETAIL_ROW_SEL, // 显示内容（本文件生成）
  '#set-hotkey', // 显示 / 隐藏快捷键
  '#set-skin-base', // 外观（深色 / 浅色）
  '#set-cloud-stats', // 上传匿名统计（现有键是「联网拉取环境统计」）
  '#set-memory-reader', // 内存读取：D-19 放行进普通模式，与云统计并列（F2-07 / F2-19）
  '#set-updates', // 自动检查更新
  '#set-data-backup-row', // 数据与备份：备份 / 恢复 / 打开备份目录（IR2-G-05）
  EXPERT_ACTIVE_ROW_SEL, // 正在生效的专家设置（本文件生成；一项都没有时不出，IR2-D-13）
  '[data-ui-mode-row]', // 专家模式开关
];

/**
 * 普通模式下换标签的行：`skin.base`（「基底」）离开外观组就没了上下文，
 * 借组名「外观」；退出时按 data-expert-i18n 还原，换语言仍由 applyI18n 统一刷。
 */
const NORMAL_RELABEL: readonly { sel: string; key: string }[] = [
  { sel: '#set-skin-base', key: 'settings.group.appearance' },
];

/** 行 → 专家模式下的原位锚点（注释节点，选择器 / CSS / i18n 遍历都看不见它） */
const expertHome = new Map<HTMLElement, Comment>();
let normalLayoutOn = false;

function settingsCard(): HTMLElement | null {
  return document.querySelector<HTMLElement>('.card.settings');
}

/**
 * 作者样式里带 display 的节点（`.setting-row` / `.settings-nav` 都是 flex）
 * 光靠 hidden 属性盖不住——作者声明压过 UA 的 `[hidden]{display:none}`，
 * 必须同时挂 `.hidden`（`display:none !important`）。
 */
function setHidden(el: HTMLElement | null, hide: boolean): void {
  if (!el) return;
  el.hidden = hide;
  el.classList.toggle('hidden', hide);
}

/**
 * 这一行在当前构建的普通模式里该不该出现（IR2-G-15）：出厂构建没配置更新源，「启动时检查更新」
 * 永远灰着并挂「此功能暂不可用」——普通模式只有十几行，不该拿一行放死开关。专家模式保留这一行
 * 与说明（系统组原位）。
 */
function normalRowWanted(sel: string): boolean {
  if (sel === '#set-updates') return !!liveState()?.hs.updateSourceConfigured;
  return true;
}

function normalRow(sel: string): HTMLElement | null {
  if (sel === DETAIL_ROW_SEL) return ensureDetailRow();
  // 一项专家设置都没在生效时整行不出（不是藏：藏起来的行会被搜索过滤重新放出来）
  if (sel === EXPERT_ACTIVE_ROW_SEL) return expertActiveNow.length ? ensureExpertActiveRow() : null;
  return document.querySelector<HTMLElement>(sel)?.closest<HTMLElement>('.setting-row') ?? null;
}

function applyNormalLabels(on: boolean): void {
  for (const { sel, key } of NORMAL_RELABEL) {
    const lbl = normalRow(sel)?.querySelector<HTMLElement>('.lbl');
    if (!lbl) continue;
    if (on) {
      if (lbl.dataset.expertI18n == null) lbl.dataset.expertI18n = lbl.dataset.i18n ?? '';
      lbl.dataset.i18n = key;
    } else {
      if (lbl.dataset.expertI18n == null) continue;
      lbl.dataset.i18n = lbl.dataset.expertI18n;
      delete lbl.dataset.expertI18n;
    }
    if (lbl.dataset.i18n) lbl.textContent = t(lbl.dataset.i18n);
  }
}

/**
 * 平铺容器：12 行按 NORMAL_ROWS 顺序搬进来，折叠组与左侧分组导航整体退场。
 * @returns 是否真的动过 DOM（没动就别白跑一次过滤，也别把焦点从拖动中的滑杆上挪走）
 */
function enterNormalLayout(card: HTMLElement): boolean {
  let host = byId(NORMAL_HOST_ID);
  if (!host) {
    host = document.createElement('div');
    host.id = NORMAL_HOST_ID;
    card.prepend(host);
  }
  const want = NORMAL_ROWS.filter(normalRowWanted)
    .map((sel) => normalRow(sel))
    .filter(
      (row): row is HTMLElement => !!row, // 旧 HTML / 独立面板窗缺节点：跳过，不抛
    );
  const kids = [...host.children];
  const same = !host.hidden && kids.length === want.length && want.every((r, i) => kids[i] === r);
  if (same) return false;
  // 不再需要的行（如更新源的配置状态翻转）按锚点归位，别滞留在平铺容器里
  for (const kid of kids) {
    if (!(kid instanceof HTMLElement) || want.includes(kid)) continue;
    const anchor = expertHome.get(kid);
    if (!anchor?.isConnected) continue;
    anchor.replaceWith(kid);
    expertHome.delete(kid);
  }
  for (const row of want) {
    if (row.parentElement && row.parentElement !== host && !expertHome.has(row)) {
      const anchor = document.createComment('hm-expert-home');
      row.before(anchor);
      expertHome.set(row, anchor);
    }
    host.append(row);
  }
  // 专家设置全部回到出厂值：那一行从平铺里撤掉（它没有专家原位，直接摘下）
  if (expertActiveRow && !want.includes(expertActiveRow)) expertActiveRow.remove();
  applyNormalLabels(true);
  setHidden(host, false);
  // 深链临时露出的那一组不在这里收回（它由 clearRevealedSettingFolds 负责），
  // 否则排障路上随便一次设置写回就会把刚露出来的行又藏掉
  card
    .querySelectorAll<HTMLElement>('.settings-fold:not([data-hm-revealed])')
    .forEach((fold) => setHidden(fold, true));
  setHidden(document.querySelector<HTMLElement>('.settings-nav'), true);
  // 左列导航退场后整页占满栅格（两个类都是 tokens.css 现成的）
  card.classList.remove('col-8');
  card.classList.add('col-12');
  return true;
}

/** 专家模式：12 行按锚点归位，折叠组与导航回来；平铺容器留着但隐藏（下次切回直接复用） */
function exitNormalLayout(card: HTMLElement): boolean {
  if (!normalLayoutOn && !expertHome.size) return false;
  // 专家模式下折叠组本来就都露着，标记没有意义（留着会让下次切回普通漏藏一组）
  document.querySelectorAll<HTMLElement>('[data-hm-revealed]').forEach((el) => {
    delete el.dataset.hmRevealed;
  });
  applyNormalLabels(false);
  for (const [row, anchor] of expertHome) {
    if (anchor.isConnected) {
      anchor.replaceWith(row);
      continue;
    }
    // 锚点没了（理论上不会）：宁可把行挂回卡片末尾，也不能把一项设置弄丢
    console.warn('[settings] 普通模式行缺原位锚点，已挂回卡片末尾');
    card.append(row);
  }
  expertHome.clear();
  // 「正在生效的专家设置」只属于普通模式：专家模式下那些行本来就都露着
  expertActiveRow?.remove();
  setHidden(byId(NORMAL_HOST_ID), true);
  card.querySelectorAll<HTMLElement>('.settings-fold').forEach((fold) => setHidden(fold, false));
  setHidden(document.querySelector<HTMLElement>('.settings-nav'), false);
  card.classList.remove('col-12');
  card.classList.add('col-8');
  return true;
}

/* ───────── 普通模式下的深链逃生口 ───────── */

/**
 * 普通模式把 7 个折叠组整体 `display:none !important` 了，而深链只会 `details.open = true`、
 * 摘不掉 `.hidden` —— 状态页「未找到炉石目录 → 去设置」「存档损坏 → 打开备份」、竞技场页
 * 「内存读卡」这类**排障入口**会切到设置页然后什么也不发生。
 *
 * 这里给深链开一个临时逃生口：就地把目标祖先链上的 `.hidden` 摘掉并打标，下次进设置页
 * 时收回（activateTab 调 clearRevealedSettingFolds）。不改 uiMode、不落盘 ——
 * 排障路径不该先要求用户理解「模式」这个概念。
 */
export function revealSettingAnchor(anchorId: string): boolean {
  const el = document.getElementById(anchorId);
  if (!el) return false;
  // 只在设置页范围内摘 `.hidden`：那里的隐藏就是「普通模式整组收起」，正是要解决的；
  // 别的页上的 `.hidden` 各有各的理由（空态、依赖联动、告警行未触发），
  // 深链（`focus-main` 的 tab 不限于 settings）不该顺手把它们掀开。
  const inSettings = !!el.closest('#tab-settings');
  for (let p: HTMLElement | null = el; p; p = p.parentElement) {
    if (p instanceof HTMLDetailsElement) p.open = true;
    if (inSettings && p.classList.contains('hidden')) {
      p.dataset.hmRevealed = '1';
      setHidden(p, false);
    }
    if (p.id === 'tab-settings') break;
  }
  return true;
}

/** 收回上一次深链临时露出的节点；只有仍是普通形态时才需要真的再藏回去 */
export function clearRevealedSettingFolds(): void {
  document.querySelectorAll<HTMLElement>('[data-hm-revealed]').forEach((el) => {
    delete el.dataset.hmRevealed;
    if (normalLayoutOn) setHidden(el, true);
  });
}

/** 设置页形态跟着 uiMode 走；缺 `.card.settings`（旧 HTML / 独立面板窗）直接跳过 */
function applyUiModeLayout(s: AppSettings): void {
  const card = settingsCard();
  if (!card) return;
  const normal = s.uiMode !== 'expert'; // 缺值时按普通（跨文件契约）
  expertActiveNow = normal ? expertActiveAnchors(s) : [];
  // 搬 DOM 会让正在操作的控件失焦（键盘按空格切模式最明显）：搬完再还回去
  const focused = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const changed = normal ? enterNormalLayout(card) : exitNormalLayout(card);
  normalLayoutOn = normal;
  if (normal) {
    syncDetailUi(s);
    syncExpertActiveUi();
  }
  if (!changed) return;
  // 搬完行 / 显隐折叠组之后，搜索与「本版本新增」的过滤面变了，重跑一遍
  applySettingsFilter();
  if (focused?.isConnected && !focused.closest('.hidden') && document.activeElement !== focused) {
    focused.focus();
  }
}
