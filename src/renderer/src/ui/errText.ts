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
    // `error sending request`：reqwest 的传输失败（连不上 / 被重置），细因在括号后；带超时字样的已被上一条认走
    test: /getaddrinfo|\bENOTFOUND\b|\bEAI_AGAIN\b|\bECONNREFUSED\b|\bECONNRESET\b|\bENETUNREACH\b|\bEHOSTUNREACH\b|dns error|connection refused|network is unreachable|failed to connect|error sending request/i,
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

/** 国服兜底失败的三种非传输形态（宿主 `CnCardsError` 的 Display 前缀）→ 本地化短因键 */
const CN_FALLBACK_KINDS: readonly { readonly test: RegExp; readonly key: string }[] = [
  { test: /fallback paused/i, key: 'status.net.cnReason.paused' },
  { test: /api returned code/i, key: 'status.net.cnReason.api' },
  { test: /unexpected cn cards payload/i, key: 'status.net.cnReason.payload' },
];

/** HTTP 状态短码（`HTTP 503`）：本身就是用户看得懂的短因 */
const HTTP_SHORT_CODE = /^HTTP \d{3}$/;

/**
 * 国服官网卡库兜底失败（`hs.netHealth.cnFallbackError`）→ 网络行上可见的短因（IR2-E-35 残留，r8）。
 *
 * 来源是宿主 `hm_data::cards::cn_official::CnCardsError` 的英文 Display，只有四种形态：接口回错误码、
 * 载荷不认识、熔断冷却中、传输失败（`cn cards request failed: <reqwest 原文 / HTTP 503>`）。此前原样填进
 * 「国服官网卡库暂不可用（{err}）」，中文界面夹整句英文，warn 态结论条复述时还会上屏。前三种换成本地化短因；
 * 传输失败去掉前缀后按通用短因认（超时 / 网络不可达…），`HTTP 503` 这类短码原样；仍认不出的英文句子不上屏，
 * 换成通用说法。原文由调用方放进悬停。
 */
export function cnFallbackErrText(raw: string, t: Translate): string {
  const text = raw.trim();
  if (!text) return text;
  for (const kind of CN_FALLBACK_KINDS) if (kind.test.test(text)) return t(kind.key);
  const inner = text.replace(/^cn cards request failed:\s*/i, '');
  const shown = userErrText(inner, t);
  if (shown !== inner || HTTP_SHORT_CODE.test(inner)) return shown;
  // 认不出、又是宿主的英文句子（纯 ASCII）：不上屏原文；宿主将来给了本地化文字则原样
  return /^[\x20-\x7e]+$/.test(inner) ? t('err.kind.other') : shown;
}
