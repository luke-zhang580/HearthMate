/**
 * 设置项的展示侧元数据与口径助手（主进程与渲染层共用）。
 *
 * 主进程 `settingsSchema.SETTING_SCHEMA` 只说每个键「是什么类型」（83 项 kind），
 * 设置页此前把「叫什么、归哪组、用什么控件」全写死在 index.html 里，于是同一条规则在
 * 两边各有一份：安装目录的合法形状、密钥占位符、浏览器源地址的脱敏方式……
 * 这个模块存放那些**两侧都要用到、且与 electron / DOM 无关**的口径，
 * 由 settingsSchema.test 锁定它与 SETTING_SCHEMA 的一致性。
 */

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
