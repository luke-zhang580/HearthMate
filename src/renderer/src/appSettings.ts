/**
 * 主窗设置页。
 */
import { currentState as liveState } from './shared/context.js';
import { btnLabel, onAsync } from './shared/dom.js';
import { t, tOr, fmt } from './shared/i18n.js';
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

export interface AppSettingsHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  scheduleRender(): void;
  getHttpOverlayUrl(): string | null;
  setHttpOverlayUrl(url: string | null): void;
  clearHttpOverlayUrlKey(): void;
  maskedHttpOverlayUrl(url: string): string;
  syncCounterModesUi(s: AppSettings): void;
  replaceState(next: AppState): void;
}

let ui: AppSettingsHost;
let lastSettingsFp = '';
const settingWrites = createSettingWriteBook();
let settingsChromeReady = false;

export function initAppSettings(h: AppSettingsHost): void {
  ui = h;
}

function setIfIdle(el: HTMLInputElement | HTMLSelectElement, value: string): void {
  if (document.activeElement !== el) el.value = value;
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
  if (label) label.textContent = labelText;
}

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
        setRangeIfIdle(el, rangeLabelFor(el), String(value), `${Math.round(value * 100)}%`);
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

function flashSettingFailed(key: string): void {
  const msg = tOr('settings.saveFailed', 'Failed to save setting');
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
    writes: settingWriteFingerprint(settingWrites),
  });
  if (fp === lastSettingsFp) return;
  lastSettingsFp = fp;
  const s = liveState()!.settings;
  ensureSettingsChrome();
  applyDataSettingsFromState(s);
  syncSettingErrorUi();

  // 语言不是 AppSettings 的 data-setting 键，走专用 setLang
  setIfIdle(ui.$('#set-lang') as HTMLSelectElement, s.lang);
  ui.syncCounterModesUi(s);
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
  (ui.$('#btn-http-overlay-copy') as HTMLButtonElement).disabled = !ui.getHttpOverlayUrl();
  (ui.$('#btn-http-overlay-rotate') as HTMLButtonElement).disabled = !ui.getHttpOverlayUrl();
}

/** 设置页：语言、data-setting 驱动的声明式绑定、HTTP 浏览器源与复位按钮 */
/** 清除战绩的结果文案（M-01）：成功带备份路径，各失败原因各自成句，绝不静默 */
function clearMatchesResultText(res: {
  ok: boolean;
  cleared: number;
  backupPath?: string;
  backups?: string[];
  steps?: string[];
  detail?: string;
  error?: string;
}): string {
  if (res.ok) {
    return res.backupPath
      ? fmt('settings.clearMatches.ok', { n: String(res.cleared), path: res.backupPath })
      : fmt('settings.clearMatches.okNoBackup', { n: String(res.cleared) });
  }
  if (res.error === 'cancel') return t('settings.clearMatches.cancel');
  if (res.error === 'backup') return t('settings.clearMatches.backupFailed');
  const base = res.backupPath
    ? fmt('settings.clearMatches.writeFailed', { path: res.backupPath })
    : t('settings.clearMatches.err');
  if (!res.steps?.length && !res.backups?.length) return base;
  return `${base} ${fmt('settings.clearMatches.steps', {
    steps: (res.steps ?? []).join(', ') || '—',
    paths: (res.backups ?? []).join('; ') || res.backupPath || '—',
  })}`;
}

/** 点「清除全部战绩」：禁用按钮 → 等主进程确认框与清除结果 → 回写提示 */
async function runClearMatches(): Promise<void> {
  const btn = ui.$('#btn-clear-matches') as HTMLButtonElement;
  const msg = ui.$('#clear-matches-msg');
  btn.disabled = true;
  try {
    const res = await ui.api.clearMatches();
    msg.className = res.ok ? 'hint ok' : 'hint';
    msg.textContent = clearMatchesResultText(res);
  } catch (err) {
    console.warn('[settings] clear matches failed', err);
    msg.className = 'hint';
    msg.textContent = t('settings.clearMatches.err');
  } finally {
    btn.disabled = false;
  }
}

