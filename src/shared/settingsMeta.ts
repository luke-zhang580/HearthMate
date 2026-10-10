/**
 * 设置项的展示侧元数据与口径助手（渲染层用；与 Rust 宿主 `crates/hm-app/src/settings.rs` 同口径）。
 *
 * Rust 宿主 `crates/hm-app/src/settings.rs` 的 `SETTING_SCHEMA` 只说每个键「是什么类型」，
 * 设置页此前把「叫什么、归哪组、用什么控件」全写死在 index.html 里，于是同一条规则在
 * 两边各有一份：安装目录的合法形状、密钥占位符、浏览器源地址的脱敏方式……
 * 这个模块存放那些**两侧都要用到、且与宿主 / DOM 无关**的口径。
 *
 * IR-G1c-06：此前这里写的是「由 settingsSchema.test 锁定」——那是已归档的 Electron 主进程
 * 测试（`archive/electron-ts:src/main/test/settingsSchema.test.ts`），不是当前锁定面。
 * 现在的对拍分散在几处：`SETTING_ROWS` 里 range/number/select/seg 控件的 min/max/选项值域
 * 与 Rust `SETTING_NUM_RANGES` / `setting_enum_values` / `str_whitelist` 的对拍见
 * `src/test/rendererSettingsRows.test.ts`；皮肤出厂值与 `AppSettings::default()` 的对拍见
 * `crates/hm-app/tests/settings_compat.rs`；`OVERLAY_LAYOUT_RESET_PATCH` 覆盖全部布局键的
 * 对拍也在 `rendererSettingsRows.test.ts`（D1-03）。
 */

import type {
  OverlayPixelPosKey,
  OverlayPos,
  OverlayRatioPosKey,
  OverlaySize,
} from './contract/index.js';
import { utf8Bytes } from './skin.js';

/**
 * 渲染进程看到的密钥占位符。IPC 写入时同值会被丢弃，防止占位符回写覆盖真实密钥。
 * 取六个 U+2022：正常用户几乎不可能把它当真实密码输入，避免与曾经的 '***' 这类
 * 常见掩码字符串碰撞（用户真输 '***' 会被误丢弃）。
 */
export const SECRET_PLACEHOLDER = '••••••';

/**
 * 炉石安装目录的**形状**校验：只收本地盘符绝对路径，拒 UNC 与 device 路径；空串表示自动探测。
 *
 * 主进程 `sanitizeHsPath` 在此之上还要做 `path.win32.normalize` 与 `isAbsolute`
 * （那两步依赖 node:path，不能进 shared）；设置页做的就是这一层即时反馈，
 * 两边再各写一份正则就会漂移。
 */
export function hsPathShapeValid(value: string): boolean {
  const trimmed = value.trim();
  if (!trimmed) return true;
  if (trimmed.includes('\0')) return false;
  // 显式拒绝 UNC（\\server\share）与 drive-relative（C:foo）
  if (/^[\\/]{2}/.test(trimmed)) return false;
  return /^[A-Za-z]:[\\/]/.test(trimmed);
}

/** 出网代理支持的协议：与 Rust `hm_data::net::policy::sanitize_proxy_url` 同一份白名单 */
const PROXY_SCHEMES: readonly string[] = ['http', 'https', 'socks4', 'socks5'];

/**
 * 手动代理地址的**形状**校验（IR2-G-17）：与 Rust `sanitize_proxy_url` 同口径——去首尾空白、
 * ≤512 字节、缺协议按 `http://` 补、协议只收 http / https / socks4 / socks5、必须有主机、端口
 * 可缺省（有就得 ≤65535，与 url crate 同口径）。宿主在用时净化失败会静默退回「跟随系统」，设置页据此就地说出来，
 * 不再让「保存成功」掩盖一条从没生效的代理。
 *
 * 只校验形状，不做完整 URL 解析（src/shared 按 `lib: ES2022` 编译，没有 URL 全局）。
 */
