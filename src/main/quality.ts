import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  cleanupStaleTempFiles,
  pruneCorruptBackups,
  readJsonObjectSafe,
  writeJsonAtomic,
} from './fsSafe';
import type { StoreIssue } from './types';

/**
 * 品质档案：记住"某张卡（dbfId）见过的最高品质"（1 金色 / 2 钻石 / 3 异画），
 * 对局中从 Power.log 的 PREMIUM 标签学习，跨对局持久化。
 * 卡组码本身不携带品质信息，这是唯一可靠的数据来源。
 *
 * v2 起主存储为全局 dbfId → premium 档案：品质本质上属于收藏而非某套卡组，
 * 旧的按 deckKey（卡组码 hash / 槽位 id）存储会在"改一张卡 = 新 deckKey"时整套重学。
 * get(deckKey) 保持旧签名，返回全局档案的合并视图；消费方（tracker.applyActiveDeck）
 * 只把命中卡组条目的 dbf 投影到卡组视图，卡组外的 dbf 自然被忽略。
 * 有意接受的局限：同一张卡在不同卡组放不同版本时，一律按已见过的最高品质显示。
 *
 * 磁盘格式 v2：{ version: 2, global: { dbfId: premium } }。
 * 旧格式（无版本字段，deckKey → { dbfId: premium }）读到时迁移：
 * 全部合并进全局档案，同 dbf 冲突宁可保守取最高品质。
 */
export const QUALITY_FILE_VERSION = 2;
/** 全局 dbfId 条目上限：超出按插入序滚动淘汰最旧；正常收藏（数千张）远达不到 */
export const MAX_QUALITY_ENTRIES = 20_000;
/** 写盘失败后的最大重试次数（含首次；间隔按 debounce 翻倍） */
export const QUALITY_PERSIST_MAX_RETRIES = 3;

function validQualityEntry(dbfId: string, premium: unknown): premium is number {
  return (
    /^\d{1,10}$/.test(dbfId) &&
    Number.isInteger(premium) &&
    (premium as number) >= 1 &&
    (premium as number) <= 3
  );
}

/**
 * v2 格式的 global 字段清洗（P2-17）：丢非法条目，超上限保留最后 N 条。
 * 返回三态信息，让调用方能像 MatchStore/DeckLibrary 一样区分
 * 「根形状坏」（shapeBroken：global 不是纯对象）与「元素级坏」（dropped > 0），
 * 而不是把两者都当成「空档案 / 精简档案」静默接受。
 */
function sanitizeGlobalCards(raw: unknown): {
  map: Map<string, number>;
  shapeBroken: boolean;
  dropped: number;
  total: number;
} {
  const out = new Map<string, number>();
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { map: out, shapeBroken: true, dropped: 0, total: 0 };
  }
  const entries = Object.entries(raw);
  let dropped = 0;
  for (const [dbfId, premium] of entries.slice(-MAX_QUALITY_ENTRIES)) {
    if (!validQualityEntry(dbfId, premium)) {
      dropped++;
      continue;
    }
    out.set(dbfId, premium);
  }
  return { map: out, shapeBroken: false, dropped, total: entries.length };
}

/** 旧 per-deck 格式迁移：合并所有卡组的档案，同 dbf 取最高品质（宁可保守多显示） */
function migrateLegacyQualityData(raw: Record<string, unknown>): Map<string, number> {
  const out = new Map<string, number>();
  for (const [deckKey, cards] of Object.entries(raw)) {
    if (
      !deckKey ||
      deckKey.length > 20_000 ||
      !cards ||
      typeof cards !== 'object' ||
      Array.isArray(cards)
    ) {
      continue;
    }
    for (const [dbfId, premium] of Object.entries(cards)) {
      if (!validQualityEntry(dbfId, premium)) continue;
      if ((out.get(dbfId) ?? 0) < premium) out.set(dbfId, premium);
    }
  }
  while (out.size > MAX_QUALITY_ENTRIES) out.delete(out.keys().next().value!);
  return out;
}

