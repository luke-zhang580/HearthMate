/**
 * 战绩页的折线小图（段位曲线 UI-13 / 战棋 MMR 曲线 F1-04 共用一份）。
 *
 * svg 按 preserveAspectRatio="none" 铺满卡宽，线宽 non-scaling-stroke；末点圆与末点标注
 * 会被非等比缩放拉成椭圆 / 扁字，所以是 HTML 按百分比定位的兄弟节点（样式见 main.css
 * `.rank-spark*`）。文字替代写在外层 `.rank-spark-wrap`（role=img），svg 与点 / 标注对读屏隐藏。
 */

const SVG_NS = 'http://www.w3.org/2000/svg';

/**
 * 顶部留给末点标注的带（viewBox 单位，高 48）。标注一律放在它右下角那一截折线的**上方**：此前固定放在
 * 末点左上方、且顶端夹到 10——末点就是最高点、末段缓升时（MMR 连涨），标注被夹到末点**下方**，
 * 折线从「6506」字面上穿过（IR2-E-13）。数据改画在带下方，标注总放得进这条带。
 */
const LABEL_BAND = 14;
/** 标注横向可能盖住的末段宽度（viewBox 宽 320 的 30%，按最长的「Legend #1234」在窄卡上的宽度取） */
const LABEL_SPAN = 96;

/**
 * 画一条折线（至少两个值才有意义；一个值时画成一点）。
 * @param values 按时间顺序的数值（越大画得越高）
 * @param ariaLabel 整张图的文字替代
 * @param endLabel 末点标注；空串不画
 */
export function buildSparkline(
  values: readonly number[],
  ariaLabel: string,
  endLabel: string,
): HTMLElement {
  const min = Math.min(...values);
  const max = Math.max(...values);
  const span = Math.max(1, max - min);
  const w = 320;
  const h = 48;
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', `0 0 ${w} ${h}`);
  // 非等比铺满卡宽（UI-13）：原先按 meet 等比缩放，宽屏只占中间三分之一
  svg.setAttribute('preserveAspectRatio', 'none');
  svg.setAttribute('class', 'rank-spark');
  svg.setAttribute('aria-hidden', 'true');
  const steps = Math.max(1, values.length - 1);
  const coords = values.map((v, i) => ({
    x: (i / steps) * (w - 4) + 2,
    y: h - 4 - ((v - min) / span) * (h - 4 - LABEL_BAND),
  }));
  const pts = coords.map((c) => `${c.x.toFixed(1)},${c.y.toFixed(1)}`);
  // 折线下 12% 面积（§5.5）：首尾垂到底边闭合
  const area = document.createElementNS(SVG_NS, 'polygon');
  area.setAttribute('class', 'area');
  area.setAttribute(
    'points',
    [
      `${coords[0]!.x.toFixed(1)},${h}`,
      ...pts,
      `${coords[coords.length - 1]!.x.toFixed(1)},${h}`,
    ].join(' '),
  );
  svg.append(area);
  const poly = document.createElementNS(SVG_NS, 'polyline');
  poly.setAttribute('points', pts.join(' '));
  // 线宽不随非等比缩放变形（CSS 里也写了，属性兜底给不吃该 CSS 的宿主）
  poly.setAttribute('vector-effect', 'non-scaling-stroke');
  svg.append(poly);
  const wrap = document.createElement('div');
  wrap.className = 'rank-spark-wrap';
  // 文字替代（UI-17）：svg 与点 / 标注对读屏隐藏，只念这一句
  wrap.setAttribute('role', 'img');
  wrap.setAttribute('aria-label', ariaLabel);
  wrap.append(svg);
  // 末点 4px 圆 + 标注（§5.5）：HTML 按百分比定位，不跟着 svg 被拉成椭圆 / 扁字
  const last = coords[coords.length - 1]!;
  const pct = (v: number, of: number): string => `${((v / of) * 100).toFixed(2)}%`;
  const dot = document.createElement('span');
  dot.className = 'rank-spark-dot';
  dot.setAttribute('aria-hidden', 'true');
  dot.style.left = pct(last.x, w);
  dot.style.top = pct(last.y, h);
  wrap.append(dot);
  if (endLabel) {
    const text = document.createElement('span');
    text.className = 'rank-spark-label';
    text.setAttribute('aria-hidden', 'true');
    // 标注右缘贴末点左侧、底边落在它横向跨度内（末段 LABEL_SPAN）最高那个点之上 2 个单位：
    // 这一截折线整段都在标注下面，缓升 / 陡升 / 下跌都不相交（IR2-E-13）
    const peak = Math.min(...coords.filter((c) => c.x >= last.x - LABEL_SPAN).map((c) => c.y));
    text.style.left = pct(last.x - 4, w);
    text.style.top = pct(peak - 2, h);
    text.textContent = endLabel;
    wrap.append(text);
  }
  return wrap;
}
