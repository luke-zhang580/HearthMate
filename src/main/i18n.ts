import * as fs from 'node:fs';
import * as path from 'node:path';

export class I18n {
  private dict: Record<string, string> = {};
  lang = 'zh-CN';

  constructor(private localesDir: string) {}

  load(lang: string): void {
    const file = path.join(this.localesDir, `${lang}.json`);
    this.dict = JSON.parse(fs.readFileSync(file, 'utf8'));
    this.lang = lang;
  }

  t(key: string): string {
    return this.dict[key] ?? key;
  }

  get all(): Record<string, string> {
    return this.dict;
  }
}