/** 全局品质档案（dbfId → 最高 premium）；deckKey 参数仅为 API 兼容保留 */
export class QualityStore {
  private global = new Map<string, number>();
  private dirty = false;
  private persistTimer: ReturnType<typeof setTimeout> | null = null;
  private persistDebounceMs: number;
  /** 读失败后内存可能是空档案；品质可再学习，但绝不能用空档案覆盖用户积累。 */
  private loadFailed = false;
  /** 读到未知/未来版本：生命周期内禁止写盘，避免用 v2 空档案覆盖新格式。 */
  private futureVersion = false;
  private persistRetries = 0;
  private persistWarned = false;
  private issueList: StoreIssue[] = [];

  constructor(
    private file?: string,
    opts?: { persistDebounceMs?: number },
  ) {
    this.persistDebounceMs = opts?.persistDebounceMs ?? 250;
    if (!file) return;
    cleanupStaleTempFiles(path.dirname(file), { baseName: path.basename(file) });
    // 根不是对象（null / 数组 / 半截 JSON）时回退空对象并备份坏文件；备份失败则本生命周期禁写（D-09）
    const raw = readJsonObjectSafe<Record<string, unknown>>(
      file,
      {},
      (error) => {
        this.loadFailed = true;
        this.noteIssue({
          kind: 'read-error',
          detail: error instanceof Error ? error.message : String(error),
        });
      },
      {
        onCorrupt: (info) => {
          if (!info.backup) this.loadFailed = true;
          this.noteIssue({
            kind: 'corrupt',
            ...(info.backup ? { backup: path.basename(info.backup) } : {}),
          });
        },
      },
    );
    if (typeof raw.version === 'number') {
      // 版本化格式：只认识 v2。未知（更新）版本从空档案开始、标 futureVersion，
      // 避免降级运行时学到品质后用 v2 空档案覆盖新格式文件。
      if (raw.version === QUALITY_FILE_VERSION) this.loadGlobal(raw.global);
      else this.futureVersion = true;
      return;
    }
    // 旧格式：迁移合并进全局档案；有迁移内容时标脏，尽快以 v2 格式重写落盘
    this.global = migrateLegacyQualityData(raw);
    if (this.global.size) {
      this.dirty = true;
      this.scheduleSave();
    }
  }

  /**
   * 合并视图：返回全局档案（dbfId → premium）的投影快照。
   * 消费方只应用命中卡组条目的 dbf，因此"改一张卡 → 新 deckKey"不再丢档案。
   * 空 deckKey（无活跃卡组）与空档案返回 undefined，语义与旧 API 一致。
   */
  get(deckKey: string): Record<string, number> | undefined {
    if (!deckKey || this.global.size === 0) return undefined;
    return Object.fromEntries(this.global);
  }

  /** 记录品质（全局只升不降），返回是否有变化；空 deckKey（无活跃卡组）不学习 */
  set(deckKey: string, dbfId: number, premium: number): boolean {
    if (
      !deckKey ||
      deckKey.length > 20_000 ||
      !Number.isInteger(dbfId) ||
      dbfId <= 0 ||
      !Number.isInteger(premium) ||
      premium < 1 ||
      premium > 3
    ) {
      return false;
    }
    const k = String(dbfId);
    if ((this.global.get(k) ?? 0) >= premium) return false;
    if (!this.global.has(k) && this.global.size >= MAX_QUALITY_ENTRIES) {
      this.global.delete(this.global.keys().next().value!);
    }
    this.global.set(k, premium);
    this.dirty = true;
    // 上一轮已放弃后的新学习：重置重试预算
    if (this.persistWarned) {
      this.persistRetries = 0;
      this.persistWarned = false;
    }
    this.scheduleSave();
    return true;
  }

