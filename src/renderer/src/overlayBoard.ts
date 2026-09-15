/**
 * 战场部件：关键牌竖条（双方各一条）+ 奥秘候选浮窗。
 *
 * 为什么从面板里搬出来：这两段说的都是「战场上某个位置的事」，留在记牌器面板里
 * 就得让人在面板与战场之间来回找、自己把两边对上。搬到对应一侧后，看哪儿说哪儿。
 *
 * 三条硬约束（与 overlayConstructed/ui.ts 同规矩）：
 *   · 节点缺失（旧 HTML / 独立面板窗）一律静默跳过，绝不抛；
 *   · 图标走 `<use href="#i-x">`，五类靠**形状**区分，颜色只是副通道（FINAL-SPEC §4.1）；
 *   · 落位与尺寸全在 CSS（vh + em），本模块只写内容、`--gc` 与卡图背景。
 *
 * 这三个宿主都不在 `.panel` 里且 CSS 写死 `pointer-events: none`
 * （overlayFrame.updateIgnoreAt 靠 elementFromPoint 判穿透，可命中就会吞掉游戏点击），
 * 所以这里不挂任何点击 / tooltip —— 信息必须在卡面上直接看得见。
 */

import { currentState as liveState } from './shared/context.js';
import { fmt, fmtOr, t } from './shared/i18n.js';
import { contentFp } from './shared/schedule.js';
import { hsArtTileCss } from './shared/dom.js';
import { buildCardRow, type CardRowStyle } from './shared/cardRow.js';
import { addMarks, icon } from './overlayConstructed/ui.js';
import type {
  EffectVM,
  GameChangerReason,
  GameChangerVM,
  GameChangersVM,
  SecretVM,
} from '../../shared/types.js';

type Side = 'mine' | 'opp';

const GC_HOST_ID: Readonly<Record<Side, string>> = { mine: 'gc-mine', opp: 'gc-opp' };
const SECRET_HOST_ID = 'secret-cands';

/**
 * 五类 → 图标。reason 口径单源是 src/main/gameChangers.ts：
 * quest←QUEST/QUESTLINE/SIDEQUEST，location←场上地标，titan←TITAN/COLOSSAL，
 * objective←OBJECTIVE/START_OF_GAME，legendary←仍在场的传说随从。
 * 面板（overlayHud.gameChangersSection）也吃这张表，免得两处各画各的。
 */
export const GC_REASON_ICON: Readonly<Record<GameChangerReason, string>> = {
  quest: 'i-quest',
  location: 'i-pin',
  legendary: 'i-star-f',
  titan: 'i-titan',
  objective: 'i-target',
};

/** 五类 → `--gc` rgb 三元组。quest 与 legendary 故意同色：区分它们的是图标，不是颜色。 */
const GC_REASON_RGB: Readonly<Record<GameChangerReason, string>> = {
  quest: '224,161,58',
  location: '75,191,176',
  legendary: '224,161,58',
  titan: '154,91,201',
  objective: '59,141,224',
};

/** 与 overlay.ts 的 ROW_STYLE 同口径（那份未导出）；奥秘候选无品质字段，title 实际不触发 */
const ROW_STYLE: CardRowStyle = {
  rowClass: 'row',
  premiumNameTitle: (name, quality) =>
    fmtOr('overlay.premiumName', '{name} ({quality})', { name, quality }),
};

/** 内容指纹：这三块每次 state 回推都会被调用，内容没变就不重建（卡图背景不必重设） */
const lastFp: Record<string, string> = { mine: '', opp: '', secrets: '' };

/**
 * 进度 / 剩余次数只存在于 EffectsVM —— GameChangerVM 只有 cardId/name/cost/reason。
 * 任务与地标的关键牌本来就是 gameChangersFrom 从同侧 effects 复制出来的，
 * 按「同侧 + cardId」找回去是精确匹配，不会把对手的任务进度画到我方卡上。
 */
function effectOf(side: Side, cardId: string): EffectVM | undefined {
  const list = side === 'mine' ? liveState()?.effects?.mine : liveState()?.effects?.opp;
  return list?.find((e) => e.cardId === cardId);
}

/** 有分母才算进度：total 缺失 / 为 0 时宁可不画条，也不要拿一条空槽冒充「刚开始」 */
function progressOf(fx: EffectVM | undefined): { done: number; total: number } | null {
  const total = fx?.total ?? 0;
  if (!Number.isFinite(total) || total <= 0) return null;
  const progress = fx?.progress ?? 0;
  return { done: Number.isFinite(progress) ? progress : 0, total };
}

/** 关键牌卡片：`.shade` / `.gc-head`（图标 + 类名 + 进度或次数）/ `.gc-name` / `.gc-bar > i` */
function buildKeyCard(side: Side, vm: GameChangerVM): HTMLElement {
  const card = document.createElement('div');
  card.className = 'gc-card';
  card.style.setProperty('--gc', GC_REASON_RGB[vm.reason]);
  card.style.backgroundImage = hsArtTileCss(vm.cardId);

  const shade = document.createElement('div');
  shade.className = 'shade';

  const head = document.createElement('div');
  head.className = 'gc-head';
  head.append(icon(GC_REASON_ICON[vm.reason]));
  const label = document.createElement('span');
  label.textContent = t(`overlay.gameChanger.${vm.reason}`);
  head.append(label);

  const fx = effectOf(side, vm.cardId);
  // 任务 / 泰坦看进度，地标看剩余次数（次数没有就退回冷却）；两者共用右端的 <em>
  const prog = vm.reason === 'quest' || vm.reason === 'titan' ? progressOf(fx) : null;
  let emText = '';
  if (prog) {
    // 条已经把「进度」这件事说清楚了，<em> 只留最省地方的分数式
    emText = `${prog.done}/${prog.total}`;
  } else if (vm.reason === 'location') {
    emText =
      fx?.uses != null
        ? fmt('overlay.locationUses', { n: fx.uses })
        : fx?.cooldown != null
          ? fmt('overlay.locationCooldown', { n: fx.cooldown })
          : '';
  }
  if (emText) {
    const em = document.createElement('em');
    em.textContent = emText;
    head.append(em);
  }

  const name = document.createElement('div');
  name.className = 'gc-name';
  name.textContent = vm.name;

  card.append(shade, head, name);

  if (prog) {
    const bar = document.createElement('div');
    bar.className = 'gc-bar';
    const fill = document.createElement('i');
    // 超额完成（进度回合内冲过头）夹到 100%，否则填充会溢出圆角槽
    const pct = Math.max(0, Math.min(1, prog.done / prog.total)) * 100;
    fill.style.width = `${Math.round(pct)}%`;
    bar.append(fill);
    card.append(bar);
  }
  return card;
}

