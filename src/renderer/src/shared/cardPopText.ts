/**
 * #card-pop 的文字模式。
 *
 * 卡牌模式与文字模式共用同一个宿主、定位函数和 hide 生命周期。宿主只由
 * createCardPop() 登记；调用方继续从 cardPop.ts 使用既有公开 API，不会创建第二个弹层。
 */
import { svgIcon } from './dom.js';

interface TextPopHost {
  pop: HTMLElement;
  position: (anchor: HTMLElement) => void;
  hide: () => void;
}

let textPopHost: TextPopHost | null = null;

/** 仅供 cardPop 控制器登记当前窗口唯一的弹层宿主。 */
export function registerTextPopHost(host: TextPopHost): void {
  textPopHost = host;
}

/** 文字模式骨架：`.pop-text`（`.t` 标题 + 调用方补的正文），宽 220 由 `.text-mode` 给。 */
function openTextPop(
  title: string,
  fill: (body: HTMLElement) => void,
  anchor?: HTMLElement | null,
): void {
  const host = textPopHost;
  if (!host) return;
  const pop = host.pop;
  pop.replaceChildren();
  pop.classList.remove('hidden', 'two-col', 'is-pinned', 'has-related');
  pop.classList.add('text-mode');

  const wrap = document.createElement('div');
  wrap.className = 'pop-text';
  if (title) {
    const head = document.createElement('div');
    head.className = 't';
    head.textContent = title;
    wrap.append(head);
  }
  fill(wrap);
  pop.append(wrap);
  if (anchor && document.contains(anchor)) host.position(anchor);
}

/** 模板一：纯文本（标题 + 正文段）。 */
export function showTextPop(title: string, body: string, anchor?: HTMLElement | null): void {
  openTextPop(
    title,
    (wrap) => {
      if (!body) return;
      const p = document.createElement('div');
      p.className = 'b';
      p.textContent = body;
      wrap.append(p);
    },
    anchor,
  );
}

/** 模板二：键值表（`.pop-tip .kv-tbl` 的 `.key` / `.val`）。 */
export function showKvPop(
  title: string,
  rows: readonly (readonly [string, string])[],
  anchor?: HTMLElement | null,
): void {
  openTextPop(
    title,
    (wrap) => {
      if (rows.length === 0) return;
      const tip = document.createElement('div');
      tip.className = 'pop-tip';
      const table = document.createElement('div');
      table.className = 'kv-tbl';
      for (const [keyText, valueText] of rows) {
        const key = document.createElement('span');
        key.className = 'key';
        key.textContent = keyText;
        const value = document.createElement('span');
        value.className = 'val';
        value.textContent = valueText;
        table.append(key, value);
      }
      tip.append(table);
      wrap.append(tip);
    },
    anchor,
  );
}

/** 模板三：图例列表（每行 14px 图标 + ≤10 字）。 */
export function showLegendPop(
  title: string,
  rows: readonly (readonly [string, string])[],
  anchor?: HTMLElement | null,
): void {
  openTextPop(
    title,
    (wrap) => {
      for (const [iconId, text] of rows) {
        const row = document.createElement('div');
        row.className = 'legend-row';
        row.append(svgIcon(iconId));
        const label = document.createElement('span');
        label.textContent = text;
        row.append(label);
        wrap.append(row);
      }
    },
    anchor,
  );
}

/** 收起文字模式；始终委托给同一个 cardPop 控制器。 */
export function hideTextPop(): void {
  textPopHost?.hide();
}