export function proxyUrlShapeValid(value: string): boolean {
  const trimmed = value.trim();
  if (!trimmed || trimmed.length > 512) return false;
  const withScheme = /^([A-Za-z0-9+.-]+):\/\/(.*)$/.exec(trimmed);
  const scheme = (withScheme?.[1] ?? 'http').toLowerCase();
  if (!PROXY_SCHEMES.includes(scheme)) return false;
  const rest = withScheme ? (withScheme[2] ?? '') : trimmed;
  const authority = rest.split(/[/?#]/, 1)[0] ?? '';
  // 账号密码（user:pass@）由宿主剥掉，不影响主机是否合法
  const hostPort = authority.slice(authority.lastIndexOf('@') + 1);
  const m = /^(\[[0-9A-Fa-f:.]+\]|[^\s:[\]@]+)(?::(\d{1,5}))?$/.exec(hostPort);
  if (!m) return false;
  const port = m[2];
  return port === undefined || Number(port) <= 65535;
}

/** 形如 http(s)://host… 才认；其余一律当非法地址整段占位 */
const HTTP_URL_SHAPE = /^https?:\/\/[^\s/?#]+[^\s]*$/i;

/**
 * 设置页展示用的浏览器源地址：query 里的 token 只留末 6 位，非法 URL 整段占位。
 * 主进程状态页与渲染层设置页显示的是同一个地址，脱敏方式必须一致，否则用户会以为
 * 两处是两个不同的地址。
 *
 * 用正则而不是 `new URL`：src/shared 以 `lib: ES2022` 编译，没有 URL 全局。
 * 顺带解决一个显示问题——`searchParams.set` 会把占位用的 U+2022 百分号编码成
 * `%E2%80%A2`，屏幕上是一串乱码而不是圆点。
 */
export function maskedHttpOverlayUrl(url: string): string {
  if (typeof url !== 'string' || !HTTP_URL_SHAPE.test(url)) return SECRET_PLACEHOLDER;
  return url.replace(/([?&]token=)([^&#]*)/i, (_m, prefix: string, token: string) =>
    token ? `${prefix}${SECRET_PLACEHOLDER}${token.slice(-6)}` : `${prefix}${token}`,
  );
}

/**
 * 「复位悬浮层布局」一次写回的补丁（D1-03）：全部位置键回 `{-1,-1}`（按默认锚点重新落位）、
 * 两个面板尺寸回出厂值。原先手写在 appSettings 里，漏了对手手牌标记层——而拖柄是那一层唯一的
 * 校准手段。`satisfies` 让新增的位置键类型在这里漏登记就编译不过；rendererSettingsRows.test 另按
 * Rust 设置 schema 与出厂设置夹具逐键核对。
 */
export const OVERLAY_LAYOUT_RESET_PATCH = {
  overlayPosDeck: { x: -1, y: -1 },
  overlayPosOpp: { x: -1, y: -1 },
  overlayPosBg: { x: -1, y: -1 },
  overlayPosArena: { x: -1, y: -1 },
  overlayPosMulligan: { x: -1, y: -1 },
  overlayPosOppHandMarkers: { x: -1, y: -1 },
  overlayPosStreamerMask: { x: -1, y: -1 },
  overlayPosStreamerMaskBg: { x: -1, y: -1 },
  overlaySizeDeck: { w: 280, h: -1 },
  overlaySizeOpp: { w: 280, h: -1 },
} as const satisfies Record<OverlayPixelPosKey | OverlayRatioPosKey, OverlayPos> &
  Record<'overlaySizeDeck' | 'overlaySizeOpp', OverlaySize>;

/**
 * `prevSettingsSnapshot` 的体积上限（IR-G1c-09）：与 Rust `settings.rs:setting_json_max_bytes`
 * 同值、同口径——**UTF-8 字节**。
 */
export const PREV_SETTINGS_SNAPSHOT_MAX_BYTES = 16 * 1024;

/**
 * 快照 JSON 是否在上限内（IR-G1c-09）。按 UTF-8 字节计：JS 的 `length` 是 UTF-16 码元，
 * 中文值会少算约两倍（`'中'.repeat(6000)` → 6000 vs 18000）——渲染层以为没超，Rust 净化按字节
 * 判超限，只丢这一个键、补丁其余照写并回 ok，「恢复上一个」就此静默失效。
 */
export function snapshotFitsLimit(json: string): boolean {
  return utf8Bytes(json) <= PREV_SETTINGS_SNAPSHOT_MAX_BYTES;
}

/* ═══════════════════ 设置页行元数据（schema → UI 的「差的那一半」） ═══════════════════ */

/** 设置页折叠组；顺序即左侧导航顺序 */
export type SettingGroup =
  'appearance' | 'overlay' | 'modules' | 'counters' | 'system' | 'streamer' | 'data';

/** 控件形态。专用控件（seg / color / image / secret / hotkey / lang）仍由渲染层各自渲染，这里只声明挂哪一种 */
export type SettingControl =
  | { readonly kind: 'switch' }
  | { readonly kind: 'range'; readonly min: number; readonly max: number; readonly step: number }
  | {
      readonly kind: 'number';
      readonly min: number;
      readonly max: number;
      readonly step: number;
      readonly defaultValue: string;
    }
  | {
      readonly kind: 'select';
      readonly options: readonly { readonly value: string; readonly labelKey: string }[];
    }
  | {
      readonly kind: 'text';
      readonly placeholder?: string;
      readonly autocompleteOff?: boolean;
      /** 输入框右侧「浏览…」按钮（F2-05：安装目录不必手敲）；点击由渲染层按 id 绑定 */
      readonly browse?: { readonly id: string; readonly labelKey: string };
    }
  /** 语言：不是 AppSettings 的 data-setting 键，走专用 set-lang IPC，选项文案不翻译 */
  | {
      readonly kind: 'lang';
      readonly options: readonly { readonly value: string; readonly label: string }[];
    }
  /** 分段单选（`.seg[role=radiogroup]`）；键盘导航在 ui/seg.ts */
  | {
      readonly kind: 'seg';
      readonly options: readonly { readonly value: string; readonly labelKey: string }[];
    }
  /** 取色器 + 预设色点 + 恢复默认点 */
  | {
      readonly kind: 'color';
      readonly resetId: string;
      readonly resetColor: string;
      readonly resetAriaKey: string;
      /** 取色器右侧的十六进制回显槽（只有背景色行有） */
      readonly hexId?: string;
      readonly dots?: readonly { readonly color: string; readonly ariaKey: string }[];
    }
  /** 底图：选择 / 缩略图 / 移除三件套 */
  | { readonly kind: 'image' }
  /** 密钥：password + 「显示 / 隐藏」眼睛 */
  | {
      readonly kind: 'secret';
      readonly eyeId: string;
      readonly eyeAriaKey: string;
      readonly autocompleteOff?: boolean;
    }
  /** 热键捕获框 + 清除按钮 */
  | {
      readonly kind: 'hotkey';
      readonly clearId: string;
      readonly clearLabelKey: string;
      /**
       * 空值时的占位文案键（IR2-E-37：此前 7 行里 6 行 `placeholder: ''`、第一行是字面量
       * 「Alt+H」——清空后看着像已设置）。走 `data-i18n-placeholder`，换语言跟着变
       */
      readonly placeholderKey: string;
    };

/** 行前后夹带的说明段落 / 小标题（原先直接写在 HTML 里，跟着行一起生成才不会走散） */
export type SettingAside =
  | { readonly kind: 'sectionTitle'; readonly labelKey: string }
  | { readonly kind: 'note'; readonly tone: 'info' | 'warn'; readonly labelKey: string }
  | { readonly kind: 'hint'; readonly labelKey: string };

export interface SettingRowMeta {
  /**
   * AppSettings 键，同时是 `data-setting` 的值。
   * 缺省表示这一行不直接写某个键（语言走专用 IPC、底图行只有按钮）。
   */
  readonly key?: string;
  /** 控件 DOM id。**既有 id 一个都不能改**：深链、测试、普通模式搬行全按它走 */
  readonly id: string;
  readonly group: SettingGroup;
  /** 标签文案键；与 labelId 二选一（labelId 那行的文案由 TS 用 tOr 填） */
  readonly labelKey?: string;
  readonly labelId?: string;
  readonly hintKey?: string;
  readonly hintId?: string;
  /** 说明槽的附加类（默认只有 `hnt`） */
  readonly hintClass?: string;
  /**
   * 「更多说明」（IR2-G-20）：行内说明压到 ≤60 字，其余细节进说明后的一枚 ⓘ 按钮
   * （悬停 tip，读屏读 aria-label），不再把实现口径整段铺在设置行里
   */
  readonly hintTipKey?: string;
  /** 行根附加类：`col` 竖排、`dep dep-xxx` 依赖灰显 */
  readonly rowClass?: string;
  /** 行根标签：点击目标唯一的用 `label`（点标签即切开关），分段 / 多按钮行用 `div` */
  readonly tag: 'label' | 'div';
  /** 「本版本新增」过滤用 */
  readonly newIn?: string;
  /** 行内角标，如「实验性」 */
  readonly badgeKey?: string;
  /**
   * 搜索别名（§5.7 `data-keywords`）的文案键：值是空格分隔的别名串，按当前语言取。
   * 同一功能在状态页 / 竞技场 / 确认框里另有叫法时，按那些叫法在设置页也搜得到（IR2-G-06：
   * 此前别名机制从未填充，按状态页「内存侧车」「云端数据」、确认框「快捷键」搜都是 0 命中）。
   */
  readonly keywordsKey?: string;
  readonly control: SettingControl;
  readonly before?: readonly SettingAside[];
  readonly after?: readonly SettingAside[];
}

/**
 * 设置页行清单。**数组顺序即页面顺序**，同组的行必须连续。
 *
 * 这里只描述形态，值的读写仍由 `data-setting` 声明式绑定负责；未登记的键（别的工作包
 * 直接写在 index.html 里的行）不受影响，生成器只管自己这一份。
 */
export const SETTING_ROWS: readonly SettingRowMeta[] = [
  {
    key: 'skinBase',
    id: 'set-skin-base',
    group: 'appearance',
    labelKey: 'skin.base',
    tag: 'div',
    newIn: '0.9.1',
    control: {
      kind: 'seg',
      options: [
        { value: 'dark', labelKey: 'skin.baseDark' },
        { value: 'light', labelKey: 'skin.baseLight' },
        { value: 'auto', labelKey: 'skin.baseAuto' },
      ],
    },
  },
  {
    key: 'skinBgMode',
    id: 'set-skin-bg-mode',
    group: 'appearance',
    labelKey: 'skin.bgMode',
    tag: 'div',
    newIn: '0.9.1',
    control: {
      kind: 'seg',
      options: [
        { value: 'color', labelKey: 'skin.color' },
        { value: 'image', labelKey: 'skin.image' },
      ],
    },
  },
  {
    key: 'skinBgColor',
    id: 'set-skin-bg-color',
    group: 'appearance',
    labelKey: 'skin.color',
    rowClass: 'dep dep-skin-color',
    tag: 'div',
    newIn: '0.9.1',
    control: {
      kind: 'color',
      resetId: 'btn-skin-bg-color-reset',
      resetColor: '#151517',
      resetAriaKey: 'a11y.resetBgColor',
      hexId: 'skin-bg-hex',
    },
  },
  {
    // 这一行写的是 skinBgImage，但不挂 data-setting：值由「选择 / 移除」两个按钮经
    // skin-pick-image / skin-remove-image IPC 写回，声明式绑定接管不了文件对话框。
    key: 'skinBgImage',
    id: 'set-skin-bg-image-row',
    group: 'appearance',
    labelKey: 'skin.image',
    rowClass: 'dep dep-skin-image',
    tag: 'div',
    newIn: '0.9.1',
    control: { kind: 'image' },
  },
  {
    key: 'skinBgMask',
    id: 'set-skin-bg-mask',
    group: 'appearance',
    labelKey: 'skin.mask',
    rowClass: 'dep dep-skin-image',
    tag: 'div',
    newIn: '0.9.1',
    control: { kind: 'range', min: 0.3, max: 0.9, step: 0.05 },
  },
  {
    key: 'skinBgBlur',
    id: 'set-skin-bg-blur',
    group: 'appearance',
    labelKey: 'skin.blur',
    // 「模糊仅作用于底图」这行说明已删（IR2-E-20）：标签「模糊（仅底图）」原话复述
    rowClass: 'dep dep-skin-image',
    tag: 'div',
    newIn: '0.9.1',
    control: { kind: 'range', min: 0, max: 20, step: 1 },
  },
  {
    key: 'skinBgFit',
    id: 'set-skin-bg-fit',
    group: 'appearance',
    labelKey: 'skin.fit',
    rowClass: 'dep dep-skin-image',
    tag: 'div',
    newIn: '0.9.1',
    control: {
      kind: 'select',
      options: [
        { value: 'cover', labelKey: 'skin.fitCover' },
        { value: 'contain', labelKey: 'skin.fitContain' },
        { value: 'tile', labelKey: 'skin.fitTile' },
      ],
    },
  },
  {
    key: 'skinAccent',
    id: 'set-skin-accent',
    group: 'appearance',
    labelKey: 'skin.accent',
    tag: 'div',
    newIn: '0.9.1',
    control: {
      kind: 'color',
      resetId: 'btn-skin-accent-reset',
      resetColor: '#3b8de0',
      resetAriaKey: 'a11y.resetAccent',
      dots: [
        { color: '#3b8de0', ariaKey: 'a11y.accentBlue' },
        { color: '#30b0c7', ariaKey: 'a11y.accentCyan' },
        { color: '#2fa3a0', ariaKey: 'a11y.accentTeal' },
        { color: '#e0a13a', ariaKey: 'a11y.accentAmber' },
        { color: '#d94f9a', ariaKey: 'a11y.accentMagenta' },
        { color: '#6a7fe0', ariaKey: 'a11y.accentIndigo' },
      ],
    },
  },
  {
    key: 'skinClassScheme',
    id: 'set-skin-class-scheme',
    group: 'appearance',
    labelKey: 'skin.classScheme',
    tag: 'div',
    newIn: '0.9.1',
    control: {
      kind: 'select',
      options: [
        { value: 'wow', labelKey: 'skin.classScheme.wow' },
        { value: 'frame', labelKey: 'skin.classScheme.frame' },
      ],
    },
  },
  {
    key: 'skinSemanticScheme',
    id: 'set-skin-semantic-scheme',
    group: 'appearance',
    labelKey: 'skin.semanticScheme',
    tag: 'div',
    newIn: '0.9.1',
    control: {
      kind: 'select',
      options: [
        { value: 'default', labelKey: 'skin.semanticScheme.default' },
        { value: 'deuteranopia', labelKey: 'skin.semanticScheme.deuteranopia' },
        { value: 'tritanopia', labelKey: 'skin.semanticScheme.tritanopia' },
        { value: 'high-contrast', labelKey: 'skin.semanticScheme.highContrast' },
      ],
    },
  },
  {
    key: 'overlayEnabled',
    id: 'set-overlay',
    group: 'overlay',
    labelKey: 'settings.overlayEnabled',
    tag: 'label',
    control: { kind: 'switch' },
  },
  // IR2-G-23：不透明度 / 大小 / 字号在两种模式下都属于悬浮层组——此前专家模式把它们放在外观组
  // （悬浮层组只剩一句「已移到外观组」），普通模式又排在「启用游戏内悬浮层」下面，同一设置两个位置
  {
    key: 'overlayOpacity',
    id: 'set-opacity',
    group: 'overlay',
    labelKey: 'settings.overlayOpacity',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'range', min: 0.4, max: 1, step: 0.02 },
  },
  {
    key: 'overlayScale',
    id: 'set-scale',
    group: 'overlay',
    labelKey: 'settings.overlayScale',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'range', min: 0.7, max: 1.6, step: 0.05 },
  },
  {
    key: 'overlayFontScale',
    id: 'set-font-scale',
    group: 'overlay',
    labelKey: 'settings.fontScale',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'range', min: 0.85, max: 1.3, step: 0.05 },
  },
  {
    key: 'extraWindows',
    id: 'set-extra-windows',
    group: 'overlay',
    labelKey: 'settings.extraWindows',
    hintKey: 'settings.extraWindowsHint',
    hintTipKey: 'settings.extraWindowsHintMore',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'showOpponentPanel',
    id: 'set-showopp',
    group: 'overlay',
    labelKey: 'settings.showOpp',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'clickThroughLocked',
    id: 'set-clickthrough',
    group: 'overlay',
    labelKey: 'settings.clickThrough',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'hotkeyToggleOverlay',
    id: 'set-hotkey',
    group: 'overlay',
    labelKey: 'settings.hotkey',
    keywordsKey: 'settings.hotkey.keywords',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: {
      kind: 'hotkey',
      clearId: 'btn-hotkey-clear',
      clearLabelKey: 'settings.hotkeyClear',
      placeholderKey: 'settings.hotkeyUnset',
    },
  },
  {
    key: 'hotkeyToggleLock',
    id: 'set-hotkey-lock',
    group: 'overlay',
    labelKey: 'settings.hotkeyLock',
    keywordsKey: 'settings.hotkey.keywords',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: {
      kind: 'hotkey',
      clearId: 'btn-hotkey-clear-lock',
      clearLabelKey: 'settings.hotkeyClear',
      placeholderKey: 'settings.hotkeyUnset',
    },
  },
  {
    key: 'hotkeyPanelDeck',
    id: 'set-hotkey-panel-deck',
    group: 'overlay',
    labelKey: 'settings.hotkeyPanelDeck',
    keywordsKey: 'settings.hotkey.keywords',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: {
      kind: 'hotkey',
      clearId: 'btn-hotkey-clear-panel-deck',
      clearLabelKey: 'settings.hotkeyClear',
      placeholderKey: 'settings.hotkeyUnset',
    },
  },
  {
    key: 'hotkeyPanelOpp',
    id: 'set-hotkey-panel-opp',
    group: 'overlay',
    labelKey: 'settings.hotkeyPanelOpp',
    keywordsKey: 'settings.hotkey.keywords',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: {
      kind: 'hotkey',
      clearId: 'btn-hotkey-clear-panel-opp',
      clearLabelKey: 'settings.hotkeyClear',
      placeholderKey: 'settings.hotkeyUnset',
    },
  },
  {
    key: 'hotkeyPanelBg',
    id: 'set-hotkey-panel-bg',
    group: 'overlay',
    labelKey: 'settings.hotkeyPanelBg',
    keywordsKey: 'settings.hotkey.keywords',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: {
      kind: 'hotkey',
      clearId: 'btn-hotkey-clear-panel-bg',
      clearLabelKey: 'settings.hotkeyClear',
      placeholderKey: 'settings.hotkeyUnset',
    },
  },
  {
    key: 'hotkeyPanelArena',
    id: 'set-hotkey-panel-arena',
    group: 'overlay',
    labelKey: 'settings.hotkeyPanelArena',
    keywordsKey: 'settings.hotkey.keywords',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: {
      kind: 'hotkey',
      clearId: 'btn-hotkey-clear-panel-arena',
      clearLabelKey: 'settings.hotkeyClear',
      placeholderKey: 'settings.hotkeyUnset',
    },
  },
  {
    key: 'hotkeyNextDeck',
    id: 'set-hotkey-next-deck',
    group: 'overlay',
    labelKey: 'settings.hotkeyNextDeck',
    keywordsKey: 'settings.hotkey.keywords',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: {
      kind: 'hotkey',
      clearId: 'btn-hotkey-clear-next-deck',
      clearLabelKey: 'settings.hotkeyClear',
      placeholderKey: 'settings.hotkeyUnset',
    },
  },
  {
    key: 'overlayHideWhenUnfocused',
    id: 'set-hide-unfocused',
    group: 'overlay',
    labelKey: 'settings.overlayHideWhenUnfocused',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'notifyTurnFlash',
    id: 'set-notify-turn',
    group: 'overlay',
    labelKey: 'settings.notifyTurnFlash',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'turnSound',
    id: 'set-turn-sound',
    group: 'overlay',
    labelKey: 'settings.turnSound',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'turnSoundVolume',
    id: 'set-turn-volume',
    group: 'overlay',
    labelKey: 'settings.turnSoundVolume',
    rowClass: 'dep dep-turn-sound dep-overlay',
    tag: 'label',
    control: { kind: 'range', min: 0.1, max: 1, step: 0.05 },
    after: [{ kind: 'hint', labelKey: 'settings.hint2' }],
  },
  {
    key: 'showCounters',
    id: 'set-show-counters',
    group: 'modules',
    labelKey: 'settings.showCounters',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
    // 「点击卡牌可查看大图与它生成的牌」原挂在模块组末尾，与哪一行都不挨着（IR2-E-20）：
    // 挪到「卡组面板」小标题下，说的就是这块面板里的卡牌行
    before: [
      { kind: 'sectionTitle', labelKey: 'settings.modules.deckPanel' },
      { kind: 'hint', labelKey: 'settings.hint3' },
    ],
  },
  {
    key: 'showGrave',
    id: 'set-show-grave',
    group: 'modules',
    labelKey: 'settings.showGrave',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'showTimer',
    id: 'set-show-timer',
    group: 'modules',
    labelKey: 'settings.showTimer',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'showEffects',
    id: 'set-show-effects',
    group: 'modules',
    labelKey: 'settings.showEffects',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'showPlayOrder',
    id: 'set-show-playorder',
    group: 'modules',
    labelKey: 'settings.showPlayOrder',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'showDiscover',
    id: 'set-show-discover',
    group: 'modules',
    labelKey: 'settings.showDiscover',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'showSession',
    id: 'set-show-session',
    group: 'modules',
    labelKey: 'settings.showSession',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'showSecrets',
    id: 'set-show-secrets',
    group: 'modules',
    labelKey: 'settings.showSecrets',
    // 奥秘助手说明原挂在「计数器」组末尾，与这个开关不同组（IR2-E-20）
    hintKey: 'settings.hint4',
    hintClass: 'hint',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
    before: [{ kind: 'sectionTitle', labelKey: 'settings.modules.oppBg' }],
  },
  {
    key: 'showOppHandMarkers',
    id: 'set-show-opp-hand-markers',
    group: 'modules',
    labelKey: 'settings.showOppHandMarkers',
    hintKey: 'settings.showOppHandMarkersHint',
    hintClass: 'hint',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'showOppDeckGuess',
    id: 'set-show-oppdeckguess',
    group: 'modules',
    labelKey: 'settings.showOppDeckGuess',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'overlayShowDrawn',
    id: 'set-overlay-show-drawn',
    group: 'modules',
    labelKey: 'settings.overlayShowDrawn',
    hintKey: 'settings.overlayShowDrawnHint',
    hintClass: 'hint',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'overlayDrawOdds',
    id: 'set-overlay-draw-odds',
    group: 'modules',
    labelKey: 'settings.overlayDrawOdds',
    hintKey: 'settings.overlayDrawOddsHint',
    hintClass: 'hint',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'showBgPanel',
    id: 'set-show-bg',
    group: 'modules',
    labelKey: 'settings.showBgPanel',
    rowClass: 'dep dep-overlay',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    id: 'set-lang',
    group: 'system',
    labelKey: 'settings.language',
    tag: 'label',
    control: {
      kind: 'lang',
      options: [
        { value: 'zh-CN', label: '简体中文' },
        { value: 'en-US', label: 'English' },
      ],
    },
  },
  {
    key: 'autoDetectDeck',
    id: 'set-autodetect',
    group: 'system',
    labelKey: 'settings.autoDetect',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'hsPath',
    id: 'set-hspath',
    group: 'system',
    labelKey: 'settings.hsPath',
    rowClass: 'col',
    tag: 'label',
    control: {
      kind: 'text',
      browse: { id: 'btn-hspath-browse', labelKey: 'settings.hsPath.browse' },
    },
  },
  // r15 U3：托盘常驻与关窗行为拆成两项（关窗最小化依赖常驻，宿主 couple_tray_patch 兜底纠正）
  {
    key: 'trayResident',
    id: 'set-tray-resident',
    group: 'system',
    labelKey: 'settings.trayResident',
    hintKey: 'settings.trayResidentHint',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'minimizeToTray',
    id: 'set-tray',
    group: 'system',
    labelKey: 'settings.tray',
    hintKey: 'settings.trayHint',
    rowClass: 'dep dep-tray-resident',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'startMinimized',
    id: 'set-start-minimized',
    group: 'system',
    labelKey: 'settings.startMinimized',
    hintKey: 'settings.startMinimizedHint',
    rowClass: 'dep dep-tray dep-tray-resident',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'autoLaunch',
    id: 'set-autolaunch',
    group: 'system',
    labelKey: 'settings.autoLaunch',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'clipboardWatch',
    id: 'set-clipboard',
    group: 'system',
    labelKey: 'settings.clipboardWatch',
    tag: 'label',
    control: { kind: 'switch' },
  },
  // r15 R14：识别到卡组码的系统通知可关（主播频繁复制卡组码）
  {
    key: 'clipboardNotify',
    id: 'set-clipboard-notify',
    group: 'system',
    labelKey: 'settings.clipboardNotify',
    hintKey: 'settings.clipboardNotifyHint',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'checkUpdates',
    id: 'set-updates',
    group: 'system',
    labelKey: 'settings.checkUpdates',
    hintId: 'set-updates-nosource',
    hintClass: 'hint hidden',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'proxyMode',
    id: 'set-proxy-mode',
    group: 'system',
    labelKey: 'settings.proxyMode',
    hintKey: 'settings.proxyHint',
    // IR2-G-20 / IR2-D-02：行内说明压到 ≤60 字；WPAD → PAC → 固定代理 → 直连的细节进「更多说明」
    hintTipKey: 'settings.proxyHintMore',
    tag: 'label',
    control: {
      kind: 'select',
      options: [
        { value: 'system', labelKey: 'settings.proxyMode.system' },
        { value: 'direct', labelKey: 'settings.proxyMode.direct' },
        { value: 'manual', labelKey: 'settings.proxyMode.manual' },
      ],
    },
  },
  {
    key: 'proxyUrl',
    id: 'set-proxy-url',
    group: 'system',
    labelKey: 'settings.proxyUrl',
    // IR2-G-17：只在「出网代理 = 手动指定」时可填（DEP_RULES 的 dep-proxy-manual）
    rowClass: 'col dep dep-proxy-manual',
    tag: 'label',
    control: { kind: 'text', placeholder: 'http://127.0.0.1:7890' },
  },
  {
    // WP-4F / F1-08：HearthstoneJSON 卡图连不上时按卡名去国服官网卡库取中文卡图（缺省关）
    key: 'cnCardsFallback',
    id: 'set-cn-cards-fallback',
    group: 'system',
    labelKey: 'settings.cnCardsFallback',
    hintKey: 'settings.cnCardsFallback.tip',
    hintTipKey: 'settings.cnCardsFallback.tipMore',
    hintClass: 'hint',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'cloudStatsEnabled',
    id: 'set-cloud-stats',
    group: 'system',
    labelKey: 'settings.cloudStats',
    hintKey: 'settings.cloudStatsHint',
    keywordsKey: 'settings.cloudStats.keywords',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'constructedRank',
    id: 'set-constructed-rank',
    group: 'system',
    labelKey: 'settings.constructedRank',
    rowClass: 'dep dep-cloud',
    tag: 'label',
    control: {
      kind: 'select',
      options: [
        { value: 'legend-diamond', labelKey: 'slice.legend-diamond' },
        { value: 'legend', labelKey: 'slice.legend' },
      ],
    },
  },
  {
    key: 'constructedTime',
    id: 'set-constructed-time',
    group: 'system',
    labelKey: 'settings.constructedTime',
    rowClass: 'dep dep-cloud',
    tag: 'label',
    control: {
      kind: 'select',
      options: [
        { value: 'last-patch', labelKey: 'slice.last-patch' },
        { value: 'past-seven', labelKey: 'slice.past-seven' },
        { value: 'past-three', labelKey: 'slice.past-three' },
      ],
    },
  },
  {
    key: 'bgTimeSlice',
    id: 'set-bg-time',
    group: 'system',
    labelKey: 'settings.bgTimeSlice',
    // IR2-D-12：此前借挂 MMR 的说明「无其它可选切片」，正下方却是三个可选时间窗
    hintKey: 'settings.bgTimeSliceHint',
    rowClass: 'dep dep-cloud',
    tag: 'label',
    control: {
      kind: 'select',
      options: [
        { value: 'last-patch', labelKey: 'slice.last-patch' },
        { value: 'past-seven', labelKey: 'slice.past-seven' },
        { value: 'past-three', labelKey: 'slice.past-three' },
      ],
    },
  },
  {
    key: 'arenaTimeSlice',
    id: 'set-arena-time',
    group: 'system',
    labelKey: 'settings.arenaTimeSlice',
    hintKey: 'settings.arenaTimeSliceHint',
    rowClass: 'dep dep-cloud',
    tag: 'label',
    control: {
      kind: 'select',
      options: [
        { value: 'last-patch', labelKey: 'slice.last-patch' },
        { value: 'current-season', labelKey: 'slice.current-season' },
        { value: 'past-3', labelKey: 'slice.past-3' },
        { value: 'past-7', labelKey: 'slice.past-7' },
        { value: 'past-20', labelKey: 'slice.past-20' },
      ],
    },
  },
  {
    key: 'memoryReaderEnabled',
    id: 'set-memory-reader',
    group: 'system',
    labelKey: 'settings.memoryReader',
    hintKey: 'settings.memoryReaderHint',
    keywordsKey: 'settings.memoryReader.keywords',
    hintTipKey: 'settings.memoryReaderHintMore',
    tag: 'label',
    badgeKey: 'settings.experimental',
    control: { kind: 'switch' },
  },
  {
    key: 'streamerMode',
    id: 'set-streamer-mode',
    group: 'streamer',
    labelKey: 'settings.streamerMode',
    tag: 'label',
    control: { kind: 'switch' },
    after: [
      { kind: 'hint', labelKey: 'settings.streamerModeHint1' },
      { kind: 'hint', labelKey: 'settings.streamerModeHint2' },
      { kind: 'hint', labelKey: 'settings.streamerModeHint3' },
    ],
  },
  {
    key: 'streamerMaskAlways',
    id: 'set-streamer-mask-always',
    group: 'streamer',
    labelKey: 'settings.streamerMaskAlways',
    rowClass: 'dep dep-streamer',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'obsEnabled',
    id: 'set-obs-enabled',
    group: 'streamer',
    labelKey: 'settings.obsEnabled',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'obsUrl',
    id: 'set-obs-url',
    group: 'streamer',
    labelKey: 'settings.obsUrl',
    hintKey: 'settings.obsHint',
    hintTipKey: 'settings.obsHintMore',
    rowClass: 'col dep dep-obs',
    tag: 'label',
    control: { kind: 'text', placeholder: 'ws://127.0.0.1:4455' },
  },
  {
    key: 'obsPassword',
    id: 'set-obs-password',
    group: 'streamer',
    labelKey: 'settings.obsPassword',
    rowClass: 'col dep dep-obs',
    tag: 'label',
    control: { kind: 'secret', eyeId: 'btn-obs-password-eye', eyeAriaKey: 'a11y.toggleSecret' },
  },
  {
    key: 'obsAllowRemote',
    id: 'set-obs-allow-remote',
    group: 'streamer',
    labelKey: 'settings.obsAllowRemote',
    hintKey: 'settings.obsAllowRemoteHint',
    hintTipKey: 'settings.obsAllowRemoteHintMore',
    rowClass: 'dep dep-obs',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'twitchEnabled',
    id: 'set-twitch',
    group: 'streamer',
    labelKey: 'settings.streamer.twitchEnabled',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'twitchChannel',
    id: 'set-twitch-channel',
    group: 'streamer',
    labelKey: 'settings.streamer.twitchChannel',
    rowClass: 'col dep dep-twitch',
    tag: 'label',
    control: { kind: 'text' },
  },
  {
    key: 'twitchNick',
    id: 'set-twitch-nick',
    group: 'streamer',
    labelKey: 'settings.streamer.twitchNick',
    hintKey: 'settings.streamer.twitchNickHint',
    rowClass: 'col dep dep-twitch',
    tag: 'label',
    control: { kind: 'text' },
  },
  {
    key: 'twitchOauth',
    id: 'set-twitch-oauth',
    group: 'streamer',
    labelKey: 'settings.streamer.twitchOauth',
    hintKey: 'settings.streamer.twitchOauthHint',
    hintTipKey: 'settings.streamer.twitchOauthHintMore',
    rowClass: 'col dep dep-twitch',
    tag: 'label',
    control: {
      kind: 'secret',
      eyeId: 'btn-twitch-oauth-eye',
      eyeAriaKey: 'a11y.toggleToken',
      autocompleteOff: true,
    },
  },
  {
    key: 'httpOverlayEnabled',
    id: 'set-http-overlay',
    group: 'streamer',
    labelKey: 'settings.streamer.httpOverlayEnabled',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    key: 'httpOverlayPort',
    id: 'set-http-overlay-port',
    group: 'streamer',
    labelKey: 'settings.streamer.httpOverlayPort',
    rowClass: 'col dep dep-http',
    tag: 'label',
    control: { kind: 'number', min: 1024, max: 65535, step: 1, defaultValue: '9666' },
  },
  {
    key: 'recordFriendlyMatches',
    id: 'set-record-friendly',
    group: 'data',
    labelId: 'set-record-friendly-label',
    hintId: 'set-record-friendly-hint',
    hintClass: 'hint',
    tag: 'label',
    control: { kind: 'switch' },
  },
  {
    // D5：内置示例 meta 是合成占位数，默认不上屏；这一行是唯一能把它放出来的开关，
    // 留在数据组而不是普通模式（NORMAL_ROWS）里——只有截图 / 演示才需要。
    key: 'metaDemoMode',
    id: 'set-meta-demo-mode',
    group: 'data',
    labelKey: 'settings.metaDemoMode',
    hintKey: 'settings.metaDemoMode.tip',
    hintClass: 'hint',
    tag: 'label',
    control: { kind: 'switch' },
  },
];

/** 按组取行（数组顺序即页面顺序） */
export function settingRowsOf(group: SettingGroup): readonly SettingRowMeta[] {
  return SETTING_ROWS.filter((row) => row.group === group);
}
