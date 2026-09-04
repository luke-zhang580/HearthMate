/**
 * 奥秘助手：候选池的手动排除状态与 SecretVM。触发/排除的事件处理在 trackerCs。
 */
import type { CardsDb, CardPoolFormat } from './cards';
import {
  normalizeSecretId,
  secretIdsFromRelatedCards,
  secretSourceEliminations,
  secretTriggerInfo,
} from './hs/secrets';
import type { ConstructedSession } from './gameSession';
import type { SecretCardVM, SecretVM } from './types';

export interface SecretHost {
  cs: ConstructedSession;
  cardsDb: CardsDb;
  classOfPlayer(pid: number): string | undefined;
  resolveOppPid(candidates?: number[]): number;
  constructedFormat(): CardPoolFormat;
  onChange(): void;
}

export class SecretOps {
  constructor(private readonly host: SecretHost) {}

  private get cs() {
    return this.host.cs;
  }
  private get cardsDb() {
    return this.host.cardsDb;
  }
  private classOfPlayer(pid: number) {
    return this.host.classOfPlayer(pid);
  }
  private resolveOppPid(candidates?: number[]) {
    return this.host.resolveOppPid(candidates);
  }
  private constructedFormat() {
    return this.host.constructedFormat();
  }
  private onChange() {
    this.host.onChange();
  }

  /** 手动排除/恢复某个奥秘候选 */
  toggleSecret(cardId: string): void {
    const nid = normalizeSecretId(cardId);
    if (this.cs.secretManualExcluded.has(nid)) this.cs.secretManualExcluded.delete(nid);
    else this.cs.secretManualExcluded.add(nid);
    this.onChange();
  }

  secretVM(): SecretVM | null {
    if (this.cs.activeSecrets.size === 0) return null;
    const klass = this.classOfPlayer(this.resolveOppPid());
    const format = this.constructedFormat();
    const pool = klass ? this.cardsDb.secretsOfClass(klass, format) : [];
    const poolIds = pool.map((c) => c.id);
    // 身份已知的奥秘（被偷走的我方奥秘）不参与候选推断：
    // 其空排除集会让整池候选都显示"可能"，误导玩家。
    const sets = [...this.cs.activeSecrets.entries()]
      .filter(([eid]) => !this.cs.oppKnownSecrets.has(eid))
      .map(([eid, elim]) => {
        const creator = this.cs.secretCreators.get(eid);
        if (!creator) return elim;
        const allowed = secretIdsFromRelatedCards(this.cardsDb.relatedGroupsOf(creator).tokens);
        const extra = secretSourceEliminations(poolIds, allowed);
        if (!extra.length) return elim;
        const merged = new Set(elim);
        for (const id of extra) merged.add(id);
        return merged;
      });
    // 全部活跃奥秘身份已知时无候选可猜，只展示已确认行
    const candidates =
      sets.length === 0
        ? []
        : pool.map((c) => {
            const nid = normalizeSecretId(c.id);
            const eliminatedEverywhere = sets.every((s) => s.has(nid));
            const manual = this.cs.secretManualExcluded.has(nid);
            const info = secretTriggerInfo(nid);
            const vm: SecretCardVM = {
              cardId: c.id,
              name: c.name,
              cost: c.cost,
              possible: !manual && !eliminatedEverywhere,
            };
            if (info.triggers.length) vm.triggers = [...info.triggers];
            if (info.manualOnly) vm.manualOnly = true;
            if (info.conditional) vm.conditional = true;
            if (manual) vm.manual = true;
            return vm;
          });
    const known: { cardId: string; name: string; cost: number }[] = [];
    for (const cardId of this.cs.oppKnownSecrets.values()) {
      const card = this.cardsDb.get(cardId) ?? this.cardsDb.getByAlias(cardId);
      known.push({
        cardId,
        name: card?.name ?? cardId,
        cost: card?.cost ?? 0,
      });
    }
    return {
      count: this.cs.activeSecrets.size,
      candidates,
      ...(known.length > 0 ? { known } : {}),
    };
  }
}