/**
 * 单侧竖条：内容没变就整段跳过；隐藏时连同指纹一起清，下次显示必然重建。
 *
 * 这份指纹是本块**唯一**的节流闸（调用方不得再套一层外层指纹）：进度 / 剩余次数 /
 * 冷却只存在于 `state.effects`，`GameChangerVM` 里一个都没有——任何只看 gameChangers
 * 的外层指纹都会把「任务进度 2/5 → 3/5」判成「没变」，让竖条整局停在第一次的值。
 */
function renderKeyCardSide(side: Side, list: readonly GameChangerVM[], on: boolean): void {
  const host = document.getElementById(GC_HOST_ID[side]);
  if (!host) return;
  const show = on && list.length > 0;
  host.classList.toggle('hidden', !show);
  if (!show) {
    if (host.childElementCount) host.replaceChildren();
    lastFp[side] = '';
    return;
  }
  const fp = contentFp({
    lang: liveState()?.lang,
    cards: list.map((vm) => {
      const fx = effectOf(side, vm.cardId);
      return [vm.cardId, vm.name, vm.reason, fx?.progress, fx?.total, fx?.uses, fx?.cooldown];
    }),
  });
  if (fp === lastFp[side]) return;
  lastFp[side] = fp;
  host.replaceChildren(...list.map((vm) => buildKeyCard(side, vm)));
}

/**
 * 关键牌竖条（我方贴下半场、对手贴上半场）。
 * `show` 由调用方按「普通模式 + 局内 + showEffects + 全屏战场视图」一次算齐；
 * 为 false 时两条都收起 —— 专家模式下关键牌仍在面板里，不重复占战场。
 */
export function renderKeyCards(gc: GameChangersVM | null, show: boolean): void {
  renderKeyCardSide('mine', gc?.mine ?? [], show);
  renderKeyCardSide('opp', gc?.opp ?? [], show);
}

/**
 * 候选行：骨架复用 `.row.secret-row`，已排除走 buildCardRow 现成的 `excluded`
 * ——`.row.secret-row.excluded`（压暗 + 灰度 + 删除线）在 overlay.css / tokens.css 里
 * 都没有 `.panel` 限定，浮窗里直接就能用，不必另造一套同义类名。
 */
function buildSecretRow(c: SecretVM['candidates'][number]): HTMLElement {
  const row = buildCardRow(ROW_STYLE, {
    cost: c.cost,
    name: c.name,
    right: '',
    cardId: c.cardId,
    excluded: !c.possible,
  });
  row.classList.add('secret-row');
  // 手动排除与自动排除表现不同（CSS 给 .manual 的名字后缀一个 ↺）：谁排的必须能看出来
  if (c.manual) row.classList.add('manual');
  return row;
}

/**
 * 奥秘候选浮窗。已排除的候选**留在原地**压暗，不从列表里移除：
 * 「排除了什么」和「还剩什么」一样有用，而且位置本身就是用户的记忆锚点，
 * 抽走一行会让整列上移、让人对错行。
 */
export function renderSecretCandidates(sec: SecretVM | null, on: boolean): void {
  const host = document.getElementById(SECRET_HOST_ID);
  if (!host) return;
  const known = sec?.known ?? [];
  const candidates = sec?.candidates ?? [];
  // count 是对手场上仍未破的奥秘数：为 0 说明候选池只是残留，没有东西要猜了
  const show = on && (sec?.count ?? 0) > 0 && (known.length > 0 || candidates.length > 0);
  host.classList.toggle('hidden', !show);
  if (!show) {
    if (host.childElementCount) host.replaceChildren();
    lastFp.secrets = '';
    return;
  }
  const fp = contentFp({
    lang: liveState()?.lang,
    count: sec?.count,
    known: known.map((k) => [k.cardId, k.name, k.cost]),
    candidates: candidates.map((c) => [c.cardId, c.name, c.cost, c.possible, c.manual]),
  });
  if (fp === lastFp.secrets) return;
  lastFp.secrets = fp;

  const rows: HTMLElement[] = [];
  // 身份已确认的（我方奥秘被偷等）排在最前：它们是事实，不参与「还剩谁」的猜测
  for (const k of known) {
    const row = buildCardRow(ROW_STYLE, {
      cost: k.cost,
      name: k.name,
      right: '',
      cardId: k.cardId,
    });
    row.classList.add('secret-row', 'secret-known');
    addMarks(row, ['i-ok-f']);
    rows.push(row);
  }
  // 候选保持 VM 给的顺序（不把已排除的沉底）—— 见函数头：位置是锚点
  for (const c of candidates) rows.push(buildSecretRow(c));
  host.replaceChildren(...rows);
}
