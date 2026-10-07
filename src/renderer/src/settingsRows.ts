/**
 * 设置页行生成器（docs/12 §3「CSS 与设置页的体量问题」）。
 *
 * index.html 里曾有 1049 行手写设置 HTML：59 个 `.setting-row`、57 个 `data-setting`，
 * 每加一个开关要照抄一段七层嵌套。形态信息现在集中在 `shared/settingsMeta.SETTING_ROWS`
 * （主进程与渲染层共用），这里只负责把它变成 DOM。
 *
 * 三条硬约束：
 * 1. **既有 id 与 class 一个都不改**：深链（revealSettingAnchor）、普通模式搬行（NORMAL_ROWS）、
 *    依赖灰显（`.dep-*`）、搜索过滤（settingUnits）、既有测试全按它们走。
 * 2. **只管自己那一份**：生成结果落进各组的 `[data-setting-rows]` 宿主里，宿主之外的手写行
 *    （别的工作包新增的）原样保留，顺序也不受影响。
 * 3. **可重入**：宿主已经有内容就直接返回，渲染循环里反复调用不会重建 DOM、不会丢焦点。
 */
import { svgIcon } from './shared/dom.js';
import { t } from './shared/i18n.js';
import {
  settingRowsOf,
  type SettingAside,
  type SettingControl,
  type SettingGroup,
  type SettingRowMeta,
} from '../../shared/settingsMeta.js';

/** 生成的行落在这个属性标记的宿主里；值是组名 */
export const ROWS_HOST_ATTR = 'data-setting-rows';

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  return node;
}

/** 带 data-i18n 的文本槽：applyI18n 切语言时会重写它，所以键必须留在 DOM 上 */
function i18nSpan(className: string, key: string): HTMLSpanElement {
  const span = el('span', className);
  span.dataset.i18n = key;
  span.textContent = t(key);
  return span;
}

/** 图标 + 文案的按钮（§2.4：文案进内层 span，图标是兄弟节点，否则会被 textContent 抹掉） */
function iconButton(
  id: string,
  iconName: string,
  labelKey: string,
  cls: string,
): HTMLButtonElement {
  const btn = el('button', cls);
  btn.type = 'button';
  btn.id = id;
  btn.append(svgIcon(iconName), i18nSpan('', labelKey));
  return btn;
}

function asideNode(a: SettingAside): HTMLElement {
  if (a.kind === 'sectionTitle') {
    const div = el('div', 'section-title');
    div.dataset.i18n = a.labelKey;
    div.textContent = t(a.labelKey);
    return div;
  }
  if (a.kind === 'note') {
    const p = el('p', `note ${a.tone}`);
    p.append(svgIcon(a.tone === 'warn' ? 'i-warn-f' : 'i-info-f'), i18nSpan('', a.labelKey));
    return p;
  }
  const p = el('p', 'hnt hint');
  p.dataset.i18n = a.labelKey;
  p.textContent = t(a.labelKey);
  return p;
}

/** `<input>` 公共部分：id + data-setting（值的读写由声明式绑定接管） */
function settingInput(meta: SettingRowMeta, type: string): HTMLInputElement {
  const input = el('input');
  input.type = type;
  input.id = meta.id;
  if (meta.key) input.dataset.setting = meta.key;
  return input;
}

/**
 * 把控件铺进 `.ctl`。
 * 直接往宿主里 append 而不是返回一个包装节点：原来的手写 HTML 里，取色器 / 底图 / 热键
 * 三种行的控件都是 `.ctl` 的**直接子节点**，多包一层会改掉 `.ctl` 的 flex 布局。
 */
