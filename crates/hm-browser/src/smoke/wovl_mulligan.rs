//! 留牌舞台混合统计状态的真实布局回归：隐藏聚合徽章时仍需为徽章行保留空间。

use std::path::Path;

use super::{raf_settle, resize, scenarios};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::J;

pub(super) async fn alignment(tab: &Tab, repo: &Path) -> R<J> {
    let dicts = jobj! {
        "zh-CN" => scenarios::load_json(repo, "locales/zh-CN.json")?,
        "en-US" => scenarios::load_json(repo, "locales/en-US.json")?,
    };
    tab.eval(&format!(
        "window.__hmMulliganDicts = {}",
        dicts.to_compact()
    ))
    .await?;
    let mut rows = Vec::new();
    let mut bad = Vec::new();
    for (width, height) in [(1920, 1080), (1280, 800)] {
        resize(tab, width, height).await?;
        for lang in ["zh-CN", "en-US"] {
            for count in [3, 4] {
                for scale in [0.8, 1.4] {
                    tab.eval(&format!(
                        r#"window.__hmPush(s => ({{ ...s, lang: '{lang}', i18n: window.__hmMulliganDicts['{lang}'],
                          settings: {{ ...s.settings, lang: '{lang}', overlayFontScale: {scale}, overlayScale: 1 }},
                          overlay: {{ ...s.overlay, mulligan: {{ withHead: true, cards:
                            ['none', 'aggregate', 'low', 'keep'].slice(0, {count}).map((kind, i) => ({{
                              cardId: 'MULL_ALIGN_' + i, name: kind, trusted: kind === 'keep',
                              tone: kind === 'keep' ? 'keep' : null, lowSample: kind === 'aggregate' || kind === 'low',
                              advice: {{ key: ({{ none: 'overlay.mullNoData', aggregate: 'overlay.mullAggregate',
                                low: 'overlay.mullLowSample', keep: 'overlay.mullAdvKeep' }})[kind] }},
                              keepPct: kind === 'none' ? null : 60, keepWr: kind === 'none' ? null : 52,
                              keepText: {{ raw: kind === 'none' ? '—' : '60%' }},
                              wrText: {{ raw: kind === 'none' ? '—' : '52%' }},
                              sample: kind === 'none' ? null : {{ raw: '样本 32.2k' }}
                            }})) }} }} }}))"#
                    )).await?;
                    raf_settle(tab, 100).await?;
                    let cells = tab.eval(r#"[...document.querySelectorAll('#mulligan-options .mulligan-card-widget')].map(el => {
                      const stats = el.querySelector('.mulligan-card-stats');
                      const r = stats.getBoundingClientRect();
                      const badge = el.querySelector('.mulligan-card-badge');
                      return { top: r.top, bottom: r.bottom, width: r.width,
                        lines: [...stats.querySelectorAll('.mulligan-stat')].map(n => n.getBoundingClientRect().top),
                        badgeHidden: !!badge && getComputedStyle(badge).visibility === 'hidden' };
                    })"#).await?;
                    let list = cells.items();
                    let aligned = list.len() == count
                        && list.iter().all(|cell| {
                            let first = &list[0];
                            cell.get("width").num() > 0.0
                                && (cell.get("top").num() - first.get("top").num()).abs() <= 1.0
                                && (cell.get("bottom").num() - first.get("bottom").num()).abs()
                                    <= 1.0
                                && cell.get("lines").items().len() == 2
                                && cell
                                    .get("lines")
                                    .items()
                                    .iter()
                                    .zip(first.get("lines").items())
                                    .all(|(a, b)| (a.num() - b.num()).abs() <= 1.0)
                        });
                    let hidden = list
                        .iter()
                        .enumerate()
                        .all(|(i, cell)| cell.get("badgeHidden").truthy() == (i == 1));
                    let case = format!("{width}×{height} {lang} {count} 张 ×{scale}");
                    if !aligned || !hidden {
                        bad.push(J::from(format!(
                            "留牌统计未对齐或聚合徽章显隐错误（{case}）：{}",
                            cells.to_compact()
                        )));
                    }
                    rows.push(jobj! { "case" => case, "aligned" => aligned, "cells" => cells });
                }
            }
        }
    }
    Ok(jobj! { "rows" => J::Arr(rows), "bad" => J::Arr(bad) })
}
