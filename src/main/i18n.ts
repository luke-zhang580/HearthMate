import * as fs from 'node:fs';
import * as path from 'node:path';

/** 支持的语言白名单：lang 参与文件名拼接，必须严格枚举以防路径穿越 */
export const SUPPORTED_LANGS = ['zh-CN', 'en-US'] as const;
export type SupportedLang = (typeof SUPPORTED_LANGS)[number];
export const DEFAULT_LANG: SupportedLang = 'zh-CN';

/** 归一化语言值：仅白名单内原样返回，其余（含穿越串/非字符串）回退默认语言 */
export function normalizeLang(lang: unknown): SupportedLang {
  return typeof lang === 'string' && (SUPPORTED_LANGS as readonly string[]).includes(lang)
    ? (lang as SupportedLang)
    : DEFAULT_LANG;
}

export class I18n {
  private dict: Record<string, string> = {};
  lang: string = DEFAULT_LANG;

  constructor(private localesDir: string) {}

  /**
   * 加载语言包。lang 先经白名单归一化（非法值回退默认语言）；
   * 文件缺失/损坏时回退默认语言，仍失败则保留现有字典。永不抛异常。
   */
  load(lang: string): void {
    const safe = normalizeLang(lang);
    if (this.tryLoad(safe)) return;
    if (safe !== DEFAULT_LANG) this.tryLoad(DEFAULT_LANG);
  }

  private tryLoad(lang: SupportedLang): boolean {
    // 白名单已排除路径成分；basename + resolve 前缀校验作为纵深防御
    const base = path.resolve(this.localesDir);
    const file = path.resolve(base, `${path.basename(lang)}.json`);
    if (!file.startsWith(base + path.sep)) return false;
    try {
      const parsed: unknown = JSON.parse(fs.readFileSync(file, 'utf8'));
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return false;
      const dict: Record<string, string> = {};
      for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
        if (typeof v === 'string') dict[k] = v;
      }
      this.dict = dict;
      this.lang = lang;
      return true;
    } catch {
      return false;
    }
  }

  /** 取文案；缺失时依次回退 fallback、key 本身 */
  t(key: string, fallback?: string): string {
    return this.dict[key] ?? fallback ?? key;
  }

  get all(): Record<string, string> {
    return this.dict;
  }
}
