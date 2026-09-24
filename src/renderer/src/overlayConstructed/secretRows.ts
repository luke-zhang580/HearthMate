/**
 * 奥秘候选行（IR-F-21：单源）。
 *
 * 专家模式对手面板里的奥秘助手（overlayHud.secretSection）与普通模式的贴屏奥秘浮窗
 * （overlayBoard.renderSecretCandidates）此前各写一套：触发 chip、「仅手动」态、乐观切换、
 * 行说明两处各抄一遍，浮窗那份已经漂移（没有触发 chip、已确认行没有说明、浮窗指纹不含
 * triggers / conditional / manualOnly，只改触发条件时浮窗不重建）。这里收成一份，两个出口只管
 * 「行放在哪、要不要右键大图」。
 *
 * 与 overlayConstructed/ui.ts 同规矩：只造节点、不读 state、不写设置；交互能力由调用方注入。
 */
import { t, fmt, tOr } from '../shared/i18n.js';
import { setTip } from '../ui/tip.js';
import type { CardRowOpts } from '../shared/cardRow.js';
import type { CardLiteVM, SecretCardVM } from '../../../shared/contract/index.js';
import { addMarks, icon, shape } from './ui.js';

/** 行构建要的外部能力：造卡牌行（各出口自己的卡图懒加载口径）+ 可选的交互 */
export interface SecretRowDeps {
  mkRow(opts: CardRowOpts): HTMLElement;
  /** 左键排除 / 恢复（IPC；失败时回滚本地乐观切换）。缺省 = 只渲染不交互 */
  toggleSecret?(cardId: string): Promise<unknown>;
  makeKeyboardClickable?(el: HTMLElement): void;
  /** 右键出大图：贴屏浮窗不在悬停委托容器里，只能靠右键（面板行由悬停委托出大图，不传） */
  showCardPop?(cardId: string, anchor: HTMLElement): void;
}

/**
 * 候选行的说明（锁定穿透下按住 Alt 可见）：会被哪些我方动作检验、是不是条件型 / 仅手动、
 * 已排除时是谁排的，末尾是操作提示。
 */
export function secretRowTip(c: SecretCardVM): string {
  const bits: string[] = [];
  if (c.manualOnly) {
    bits.push(t('overlay.secretManualOnly'));
  } else {
    const names = (c.triggers ?? []).map((tr) => tOr(`secretTrig.${tr}`, tr));
    if (names.length) bits.push(fmt('overlay.secretTrigHint', { list: names.join(' / ') }));
    if (c.conditional) bits.push(t('overlay.secretConditional'));
  }
  if (!c.possible) {
    bits.push(c.manual ? t('overlay.secretManualExcluded') : t('overlay.secretAutoExcluded'));
  }
  bits.push(t('overlay.secretHint'));
  return bits.join(' · ');
}

/** 触发提示 chip：会被哪些我方动作检验；条件型带「?」形状；仅手动带 i-undo */
function secretTrigChips(c: SecretCardVM): HTMLElement | null {
  const trigs = document.createElement('span');
  trigs.className = 'secret-trigs';
  if (c.manualOnly) {
    const chip = document.createElement('span');
    chip.className = 'secret-trig manual';
    chip.append(icon('i-undo'));
    trigs.append(chip);
  } else {
    for (const tr of c.triggers ?? []) {
      const chip = document.createElement('span');
      chip.className = 'secret-trig';
      chip.textContent = tOr(`secretTrig.${tr}`, tr);
      trigs.append(chip);
    }
    if (c.conditional) {
      const chip = document.createElement('span');
      chip.className = 'secret-trig cond';
      // 「?」是数据语义形状：走 .shape.unknown（CSS ::after），不写字符
      chip.append(shape('unknown'));
      trigs.append(chip);
    }
  }
  return trigs.childElementCount ? trigs : null;
}

function bindContextPop(row: HTMLElement, cardId: string, deps: SecretRowDeps): void {
  const show = deps.showCardPop;
  if (!show) return;
  row.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    e.stopPropagation();
    show(cardId, row);
  });
}

/**
 * 身份已确认的奥秘（我方奥秘被偷等）：通道 ① 左缘 2px ok 线（CSS）+ marks 槽 i-ok-f。
 * 只给右键大图、不能被点掉——「已经知道是什么」和「猜哪个」不是一回事。
 */
export function buildSecretKnownRow(k: CardLiteVM, deps: SecretRowDeps): HTMLElement {
  const row = deps.mkRow({ cost: k.cost, name: k.name, right: '', cardId: k.cardId });
  row.classList.add('secret-row', 'secret-known');
  addMarks(row, ['i-ok-f']);
  setTip(row, t('overlay.secretConfirmed'));
  bindContextPop(row, k.cardId, deps);
  return row;
}

/** 候选行：已排除走 buildCardRow 现成的 excluded（压暗 + 灰度 + 删除线），手动排除另挂 .manual */
export function buildSecretCandidateRow(c: SecretCardVM, deps: SecretRowDeps): HTMLElement {
  const row = deps.mkRow({
    cost: c.cost,
    name: c.name,
    right: '',
    cardId: c.cardId,
    excluded: !c.possible,
  });
  row.classList.add('secret-row');
  // 手动排除与自动排除表现不同（CSS 给 .manual 的名字后缀一个 ↺）：谁排的必须能看出来
  if (c.manual) row.classList.add('manual');
  if (c.manualOnly) row.classList.add('manual-only');
  const trigs = secretTrigChips(c);
  if (trigs) {
    const cnt = row.querySelector('.cnt');
    if (cnt) row.insertBefore(trigs, cnt);
    else row.append(trigs);
  }
  setTip(row, secretRowTip(c));
  const toggle = deps.toggleSecret;
  if (toggle) {
    deps.makeKeyboardClickable?.(row);
    row.addEventListener('click', (e) => {
      e.stopPropagation();
      // 乐观更新：点击即本地切换排除态，state 回推后以主进程结果为准重建
      row.classList.toggle('excluded');
      toggle(c.cardId).catch(() => {
        // IPC 失败不会有 state 回推：回滚，避免显示与主进程排除态背离
        row.classList.toggle('excluded');
      });
    });
  }
  bindContextPop(row, c.cardId, deps);
  return row;
}

/** 内容指纹用的候选切片：行构建读到的每个字段都在（触发 / 条件 / 仅手动漏了，浮窗就冻在旧内容上） */
export function secretCandidatesFpSlice(candidates: readonly SecretCardVM[]): unknown[] {
  return candidates.map((c) => [
    c.cardId,
    c.name,
    c.cost,
    c.possible,
    !!c.manual,
    !!c.manualOnly,
    !!c.conditional,
    c.triggers ?? [],
  ]);
}
