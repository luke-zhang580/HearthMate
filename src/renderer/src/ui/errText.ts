/**
 * 宿主错误原文 → 用户可读的短因（IR2-E-35）。
 *
 * 状态行、结论条与 toast 此前把宿主给的系统错误串原样拼进文案：「写入失败（disk full）」
 * 「Configuration failed: EPERM: operation not permitted, open 'C:\Users\…\log.config'」
 * 「getaddrinfo ENOTFOUND api.hearthstonejson.com」「EBUSY: resource busy or locked, rename
 * matches.json」——中文界面夹英文系统码与完整路径，用户读不懂、也不知道该做什么。
 *
 * 这里按原文认出几类常见原因（权限 / 占用 / 磁盘 / 超时 / 网络 / 文件缺失），可见文案换成一句短因；
 * 原文留给调用方放进悬停（诊断信息不丢，只是不上屏）。认不出的：看着像系统错误串（带 `EXXXX:`
 * 码或 Windows 路径）就换成通用的「发生错误」，其余（宿主已本地化的中文、`HTTP 503` 这类短码）原样留着。
 *
 * 纯函数，`t` 由调用方传入（与 ui/cardsStatus 同一写法），方便脱离主窗单测。
 */

type Translate = (key: string) => string;

/** 按顺序匹配：超时排在网络之前（「error sending request … operation timed out」算超时） */
const ERR_KINDS: readonly { readonly test: RegExp; readonly key: string }[] = [
  {
    test: /\bEPERM\b|\bEACCES\b|permission denied|access is denied|operation not permitted|拒绝访问/i,
    key: 'err.kind.perm',
  },
  {
    test: /\bEBUSY\b|resource busy|being used by another process|另一个程序正在使用/i,
    key: 'err.kind.busy',
  },
  {
    test: /\bENOSPC\b|disk full|no space left|not enough space|磁盘空间不足/i,
    key: 'err.kind.disk',
  },
  { test: /\bETIMEDOUT\b|timed? ?out\b/i, key: 'err.kind.timeout' },
  {
    test: /getaddrinfo|\bENOTFOUND\b|\bEAI_AGAIN\b|\bECONNREFUSED\b|\bECONNRESET\b|\bENETUNREACH\b|\bEHOSTUNREACH\b|dns error|connection refused|network is unreachable|failed to connect/i,
    key: 'err.kind.net',
  },
  {
    test: /\bENOENT\b|no such file|cannot find the (?:file|path)|系统找不到/i,
    key: 'err.kind.missing',
  },
];

/** 看着像系统错误串：`EXXXX:` 错误码，或带 Windows 路径（盘符 / UNC） */
const SYSTEM_ERROR_SHAPE = /\bE[A-Z]{3,}\b:|\b[A-Za-z]:\\|\\\\/;

/** 按原文认出的错误种类文案键；认不出返回空串 */
function errKindKey(raw: string): string {
  for (const kind of ERR_KINDS) if (kind.test.test(raw)) return kind.key;
  return '';
}

/**
 * 可见文案：认得出的换成短因，认不出但像系统错误串的换成「发生错误」，其余原样。
 * 原文由调用方放进悬停（`setTip(el, `${shown}\n${raw}`)`）。
 */
export function userErrText(raw: string, t: Translate): string {
  const text = raw.trim();
  if (!text) return text;
  const key = errKindKey(text);
  if (key) return t(key);
  return SYSTEM_ERROR_SHAPE.test(text) ? t('err.kind.other') : text;
}