  /**
   * v2 的真实数据全在 raw.global 里，此前它坏掉既不备份也不透出，
   * 下一次 set() 就把清零 / 精简后的档案原子写回，几千张卡的积累无声消失（P2-17）。
   * 现在与根形状损坏同一套三态：先备份（保护先于破坏，M-01 口径），
   * 备份成功才允许后续覆盖；备份失败即本生命周期拒写，两种情况都进 issues()。
   */
  private loadGlobal(rawGlobal: unknown): void {
    const parsed = sanitizeGlobalCards(rawGlobal);
    this.global = parsed.map;
    if (!parsed.shapeBroken && parsed.dropped === 0) return;
    const backup = this.copyCorrupt();
    if (!backup) this.loadFailed = true;
    this.noteIssue({
      kind: 'corrupt',
      ...(backup ? { backup: path.basename(backup) } : {}),
      ...(parsed.shapeBroken ? {} : { dropped: parsed.dropped, total: parsed.total }),
    });
  }

  /**
   * 复制备份原档（原文件原位保留，直到后续原子写覆盖它）；成功返回备份路径。
   * 与 fsSafe 的元素级损坏备份同名同轮转规则（.corrupt-<ts>，保留最新 CORRUPT_BACKUP_KEEP 份）。
   */
  private copyCorrupt(): string | undefined {
    const file = this.file;
    if (!file) return undefined;
    try {
      if (!fs.existsSync(file)) return undefined;
      const dest = `${file}.corrupt-${Date.now()}`;
      fs.copyFileSync(file, dest);
      pruneCorruptBackups(file);
      return dest;
    } catch {
      // 没有可恢复副本时绝不覆盖用户积累。
      return undefined;
    }
  }

  private noteIssue(issue: Omit<StoreIssue, 'store' | 'ts'>): void {
    this.issueList = this.issueList.filter((item) => item.kind !== issue.kind);
    this.issueList.push({ store: 'quality', ts: Date.now(), ...issue });
  }

  /** 本次启动以来的档案问题；供状态页透出 */
  issues(): StoreIssue[] {
    return this.issueList.map((item) => ({ ...item }));
  }

  private persistBlocked(): boolean {
    return this.loadFailed || this.futureVersion || !this.file;
  }

  private scheduleSave(): void {
    // 读失败 / 未来版本：品质可再学习，但绝不能覆盖用户积累或新格式文件
    if (this.persistBlocked() || this.persistTimer) return;
    if (this.persistDebounceMs <= 0) {
      this.flush();
      return;
    }
    this.persistTimer = setTimeout(() => {
      this.persistTimer = null;
      this.flush();
    }, this.persistDebounceMs);
    this.persistTimer.unref?.();
  }

  private schedulePersistRetry(): void {
    if (this.persistBlocked() || this.persistTimer) return;
    const delay =
      this.persistDebounceMs <= 0 ? 0 : this.persistDebounceMs * 2 ** (this.persistRetries - 1);
    if (delay <= 0) {
      this.flush();
      return;
    }
    this.persistTimer = setTimeout(() => {
      this.persistTimer = null;
      this.flush();
    }, delay);
    this.persistTimer.unref?.();
  }

  /** 成功或无需写盘返回 true；有脏数据却写不出返回 false（备份须据此中止）。 */
  flush(): boolean {
    if (this.persistTimer) {
      clearTimeout(this.persistTimer);
      this.persistTimer = null;
    }
    if (!this.dirty) return true;
    // 读失败 / 未来版本：品质可再学习，但绝不能覆盖用户积累或新格式文件
    if (this.persistBlocked()) return false;
    try {
      writeJsonAtomic(this.file!, {
        version: QUALITY_FILE_VERSION,
        global: Object.fromEntries(this.global),
      });
      this.dirty = false;
      this.persistRetries = 0;
      this.persistWarned = false;
      return true;
    } catch (err) {
      this.persistRetries += 1;
      if (this.persistRetries < QUALITY_PERSIST_MAX_RETRIES) {
        this.schedulePersistRetry();
      } else if (!this.persistWarned) {
        this.persistWarned = true;
        this.noteIssue({
          kind: 'persist-failed',
          detail: err instanceof Error ? err.message : String(err),
        });
        console.warn('[quality] persist failed after retries', err);
      }
      return false;
    }
  }

  dispose(): void {
    this.flush();
  }
}
