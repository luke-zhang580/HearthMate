import * as fs from 'node:fs';
import * as path from 'node:path';

/**
 * 品质档案：记住"某套卡组里的某张卡是什么品质"（1 金色 / 2 钻石 / 3 异画），
 * 对局中从 Power.log 的 PREMIUM 标签学习，跨对局持久化。
 * 卡组码本身不携带品质信息，这是唯一可靠的数据来源。
 */
export class QualityStore {
  private data: Record<string, Record<string, number>> = {};

  constructor(private file?: string) {
    if (file) {
      try {
        if (fs.existsSync(file)) this.data = JSON.parse(fs.readFileSync(file, 'utf8'));
      } catch {
        this.data = {};
      }
    }
  }

  get(deckKey: string): Record<string, number> | undefined {
    return this.data[deckKey];
  }

  /** 记录品质（只升不降），返回是否有变化 */
  set(deckKey: string, dbfId: number, premium: number): boolean {
    if (!deckKey || premium <= 0) return false;
    const d = (this.data[deckKey] ??= {});
    const k = String(dbfId);
    if ((d[k] ?? 0) >= premium) return false;
    d[k] = premium;
    this.save();
    return true;
  }

  private save(): void {
    if (!this.file) return;
    try {
      fs.mkdirSync(path.dirname(this.file), { recursive: true });
      fs.writeFileSync(this.file, JSON.stringify(this.data));
    } catch {
      /* 忽略写入失败 */
    }
  }
}
