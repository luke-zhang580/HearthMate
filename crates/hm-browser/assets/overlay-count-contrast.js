(async () => {
  const frame = () => new Promise(requestAnimationFrame);
  const until = async predicate => {
    const start = performance.now();
    while (!predicate()) {
      if (performance.now() - start > 5000) throw Error('overlay count did not settle');
      await frame();
    }
  };
  await until(() => document.querySelector('#deck-panel .cnt-single') && document.querySelector('#deck-panel .cnt-multi'));
  const original = window.__HM_MOCK__.getState().settings;
  const catalog = (await (await fetch('/__mock/skin-catalog')).json()).builtins;
  const rgba = value => {
    if (!/^rgba?\(/.test(value)) throw Error('unsupported colour ' + value);
    const n = value.match(/[0-9.]+/g).map(Number);
    return [...n.slice(0, 3), n[3] ?? 1];
  };
  const over = (foreground, background) => foreground.slice(0, 3).map((v, i) => v * foreground[3] + background[i] * (1 - foreground[3]));
  const luminance = color => color.slice(0, 3).map(v => {
    v /= 255;
    return v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4;
  }).reduce((sum, v, i) => sum + v * [.2126, .7152, .0722][i], 0);
  const contrast = (foreground, background) => {
    const a = luminance(foreground), b = luminance(background);
    return (Math.max(a, b) + .05) / (Math.min(a, b) + .05);
  };
  const artImages = {};
  for (const value of [0, 255]) {
    const canvas = document.createElement('canvas');
    canvas.width = 256; canvas.height = 59;
    const ctx = canvas.getContext('2d');
    ctx.fillStyle = `rgb(${value} ${value} ${value})`;
    ctx.fillRect(0, 0, 256, 59);
    const image = new Image();
    image.src = canvas.toDataURL();
    await image.decode();
    artImages[value] = image.src;
  }
  const style = el => {
    const s = getComputedStyle(el);
    return {color: s.color, background: s.backgroundColor, image: s.backgroundImage, opacity: Number(s.opacity),
      width: s.width, origin: s.backgroundOrigin, size: s.backgroundSize, position: s.backgroundPosition};
  };
  const inside = (inner, outer) => inner.left >= outer.left - .1 && inner.right <= outer.right + .1 &&
    inner.top >= outer.top - .1 && inner.bottom <= outer.bottom + .1;
  const sample = (el, row, art) => {
    const rect = row.getBoundingClientRect(), shade = row.querySelector('.shade'), sr = shade.getBoundingClientRect();
    const rs = style(row), ss = style(shade), es = style(el);
    if (rs.opacity !== 1 || ss.opacity !== 1 || ss.background !== 'rgba(0, 0, 0, 0)' || es.image !== 'none' ||
      !ss.image.startsWith('linear-gradient(to left,') || rs.origin !== 'border-box' || rs.size !== 'auto 100%' ||
      rs.position !== '100% 50%' || el.parentElement !== row) throw Error('unmodelled count layers');
    const stops = [...ss.image.matchAll(/(rgba?[(][^)]+[)]) ([0-9.]+)(px|%)/g)].map(m => ({
      color: rgba(m[1]), position: Number(m[2]) * (m[3] === '%' ? sr.width / 100 : sr.width / parseFloat(ss.width))
    }));
    // 当前遮罩只有 alpha 渐变，RGB 恒定；拒绝以后未建模的变色渐变。
    if (stops.length !== 6 || stops.some(s => s.color.slice(0, 3).some((v, i) => v !== stops[0].color[i])))
      throw Error('unsupported shade stops ' + ss.image);
    const shadeAt = x => {
      const distance = sr.right - x;
      for (let i = 1; i < stops.length; i++) {
        const a = stops[i - 1], b = stops[i];
        if (distance <= b.position) {
          const t = Math.max(0, Math.min(1, (distance - a.position) / (b.position - a.position)));
          return a.color.map((v, j) => v + (b.color[j] - v) * t);
        }
      }
      return stops.at(-1).color;
    };
    const range = document.createRange();
    range.selectNodeContents(el);
    const textRect = range.getBoundingClientRect(), elementRect = el.getBoundingClientRect();
    // Range 含字体的行高留白，可能比胶囊高；检查整段文本在行内、水平在胶囊内。
    const fits = textRect.width > 0 && textRect.height > 0 && inside(textRect, rect) && inside(elementRect, rect) &&
      textRect.left >= elementRect.left - .1 && textRect.right <= elementRect.right + .1;
    const values = [];
    for (const x of [textRect.left + 1, (textRect.left + textRect.right) / 2, textRect.right - 1]) {
      for (const underlay of [[0, 0, 0], [255, 255, 255]]) {
        let background = over(rgba(rs.background), underlay);
        // 仅替换卡图输入；使用组件真实的 auto 100% / right center 与缩放后的遮罩站点。
        if (art !== null && x >= rect.right - rect.height * 256 / 59) background = [art, art, art];
        background = over(shadeAt(x), background);
        const own = over(rgba(es.background), background), paint = over(rgba(es.color), own);
        const visibleBackground = over([...own, es.opacity], background), visibleForeground = over([...paint, es.opacity], background);
        const ratio = contrast(visibleForeground, visibleBackground);
        if (!Number.isFinite(ratio)) throw Error('nonfinite count contrast');
        values.push({x, underlay, background: visibleBackground, foreground: visibleForeground, ratio});
      }
    }
    const minimum = Math.min(...values.map(v => v.ratio));
    return {text: el.textContent, elementClass: el.className, style: es, row: rs, shade: ss,
      geometry: {row: rect.toJSON(), shade: sr.toJSON(), element: elementRect.toJSON(), text: textRect.toJSON()},
      fits, minimum, pass: fits && minimum >= 4.5, values};
  };
  const variants = [['default', {}], ['dark-surface', {surfaceRgb: '55 45 35'}],
    ['light-surface', {surfaceRgb: '240 240 245'}], ['white-row', {rowRgb: '255 255 255'}], ['black-row', {rowRgb: '0 0 0'}]];
  const cases = [];
  for (const preset of catalog) for (const [variant, overlay] of variants) for (const opacity of [.4, 1]) {
    const settings = {...original, ...preset.patch, overlayOpacity: opacity, skinAdvancedJson: JSON.stringify({overlay})};
    const expected = await (await fetch('/__mock/skin-evaluate', {method: 'POST', headers: {'Content-Type': 'application/json'},
      body: JSON.stringify({settings, overlayOpacity: opacity, prefersLight: false, restoreSettings: null})})).json();
    if (!expected.valid) throw Error('invalid test skin ' + preset.id + '/' + variant);
    await window.__TAURI__.core.invoke('set_setting', {patch: settings});
    await until(() => ['--hm-surface-rgb', '--hm-row-rgb', '--hm-text'].every(
      key => document.documentElement.style.getPropertyValue(key).trim() === expected.overlay.cssVars[key].trim()));
    await frame(); await frame();
    const rows = ['.cnt-single', '.cnt-multi'].map(selector => document.querySelector('#deck-panel ' + selector).closest('.row'));
    for (const art of [null, 0, 255]) {
      for (const row of rows) row.style.backgroundImage = art === null ? 'none' : `url("${artImages[art]}")`;
      await frame();
      const samples = rows.map(row => sample(row.querySelector('.cnt'), row, art));
      cases.push({preset: preset.id, variant, opacity, art, minimum: Math.min(...samples.map(s => s.minimum)),
        pass: samples.every(s => s.pass), samples});
    }
  }
  return {pass: catalog.length > 0 && cases.length === catalog.length * 30 && cases.every(c => c.pass),
    method: 'Actual WASM count rows; controlled black/white/missing tile; computed shade and alpha at text left/centre/right; black/white bounds beneath row. Does not credit text shadows or assert arbitrary custom colours.',
    presets: catalog.map(p => p.id), caseCount: cases.length, cases};
})()