function appendControl(meta: SettingRowMeta, ctl: SettingControl, host: HTMLElement): void {
  switch (ctl.kind) {
    case 'switch': {
      const wrap = el('span', 'switch');
      wrap.append(settingInput(meta, 'checkbox'), el('span', 'switch-knob'));
      host.append(wrap);
      return;
    }
    case 'range': {
      const wrap = el('span', 'range-wrap');
      const input = settingInput(meta, 'range');
      input.min = String(ctl.min);
      input.max = String(ctl.max);
      input.step = String(ctl.step);
      const val = el('em', 'val');
      val.id = `${meta.id}-v`;
      wrap.append(input, val);
      host.append(wrap);
      return;
    }
    case 'number': {
      const input = settingInput(meta, 'number');
      input.min = String(ctl.min);
      input.max = String(ctl.max);
      input.step = String(ctl.step);
      input.dataset.settingDefault = ctl.defaultValue;
      host.append(input);
      return;
    }
    case 'text': {
      const input = settingInput(meta, 'text');
      input.spellcheck = false;
      if (ctl.placeholder) input.placeholder = ctl.placeholder;
      if (ctl.autocompleteOff) input.autocomplete = 'off';
      host.append(input);
      if (ctl.browse) {
        host.append(iconButton(ctl.browse.id, 'i-folder', ctl.browse.labelKey, 'btn secondary'));
      }
      return;
    }
    case 'hotkey': {
      const input = settingInput(meta, 'text');
      input.spellcheck = false;
      // 只读：值只能由捕获逻辑写，手打进去的字符串不是合法 accelerator
      input.readOnly = true;
      // 空值行的占位说清「未设置 · 点击后按组合键」（IR2-E-37）；走 data-i18n-placeholder，换语言跟着变
      input.dataset.i18nPlaceholder = ctl.placeholderKey;
      input.placeholder = t(ctl.placeholderKey);
      // 捕获与清除的绑定面按属性选（appSettings.bindHotkeyCapture）：新增一行热键只加元数据
      input.dataset.hotkeyCapture = '';
      const clear = iconButton(ctl.clearId, 'i-close', ctl.clearLabelKey, 'btn ghost');
      clear.dataset.hotkeyClear = meta.id;
      host.append(input, clear);
      return;
    }
    case 'secret': {
      const wrap = el('span', 'input-wrap');
      const input = settingInput(meta, 'password');
      input.spellcheck = false;
      if (ctl.autocompleteOff) input.autocomplete = 'off';
      const eye = el('button', 'btn icon suffix');
      eye.type = 'button';
      eye.id = ctl.eyeId;
      eye.dataset.i18nAria = ctl.eyeAriaKey;
      eye.setAttribute('aria-label', t(ctl.eyeAriaKey));
      eye.append(svgIcon('i-eye'));
      wrap.append(input, eye);
      host.append(wrap);
      return;
    }
    case 'select': {
      const sel = el('select');
      sel.id = meta.id;
      if (meta.key) sel.dataset.setting = meta.key;
      for (const opt of ctl.options) {
        const o = el('option');
        o.value = opt.value;
        o.dataset.i18n = opt.labelKey;
        o.textContent = t(opt.labelKey);
        sel.append(o);
      }
      host.append(sel);
      return;
    }
    case 'lang': {
      // 语言不是 AppSettings 补丁键：不挂 data-setting，走专用 set-lang IPC；选项文案不翻译
      const sel = el('select');
      sel.id = meta.id;
      for (const opt of ctl.options) {
        const o = el('option');
        o.value = opt.value;
        o.textContent = opt.label;
        sel.append(o);
      }
      host.append(sel);
      return;
    }
    case 'seg': {
      const seg = el('span', 'seg');
      seg.id = meta.id;
      if (meta.key) seg.dataset.setting = meta.key;
      seg.setAttribute('role', 'radiogroup');
      for (const opt of ctl.options) {
        const item = el('button', 'seg-item');
        item.type = 'button';
        item.setAttribute('role', 'radio');
        item.dataset.value = opt.value;
        item.append(i18nSpan('', opt.labelKey));
        seg.append(item);
      }
      host.append(seg);
      return;
    }
    case 'color': {
      host.append(settingInput(meta, 'color'));
      if (ctl.hexId) {
        const hex = el('span', 'hex');
        hex.id = ctl.hexId;
        host.append(hex);
      }
      // 有预设色点时它们连同「恢复默认」一起进 `.color-dots`；没有色点的行，复位点直接挂 `.ctl`
      const dotHost = ctl.dots ? el('span', 'color-dots') : host;
      for (const dot of ctl.dots ?? []) {
        const b = el('button', 'color-dot');
        b.type = 'button';
        b.dataset.color = dot.color;
        b.dataset.i18nAria = dot.ariaKey;
        b.setAttribute('aria-label', t(dot.ariaKey));
        dotHost.append(b);
      }
      // 「恢复默认」是 24×24 的图标按钮（IR2-E-05）：此前是 8×8 无字圆点、底色就是出厂色本身——
      // 背景色的复位点在深色卡面上 ≈1.1:1 几乎看不见，没有 tooltip；浅色基底下画成黑点，点下去却复位成
      // 浅色预设底色（所见与所得相反）。现在只画复位图标，不再冒充色块；可见名与读屏名同一个键
      const reset = el('button', 'btn ghost icon sm color-reset');
      reset.type = 'button';
      reset.id = ctl.resetId;
      reset.dataset.color = ctl.resetColor;
      reset.dataset.i18nAria = ctl.resetAriaKey;
      reset.dataset.i18nTip = ctl.resetAriaKey;
      reset.setAttribute('aria-label', t(ctl.resetAriaKey));
      reset.setAttribute('data-tip', t(ctl.resetAriaKey));
      reset.append(svgIcon('i-reset'));
      dotHost.append(reset);
      if (dotHost !== host) host.append(dotHost);
      return;
    }
    case 'image': {
      const thumb = el('span', 'skin-bg-thumb');
      thumb.id = 'skin-bg-thumb';
      host.append(
        iconButton('btn-skin-bg-pick', 'i-image', 'skin.pick', 'btn secondary'),
        thumb,
        iconButton('btn-skin-bg-remove', 'i-trash', 'skin.remove', 'btn ghost'),
      );
      return;
    }
  }
}