export function bindSettingsEvents(): void {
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
      flashElementText(btn, tOr('settings.httpOverlay.copied', 'Copied'));
    } catch {
      /* 剪贴板失败时不暴露 token 到 DOM，只改按钮文案 */
      flashElementText(btn, tOr('settings.httpOverlay.copyFailed', 'Copy failed'));
    }
  });
  onAsync(ui.$('#btn-http-overlay-rotate'), 'click', async () => {
    if (!ui.getHttpOverlayUrl() || !confirm(t('settings.httpOverlay.rotateConfirm'))) return;
    const button = ui.$('#btn-http-overlay-rotate') as HTMLButtonElement;
    button.disabled = true;
    try {
      const result = await ui.api.rotateHttpOverlayToken();
      if (result.ok) {
        ui.setHttpOverlayUrl(result.url ?? null);
        ui.clearHttpOverlayUrlKey();
        ui.scheduleRender();
      } else {
        flashElementText(button, tOr('settings.saveFailed', 'Failed to save setting'));
      }
    } catch {
      flashElementText(button, tOr('settings.saveFailed', 'Failed to save setting'));
    } finally {
      button.disabled = !ui.getHttpOverlayUrl();
    }
  });

  // 手动清除战绩（M-01）：二次确认在主进程弹原生对话框；结果文案含备份路径
  ui.$('#btn-clear-matches').addEventListener('click', () => void runClearMatches());

  ui.$('#btn-reset-overlay').addEventListener('click', () => {
    if (!confirm(t('settings.resetOverlayConfirm'))) return;
    const btn = ui.$('#btn-reset-overlay');
    void ui.api
      .setSetting({
        overlayPosDeck: { x: -1, y: -1 },
        overlayPosOpp: { x: -1, y: -1 },
        overlayPosBg: { x: -1, y: -1 },
        overlayPosArena: { x: -1, y: -1 },
        overlayPosHandMarks: { x: -1, y: -1 },
        overlayPosStreamerMask: { x: -1, y: -1 },
        overlayPosStreamerMaskBg: { x: -1, y: -1 },
        overlaySizeDeck: { w: 280, h: -1 },
        overlaySizeOpp: { w: 280, h: -1 },
      })
      .then((res) => {
        if (res && res.ok === false) {
          console.warn('[settings] reset overlay failed', res.error);
          flashElementText(btn, tOr('settings.saveFailed', 'Failed to save setting'));
        }
      })
      .catch((err: unknown) => {
        console.warn('[settings] reset overlay failed', err);
        flashElementText(btn, tOr('settings.saveFailed', 'Failed to save setting'));
      });
  });
}

/** data-setting 写回：键已过启动断言，值类型由主进程 settingsSchema 校验兜底 */
export function writeSetting(key: string, value: unknown): void {
  const seq = beginSettingWrite(settingWrites, key, value);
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
      if (outcome === 'fail') {
        console.warn('[settings] setSetting failed', key, res?.error);
        flashSettingFailed(key);
      }
      lastSettingsFp = '';
      ui.scheduleRender();
    })
    .catch((err: unknown) => {
      const outcome = finishSettingWrite(settingWrites, key, seq, false, 'write');
      if (outcome === 'stale') return;
      console.warn('[settings] setSetting failed', key, err);
      flashSettingFailed(key);
      lastSettingsFp = '';
      ui.scheduleRender();
    });
}

function ensureSettingsChrome(): void {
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
  const search = document.getElementById('settings-search') as HTMLInputElement | null;
  search?.addEventListener('input', () => filterSettings(search.value));
  settingsChromeReady = true;
}

function filterSettings(raw: string): void {
  const q = raw.trim().toLowerCase();
  document.querySelectorAll<HTMLDetailsElement>('.settings-fold').forEach((fold) => {
    let any = !q;
    fold
      .querySelectorAll<HTMLElement>('.row, .hint, .btn-row, .counter-modes-wrap')
      .forEach((el) => {
        const text = el.textContent?.toLowerCase() ?? '';
        const hide = !!q && !text.includes(q);
        el.hidden = hide;
        if (!hide) any = true;
      });
    fold.hidden = !!q && !any;
    if (q && any) fold.open = true;
  });
}

function syncSettingErrorUi(): void {
  document.querySelectorAll<HTMLElement>('[data-setting]').forEach((el) => {
    const key = el.dataset.setting ?? '';
    const err = key ? settingWrites.errors.get(key) : undefined;
    el.classList.toggle('setting-error', !!err);
    el.title = err ? tOr('settings.saveFailed', 'Failed to save setting') : '';
    const row = el.closest('.row');
    let hint = row?.querySelector<HTMLElement>('.setting-error-msg');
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
        el.addEventListener('change', () => writeSetting(key, el.value.trim()));
    }
  });
}

/** 滑条：input 只做本地预览（百分比标签，查找口径与 rangeLabelFor 单源，R-21），change/去抖后才持久化 */
export function bindRangeInput(el: HTMLInputElement, key: string): void {
  const label = rangeLabelFor(el);
  let timer: number | null = null;
  const commit = () => {
    timer = null;
    writeSetting(key, parseFloat(el.value));
  };
  el.addEventListener('input', () => {
    if (label) label.textContent = `${Math.round(parseFloat(el.value) * 100)}%`;
    if (timer != null) window.clearTimeout(timer);
    timer = window.setTimeout(commit, 200);
  });
  el.addEventListener('change', () => {
    if (timer != null) window.clearTimeout(timer);
    commit();
  });
}

/** 密钥输入（OBS 密码 / Twitch OAuth）：成功后回显掩码，失败保留原值并提示 */
export function bindSecretInput(input: HTMLInputElement, key: string): void {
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
    };
    void ui.api
      .setSetting({ streamerMode: true })
      .then((result) => {
        if (!result.ok) rollback();
      })
      .catch(rollback);
  });
}
