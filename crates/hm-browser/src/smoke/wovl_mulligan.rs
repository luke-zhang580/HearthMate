//! 留牌舞台混合统计状态的真实布局回归：两项都没有的格只留格位、缺一项的格只出一行、没有建议文案的格徽章留同高占位，
//! 其余各格的统计块与首行仍水平对齐。

use std::path::Path;

use super::{raf_settle, resize, scenarios};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::J;

/// 每种格应有的统计行数（`None` = 不渲染统计块）与徽章是否隐藏。
fn expect(kind: &str) -> (Option<usize>, bool) {
    match kind {
        "none" => (None, false),
        "partial" => (Some(1), false),
        "noadvice" => (Some(2), true),
        _ => (Some(2), false),
    }
}

const KINDS: [&str; 4] = ["none", "partial", "noadvice", "keep"];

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
                            ['none', 'partial', 'noadvice', 'keep'].slice(0, {count}).map((kind, i) => ({{
                              cardId: 'MULL_ALIGN_' + i, name: kind, trusted: kind === 'keep',
                              tone: ({{ partial: 'mid', keep: 'keep' }})[kind] ?? null, lowSample: kind === 'partial',
                              advice: ({{ partial: {{ key: 'overlay.mullAdvMid' }}, keep: {{ key: 'overlay.mullAdvKeep' }} }})[kind]
                                ?? {{ raw: '' }},
                              keepPct: kind === 'none' ? null : 60, keepWr: kind === 'none' || kind === 'partial' ? null : 52,
                              keepText: {{ raw: kind === 'none' ? '' : '60%' }},
                              wrText: {{ raw: kind === 'none' || kind === 'partial' ? '' : '52%' }},
                              sample: kind === 'none' ? null : {{ raw: '样本 32.2k' }}
                            }})) }} }} }}))"#
                    )).await?;
                    raf_settle(tab, 100).await?;
                    let cells = tab.eval(r#"[...document.querySelectorAll('#mulligan-options .mulligan-card-widget')].map(el => {
                      const r = el.getBoundingClientRect();
                      const stats = el.querySelector('.mulligan-card-stats');
                      const badge = el.querySelector('.mulligan-card-badge');
                      const s = stats && stats.getBoundingClientRect();
                      return { width: r.width, kids: el.childElementCount,
                        stats: stats ? { top: s.top, lines: [...stats.querySelectorAll('.mulligan-stat')].map(n => n.getBoundingClientRect().top) } : null,
                        badgeHidden: !!badge && getComputedStyle(badge).visibility === 'hidden' };
                    })"#).await?;
                    let list = cells.items();
                    let shown: Vec<&J> = list
                        .iter()
                        .map(|c| c.get("stats"))
                        .filter(|s| !s.is_nullish())
                        .collect();
                    let aligned = shown.iter().all(|s| {
                        let first = shown[0];
                        (s.get("top").num() - first.get("top").num()).abs() <= 1.0
                            && (s.get("lines").idx(0).num() - first.get("lines").idx(0).num()).abs()
                                <= 1.0
                    });
                    let shapes = list.len() == count
                        && list.iter().zip(KINDS).all(|(cell, kind)| {
                            let (lines, badge_hidden) = expect(kind);
                            let stats = cell.get("stats");
                            cell.get("width").num() > 0.0
                                && match lines {
                                    None => cell.get("kids").num() == 0.0,
                                    Some(n) => {
                                        stats.get("lines").items().len() == n
                                            && cell.get("badgeHidden").truthy() == badge_hidden
                                    }
                                }
                        });
                    let case = format!("{width}×{height} {lang} {count} 张 ×{scale}");
                    if !aligned || !shapes {
                        bad.push(J::from(format!(
                            "留牌格形状或对齐错误（{case}）：{}",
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