/**
 * 把行标签与原生控件显式关联。分段控件由 `labelSeg` 同款处理，这里只管原生 input / select / textarea。
 *
 * - 行根是 `<label>`：写 `for` 指向控件 id（R9-X5）。隐式关联取的是 label 里**第一个**可标注元素，
 *   button 也算——「更多说明 ⓘ」排在 `.ctl` 打头、原生控件之前，曾把 7 行的 `label.control` 抢成 ⓘ：
 *   开关 / 输入框 / 下拉失去可访问名，点行文字切换的是 ⓘ 不是开关。显式 `for` 让关联不再取决于子节点顺序；
 *   没有 ⓘ 的行也一并写上，以后 `.ctl` 里再往控件前塞按钮也抢不走。
 * - 行根不是 `<label>`（外观组的取色 / 滑杆 / 下拉）：`.lbl` 与控件之间没有隐式关联，
 *   读屏只报「滑块 55」「组合框」（D1-06）：给 `.lbl` 一个 id，控件挂 `aria-labelledby`。
 */
function labelNativeControl(
  meta: SettingRowMeta,
  row: HTMLElement,
  lbl: HTMLElement,
  ctl: HTMLElement,
): void {
  const control = ctl.querySelector<HTMLElement>(`[id="${meta.id}"]`);
  if (!control || !/^(INPUT|SELECT|TEXTAREA)$/.test(control.tagName)) return;
  if (meta.tag === 'label') {
    row.setAttribute('for', meta.id);
    return;
  }
  if (control.hasAttribute('aria-label') || control.hasAttribute('aria-labelledby')) return;
  if (!lbl.id) lbl.id = `${meta.id}-lbl`;
  control.setAttribute('aria-labelledby', lbl.id);
}

/**
 * 「更多说明」ⓘ（IR2-G-20）：行内说明压到 ≤60 字，其余细节进这里——悬停出 tip，读屏读
 * aria-label（同一段全文）。不做进 `.hnt` 里：`.hnt` 带 data-i18n，切语言时 textContent 整体重写，
 * 子节点会被抹掉（domI18n 锁住「data-i18n 节点内无子元素」）。
 */
function hintMoreButton(key: string): HTMLButtonElement {
  const btn = el('button', 'btn ghost icon xs hnt-more');
  btn.type = 'button';
  btn.dataset.i18nTip = key;
  btn.dataset.i18nAria = key;
  btn.setAttribute('data-tip', t(key));
  btn.setAttribute('aria-label', t(key));
  btn.append(svgIcon('i-info'));
  // ⓘ 多半落在 `<label>` 行里：点它只为看说明，不得被 label 转发去切换开关 / 聚焦输入框（R9-X5）。
  // Chromium / WebKit 对 label 内的交互子元素本就不转发；这里再取消默认动作兜底，
  // 不做这层判断的实现（happy-dom 等）结果也一致。只 preventDefault、不拦冒泡：委托监听照常收到
  btn.addEventListener('click', (e) => e.preventDefault());
  return btn;
}

/** 生成一行（不含 before / after 的夹带节点） */
export function buildSettingRow(meta: SettingRowMeta): HTMLElement {
  const row = el(meta.tag, ['setting-row', 'row', meta.rowClass].filter(Boolean).join(' '));
  if (meta.newIn) row.dataset.newIn = meta.newIn;
  // 搜索别名按键存、匹配时按当前语言取（appSettings.unitText），切语言不必重建行（IR2-G-06）
  if (meta.keywordsKey) row.dataset.keywordsKey = meta.keywordsKey;
  // 控件自己不带 id 的行（底图那种只有按钮的），把 id 落到行根上——
  // 深链与「哪一行」的定位都按 meta.id 走，不能有一行是找不着的。
  if (meta.control.kind === 'image') row.id = meta.id;

  const lbl = el('span', 'lbl');
  if (meta.labelKey) {
    lbl.dataset.i18n = meta.labelKey;
    lbl.textContent = t(meta.labelKey);
  }
  // labelId 那一行的文案由 renderSettings 用 tOr 填（没有固定 key）
  if (meta.labelId) lbl.id = meta.labelId;
  row.append(lbl);

  if (meta.badgeKey) row.append(i18nSpan('badge sample', meta.badgeKey));
  // 「新」角标（IR2-G-16）：默认藏着，设置页按应用版本只给 newIn == 当前版本的行露出
  // （appSettings.syncNewInUi）；此前被标记的行上没有任何可见标记
  if (meta.newIn) row.append(i18nSpan('badge info new-in hidden', 'settings.newBadge'));

  if (meta.hintKey || meta.hintId) {
    const hnt = el('span', ['hnt', meta.hintClass].filter(Boolean).join(' '));
    if (meta.hintKey) {
      hnt.dataset.i18n = meta.hintKey;
      hnt.textContent = t(meta.hintKey);
    }
    if (meta.hintId) hnt.id = meta.hintId;
    row.append(hnt);
  }

  const ctl = el('span', 'ctl');
  appendControl(meta, meta.control, ctl);
  labelNativeControl(meta, row, lbl, ctl);
  // ⓘ 放进 `.ctl` 打头（控件左边）：行的子节点仍是 lbl / hnt / ctl / save-dot 四件，栅格不变。
  // 它排在原生控件之前，`<label>` 行靠上面的显式 `for` 保住关联（R9-X5），位置不必为此挪动
  if (meta.hintTipKey) ctl.prepend(hintMoreButton(meta.hintTipKey));
  row.append(ctl, el('span', 'save-dot'));
  return row;
}

/**
 * 把一组的行铺进它的宿主。宿主已有内容即视为已生成，直接返回（可重入）。
 * @returns 是否真的生成了内容
 */
export function fillSettingRows(group: SettingGroup, host: HTMLElement): boolean {
  if (host.firstElementChild) return false;
  for (const meta of settingRowsOf(group)) {
    for (const a of meta.before ?? []) host.append(asideNode(a));
    host.append(buildSettingRow(meta));
    for (const a of meta.after ?? []) host.append(asideNode(a));
  }
  return true;
}

/**
 * 铺满文档里所有 `[data-setting-rows]` 宿主。
 * 宿主不存在（独立面板窗、旧 HTML）时静默跳过——与设置页其余部分「缺节点就跳过」一致。
 */
export function fillAllSettingRows(root: ParentNode = document): void {
  for (const host of root.querySelectorAll<HTMLElement>(`[${ROWS_HOST_ATTR}]`)) {
    const group = host.getAttribute(ROWS_HOST_ATTR) as SettingGroup | null;
    if (group) fillSettingRows(group, host);
  }
}
