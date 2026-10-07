//! M-10 分享图（对照 `src/renderer/src/appMatches/share.ts`）：离屏 canvas 绘制 900×500（逻辑像素）
//! 战绩卡，按 [`SHARE_SCALE`] 倍出图（UI-20：1x 在高分屏与聊天软件缩略图里发糊）。
//!
//! 口径逐项照 TS：只画摘要（全量口径，IR2-A-01）；场次 / 胜率 / 分职业 / 月度趋势只算非战棋局，有战棋局时
//! 右上另起一块写场均名次 + 前四率（只打 Duo 时写前二率，IR-H2-04）；只有战棋局时下半幅换成英雄榜与名次墙
//! （IR2-E-22）；调色板与字体栈读 `:root` 的 `--hm-*` 变量，读不到回退硬编码值（§5.5）。
//!
//! 绘制写在 [`Canvas2d`] 抽象上：生产走 [`JsCanvas`]（`CanvasRenderingContext2d` 不在 web-sys 已开特性里，
//! 经 Reflect 调方法），单测走记录型画布——与 TS 用例的假 context 同一思路，断言绘制序列而不出图。
//! 分享入口是战绩页页头的分享按钮（`pages::matches` 的页头 IO，WASM 批 2 接上）。

use hm_contract::types::{MatchSummary, MatchSummaryBg, MatchSummaryBgHero};
use wasm_bindgen::{JsCast, JsValue};

use super::{js_options, js_round, t_enum, to_fixed};
use crate::i18n::Tr;

/// 出图倍率：画布 ×2，坐标系仍按 900×500 写，倍率只在开头 `scale` 一次。
pub const SHARE_SCALE: f64 = 2.0;
/// 逻辑宽。
pub const SHARE_W: f64 = 900.0;
/// 逻辑高。
pub const SHARE_H: f64 = 500.0;

/// 系统字体栈回退（`--hm-font` 读不到时；与 TS `FONT_FALLBACK` 逐字相同）。
const FONT_FALLBACK: &str = "-apple-system, \"SF Pro Text\", \"Segoe UI Variable Text\", \"Segoe UI\", \"PingFang SC\", \"Microsoft YaHei UI\", sans-serif";

/// 分享图用到的 2D 绘图原语（`CanvasRenderingContext2D` 的子集）。
pub trait Canvas2d {
    fn scale(&mut self, x: f64, y: f64);
    fn set_fill_style(&mut self, style: &str);
    fn set_stroke_style(&mut self, style: &str);
    fn set_line_width(&mut self, width: f64);
    fn set_font(&mut self, font: &str);
    fn fill_rect(&mut self, x: f64, y: f64, w: f64, h: f64);
    fn stroke_rect(&mut self, x: f64, y: f64, w: f64, h: f64);
    fn fill_text(&mut self, text: &str, x: f64, y: f64);
    /// 按当前字体量字宽（px）；量不出时返回 NaN。
    fn measure_text(&mut self, text: &str) -> f64;
    fn begin_path(&mut self);
    fn move_to(&mut self, x: f64, y: f64);
    fn arc_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, r: f64);
    fn close_path(&mut self);
    fn fill(&mut self);
    fn stroke(&mut self);
}

/// 分享图调色板（§5.5）：底色 / 强调色跟随当前皮肤。
#[derive(Clone, Debug, PartialEq)]
pub struct SharePalette {
    pub accent: String,
    pub accent_dim: String,
    pub bg: String,
    pub panel: String,
    pub text: String,
    pub muted: String,
    pub track: String,
    pub ok: String,
    pub err: String,
}

impl SharePalette {
    /// 由「变量名 + 回退值 → 取值」构造（`sharePalette`）；`lookup` 读不到时应返回回退值。
    pub fn from_lookup(lookup: impl Fn(&str, &str) -> String) -> Self {
        Self {
            accent: lookup("--hm-accent", "#0a84ff"),
            accent_dim: lookup("--hm-accent-hover", "#409cff"),
            bg: lookup("--hm-base", "#1c1c1e"),
            panel: lookup("--hm-surface-1", "#2c2c2e"),
            text: lookup("--hm-text", "#f5f5f7"),
            muted: lookup("--hm-text-2", "rgba(255, 255, 255, 0.6)"),
            track: lookup("--hm-surface-3", "#3a3a3c"),
            ok: lookup("--hm-ok", "#30d158"),
            err: lookup("--hm-err", "#ff453a"),
        }
    }

    /// 全部取回退值（无 CSS / 测试环境）。
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "生产路径总按 `:root` 变量取色（`from_lookup`），全回退调色板只给单测的记录型画布用"
        )
    )]
    pub fn fallback() -> Self {
        Self::from_lookup(|_, fallback| fallback.to_owned())
    }
}

/// 胜率条颜色（UI-20，与 wrTone / §3.6 同阈值）：≥56 ok / <45 err / 其余 text-2（中档是「无结论」，不是强调）。
pub fn share_rate_color<'a>(rate: i64, ok: &'a str, err: &'a str, muted: &'a str) -> &'a str {
    if rate >= 56 {
        ok
    } else if rate < 45 {
        err
    } else {
        muted
    }
}

/// 绘制环境：调色板、字体栈、取词、日期格式化（生产按界面语言 `toLocaleDateString`）。
pub struct ShareEnv<'a> {
    pub palette: SharePalette,
    pub font: String,
    pub tr: Tr,
    pub fmt_date: &'a dyn Fn(i64) -> String,
}

impl ShareEnv<'_> {
    /// `${weight} ${size}px ${font}`（界面同源字体栈）。
    fn font(&self, size: u32, weight: u32) -> String {
        format!("{weight} {size}px {}", self.font)
    }
}

/// 战棋名次指标（`matchInsights.ts` 的 `BgPlaceHeadline`）：场均名次 + 前四率（Duo 为前二率）+ 样本局数。
#[derive(Clone, Debug, PartialEq)]
pub struct BgHeadline {
    pub avg: f64,
    /// 0–100 的整数百分比
    pub rate: i64,
    pub n: i64,
    pub duo: bool,
}

/// `bgPlaceHeadline`：有单人名次看单人（前四率），只打 Duo 时看 Duo（前二率）；都没有有名次的局返回 `None`。
pub fn bg_place_headline(
    solo: &MatchSummaryBg,
    duo: Option<&MatchSummaryBg>,
) -> Option<BgHeadline> {
    if solo.place_n > 0 {
        return Some(BgHeadline {
            avg: solo.place_sum as f64 / solo.place_n as f64,
            rate: js_round(solo.top4 as f64 / solo.place_n as f64 * 100.0) as i64,
            n: solo.place_n,
            duo: false,
        });
    }
    let duo = duo.filter(|d| d.place_n > 0)?;
    Some(BgHeadline {
        avg: duo.place_sum as f64 / duo.place_n as f64,
        rate: js_round(duo.top2.unwrap_or(0) as f64 / duo.place_n as f64 * 100.0) as i64,
        n: duo.place_n,
        duo: true,
    })
}

/// 战棋局总数（单人 + Duo，`summaryBgGames`）。
pub fn summary_bg_games(summary: &MatchSummary) -> i64 {
    summary.bg.games + summary.bg_duo.as_ref().map_or(0, |d| d.games)
}

/// 战棋块副行（`appMatches/charts.ts` 的 `bgHeadlineSub`）。
fn bg_headline_sub(tr: Tr, head: &BgHeadline) -> String {
    let rate = head.rate.to_string();
    let key = if head.duo {
        "matches.bgAvgSubDuo"
    } else {
        "matches.bgAvgSub"
    };
    tr.fmt_plural(key, head.n, &[("rate", rate.as_str())])
}

/// 胜负桶的胜率百分比整数（`round(w / (w + l) × 100)`，无决出局为 0）。
fn bucket_rate(w: i64, l: i64) -> i64 {
    if w + l > 0 {
        js_round(w as f64 / (w + l) as f64 * 100.0) as i64
    } else {
        0
    }
}

/// 圆角矩形路径（`roundRect`）。
fn round_rect(c: &mut impl Canvas2d, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let rr = r.min(w / 2.0).min(h / 2.0);
    c.begin_path();
    c.move_to(x + rr, y);
    c.arc_to(x + w, y, x + w, y + h, rr);
    c.arc_to(x + w, y + h, x, y + h, rr);
    c.arc_to(x, y + h, x, y, rr);
    c.arc_to(x, y, x + w, y, rr);
    c.close_path();
}

/// 按像素宽度截断，末尾省略号（`clipText`）；量不出宽度时原样返回。
pub fn clip_text(c: &mut impl Canvas2d, s: &str, max_w: f64) -> String {
    // `!(w > max)`：NaN 也原样返回
    if c.measure_text(s).partial_cmp(&max_w) != Some(std::cmp::Ordering::Greater) {
        return s.to_owned();
    }
    let mut cut: Vec<char> = s.chars().collect();
    while cut.len() > 1 {
        let candidate: String = cut.iter().collect::<String>() + "…";
        if c.measure_text(&candidate).partial_cmp(&max_w) != Some(std::cmp::Ordering::Greater) {
            break;
        }
        cut.pop();
    }
    cut.into_iter().collect::<String>() + "…"
}

/// 一块圆角面板（场次 / 胜率 / 战棋三块共用）。
fn panel_box(c: &mut impl Canvas2d, env: &ShareEnv, x: f64, w: f64) {
    c.set_fill_style(&env.palette.panel);
    round_rect(c, x, 120.0, w, 110.0, 10.0);
    c.fill();
    c.set_stroke_style(&env.palette.accent_dim);
    c.stroke();
}

/// 绘制整张分享图（`buildShareImageDataUrl` 的画布部分）。
pub fn draw_share_image(c: &mut impl Canvas2d, summary: &MatchSummary, env: &ShareEnv) {
    let tr = env.tr;
    let p = &env.palette;
    // 之后一律按逻辑像素画，倍率只在这里出现一次
    c.scale(SHARE_SCALE, SHARE_SCALE);

    // 背景 + 单线 1px 描边（原则 5 禁「双线框」，D1-20）
    c.set_fill_style(&p.bg);
    c.fill_rect(0.0, 0.0, SHARE_W, SHARE_H);
    c.set_stroke_style(&p.accent_dim);
    c.set_line_width(1.0);
    c.stroke_rect(12.5, 12.5, SHARE_W - 25.0, SHARE_H - 25.0);

    // 标题（§5.5：20/600）
    c.set_fill_style(&p.accent);
    c.set_font(&env.font(20, 600));
    c.fill_text("HearthMate", 48.0, 64.0);

    let (w, l, tied, total) = (summary.w, summary.l, summary.tied, summary.total);
    let rate = bucket_rate(w, l);
    let bg_games = summary_bg_games(summary);
    let head = bg_place_headline(&summary.bg, summary.bg_duo.as_ref());
    let bg_only = total == 0 && bg_games > 0;

    // 日期范围（§5.5：12）
    let range = match (summary.first_ts, summary.last_ts) {
        (Some(first), Some(last)) => {
            let (from, to) = ((env.fmt_date)(first), (env.fmt_date)(last));
            tr.fmt(
                "share.range",
                &[("from", from.as_str()), ("to", to.as_str())],
            )
        }
        _ => tr.t("share.noData")(),
    };
    c.set_fill_style(&p.muted);
    c.set_font(&env.font(12, 400));
    c.fill_text(&range, 48.0, 90.0);

    // 大数字：场次（有战棋局时场次不含战棋，标签如实写明，IR-H2-04）
    panel_box(c, env, 48.0, 240.0);
    c.set_fill_style(&p.muted);
    c.set_font(&env.font(14, 400));
    let games_label = if bg_games > 0 {
        tr.t("share.gamesExclBg")()
    } else {
        tr.t("share.games")()
    };
    c.fill_text(&games_label, 68.0, 148.0);
    c.set_fill_style(&p.text);
    c.set_font(&env.font(40, 600));
    let total_text = if bg_only {
        "—".to_owned()
    } else {
        total.to_string()
    };
    c.fill_text(&total_text, 68.0, 204.0);

    // 胜率
    panel_box(c, env, 308.0, 240.0);
    c.set_fill_style(&p.muted);
    c.set_font(&env.font(14, 400));
    c.fill_text(&tr.t("share.winrate")(), 328.0, 148.0);
    c.set_fill_style(&p.accent);
    c.set_font(&env.font(40, 600));
    let rate_text = if bg_only {
        "—".to_owned()
    } else {
        format!("{rate}%")
    };
    let rate_width = c.measure_text(&rate_text);
    c.fill_text(&rate_text, 328.0, 204.0);
    if !bg_only {
        c.set_fill_style(&p.muted);
        c.set_font(&env.font(14, 400));
        let record = if tied != 0 {
            format!("{w}-{l}-{tied}T")
        } else {
            format!("{w}-{l}")
        };
        c.fill_text(&record, 328.0 + rate_width + 16.0, 204.0);
    }

    // 战棋块：场均名次大数 + 前四率（Duo 前二率）· 样本局数；没有战棋局不画
    if bg_games > 0 {
        panel_box(c, env, 568.0, 284.0);
        c.set_fill_style(&p.muted);
        c.set_font(&env.font(14, 400));
        let label = if head.as_ref().is_some_and(|h| h.duo) {
            tr.t("share.bgDuo")()
        } else {
            tr.t("share.bg")()
        };
        c.fill_text(&label, 588.0, 148.0);
        c.set_fill_style(&p.text);
        c.set_font(&env.font(40, 600));
        let avg_text = head
            .as_ref()
            .map_or_else(|| "—".to_owned(), |h| to_fixed(h.avg, 1));
        let avg_width = c.measure_text(&avg_text);
        c.fill_text(&avg_text, 588.0, 204.0);
        if let Some(h) = &head {
            c.set_fill_style(&p.muted);
            c.set_font(&env.font(14, 400));
            c.fill_text(&bg_headline_sub(tr, h), 588.0 + avg_width + 16.0, 204.0);
        }
    }

    // 只有战棋局：下半幅换成战棋内容（IR2-E-22）；只读摘要的两个桶
    let lower = if head.as_ref().is_some_and(|h| h.duo) {
        summary.bg_duo.as_ref()
    } else {
        Some(&summary.bg)
    };
    if bg_only {
        if let Some(bucket) = lower {
            let duo = head.as_ref().is_some_and(|h| h.duo);
            draw_bg_lower_half(c, env, bucket, duo);
            return;
        }
    }

    draw_class_bars(c, env, summary);
    draw_month_trend(c, env, summary);
}

/// 分职业胜率前 5（按局数降序，同数保持摘要顺序）。
fn draw_class_bars(c: &mut impl Canvas2d, env: &ShareEnv, summary: &MatchSummary) {
    let tr = env.tr;
    let p = &env.palette;
    c.set_fill_style(&p.accent);
    c.set_font(&env.font(16, 600));
    c.fill_text(&tr.t("share.byClass")(), 48.0, 270.0);

    let mut classes: Vec<_> = summary.by_class.iter().collect();
    classes.sort_by_key(|a| std::cmp::Reverse(a.1.total));
    let mut y = 292.0;
    classes.truncate(5);
    for &(klass, bucket) in &classes {
        let rate = bucket_rate(bucket.w, bucket.l);
        let label = if klass == "_" {
            tr.t("misc.unknown")()
        } else {
            t_enum(tr, "class", Some(klass.as_str()))
        };
        c.set_fill_style(&p.text);
        c.set_font(&env.font(13, 400));
        c.fill_text(&label, 48.0, y + 12.0);
        // 条背景
        c.set_fill_style(&p.track);
        round_rect(c, 160.0, y, 280.0, 14.0, 4.0);
        c.fill();
        // 胜率填充
        if rate > 0 {
            c.set_fill_style(share_rate_color(rate, &p.ok, &p.err, &p.muted));
            round_rect(
                c,
                160.0,
                y,
                (280.0 * rate as f64 / 100.0).max(4.0),
                14.0,
                4.0,
            );
            c.fill();
        }
        c.set_fill_style(&p.muted);
        let (w, l, r) = (bucket.w.to_string(), bucket.l.to_string(), rate.to_string());
        let line = tr.fmt(
            "matches.barLine",
            &[("w", w.as_str()), ("l", l.as_str()), ("rate", r.as_str())],
        );
        c.fill_text(&line, 450.0, y + 12.0);
        y += 28.0;
    }
    if classes.is_empty() {
        c.set_fill_style(&p.muted);
        c.set_font(&env.font(13, 400));
        c.fill_text(&tr.t("share.noData")(), 48.0, y + 12.0);
    }
}

/// 月度趋势迷你条（最近 8 个月；柱高按局数，胜的部分按胜率自底向上填 ok 色）。
fn draw_month_trend(c: &mut impl Canvas2d, env: &ShareEnv, summary: &MatchSummary) {
    let tr = env.tr;
    let p = &env.palette;
    c.set_fill_style(&p.accent);
    c.set_font(&env.font(16, 600));
    c.fill_text(&tr.t("share.trend")(), 580.0, 270.0);

    let mut months: Vec<&String> = summary.months.keys().collect();
    months.sort();
    let skip = months.len().saturating_sub(8);
    let months: Vec<&String> = months.into_iter().skip(skip).collect();
    let max_n = months
        .iter()
        .filter_map(|k| summary.months.get(*k).map(|b| b.total))
        .max()
        .unwrap_or(0)
        .max(1);
    let (bar_w, gap, base_x, base_y, max_h) = (28.0, 10.0, 580.0, 430.0, 120.0);
    for (i, ym) in months.iter().enumerate() {
        let Some(bucket) = summary.months.get(*ym) else {
            continue;
        };
        let rate = bucket_rate(bucket.w, bucket.l);
        let h = js_round(bucket.total as f64 / max_n as f64 * max_h).max(6.0);
        let x = base_x + i as f64 * (bar_w + gap);
        c.set_fill_style(&p.track);
        round_rect(c, x, base_y - h, bar_w, h, 4.0);
        c.fill();
        let win_h = js_round(h * rate as f64 / 100.0);
        if win_h > 0.0 {
            c.set_fill_style(&p.ok);
            round_rect(c, x, base_y - win_h, bar_w, win_h, 4.0);
            c.fill();
        }
        c.set_fill_style(&p.muted);
        c.set_font(&env.font(11, 400));
        let label: String = ym.chars().skip(5).collect();
        c.fill_text(&label, x + 4.0, base_y + 16.0);
    }
    if months.is_empty() {
        c.set_fill_style(&p.muted);
        c.set_font(&env.font(13, 400));
        c.fill_text(&tr.t("share.noData")(), 580.0, 300.0);
    }
}

/// 只有战棋局时的下半幅（IR2-E-22）：左「英雄 · 前四率（Duo 前二率）」按局数取前 5，条长 = 该率、行尾写场均
/// 名次与率；右名次墙（单人 8 档 / Duo 4 档，胜线之后的名次标红，与战绩页名次墙同口径）。
fn draw_bg_lower_half(c: &mut impl Canvas2d, env: &ShareEnv, bucket: &MatchSummaryBg, duo: bool) {
    let tr = env.tr;
    let p = &env.palette;
    c.set_fill_style(&p.accent);
    c.set_font(&env.font(16, 600));
    let heroes_title = if duo {
        tr.t("share.bgHeroesDuo")()
    } else {
        tr.t("share.bgHeroes")()
    };
    c.fill_text(&heroes_title, 48.0, 270.0);

    let mut heroes: Vec<&MatchSummaryBgHero> =
        bucket.heroes.values().filter(|h| h.place_n > 0).collect();
    heroes.sort_by_key(|a| std::cmp::Reverse(a.games));
    let mut y = 292.0;
    for h in heroes.into_iter().take(5) {
        let top = if duo { h.top2.unwrap_or(0) } else { h.top4 };
        let rate = js_round(top as f64 / h.place_n as f64 * 100.0) as i64;
        c.set_fill_style(&p.text);
        c.set_font(&env.font(13, 400));
        let name = clip_text(c, &h.name, 104.0);
        c.fill_text(&name, 48.0, y + 12.0);
        c.set_fill_style(&p.track);
        round_rect(c, 160.0, y, 280.0, 14.0, 4.0);
        c.fill();
        if rate > 0 {
            // 过半即进前四 / 前二的多数：与胜率条同样绿 / 红两档，不设中档
            c.set_fill_style(if rate >= 50 { &p.ok } else { &p.err });
            round_rect(
                c,
                160.0,
                y,
                (280.0 * rate as f64 / 100.0).max(4.0),
                14.0,
                4.0,
            );
            c.fill();
        }
        c.set_fill_style(&p.muted);
        let avg = to_fixed(h.place_sum as f64 / h.place_n as f64, 1);
        let r = rate.to_string();
        c.fill_text(
            &tr.fmt(
                "share.bgHeroLine",
                &[("avg", avg.as_str()), ("rate", r.as_str())],
            ),
            450.0,
            y + 12.0,
        );
        y += 28.0;
    }

    c.set_fill_style(&p.accent);
    c.set_font(&env.font(16, 600));
    c.fill_text(&tr.t("matches.bgPlaceWall")(), 580.0, 270.0);
    let slots: usize = if duo { 4 } else { 8 };
    let win_cut = if duo { 2 } else { 4 };
    let places = bucket.places.as_deref().unwrap_or_default();
    let counts: Vec<i64> = (0..slots)
        .map(|i| places.get(i).copied().unwrap_or(0).max(0))
        .collect();
    let max_n = counts.iter().copied().max().unwrap_or(0).max(1);
    let (bar_w, gap, base_y, max_h) = (26.0, 8.0, 430.0, 120.0);
    for (i, n) in counts.iter().enumerate() {
        let x = 580.0 + i as f64 * (bar_w + gap);
        let h = js_round(*n as f64 / max_n as f64 * max_h).max(4.0);
        c.set_fill_style(&p.track);
        round_rect(c, x, base_y - max_h, bar_w, max_h, 4.0);
        c.fill();
        if *n > 0 {
            c.set_fill_style(if i + 1 > win_cut { &p.err } else { &p.ok });
            round_rect(c, x, base_y - h, bar_w, h, 4.0);
            c.fill();
        }
        c.set_fill_style(&p.muted);
        c.set_font(&env.font(11, 400));
        c.fill_text(&(i + 1).to_string(), x + 9.0, base_y + 16.0);
    }
}

/* ───────────────────────── 生产画布 ───────────────────────── */

/// 浏览器 2D 上下文（经 Reflect 调方法 / 写属性；失败静默，与 TS 对坏 context 不做防御同口径）。
pub struct JsCanvas {
    ctx: js_sys::Object,
}

impl JsCanvas {
    fn call(&self, method: &str, args: &[JsValue]) -> Option<JsValue> {
        let func = js_sys::Reflect::get(&self.ctx, &JsValue::from_str(method))
            .ok()?
            .dyn_into::<js_sys::Function>()
            .ok()?;
        let list = js_sys::Array::new();
        for arg in args {
            list.push(arg);
        }
        js_sys::Reflect::apply(&func, &self.ctx, &list).ok()
    }

    fn call_nums(&self, method: &str, nums: &[f64]) {
        let args: Vec<JsValue> = nums.iter().map(|n| JsValue::from_f64(*n)).collect();
        let _ = self.call(method, &args);
    }

    fn set(&self, prop: &str, value: JsValue) {
        let _ = js_sys::Reflect::set(&self.ctx, &JsValue::from_str(prop), &value);
    }
}

impl Canvas2d for JsCanvas {
    fn scale(&mut self, x: f64, y: f64) {
        self.call_nums("scale", &[x, y]);
    }
    fn set_fill_style(&mut self, style: &str) {
        self.set("fillStyle", JsValue::from_str(style));
    }
    fn set_stroke_style(&mut self, style: &str) {
        self.set("strokeStyle", JsValue::from_str(style));
    }
    fn set_line_width(&mut self, width: f64) {
        self.set("lineWidth", JsValue::from_f64(width));
    }
    fn set_font(&mut self, font: &str) {
        self.set("font", JsValue::from_str(font));
    }
    fn fill_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.call_nums("fillRect", &[x, y, w, h]);
    }
    fn stroke_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.call_nums("strokeRect", &[x, y, w, h]);
    }
    fn fill_text(&mut self, text: &str, x: f64, y: f64) {
        let _ = self.call(
            "fillText",
            &[
                JsValue::from_str(text),
                JsValue::from_f64(x),
                JsValue::from_f64(y),
            ],
        );
    }
    fn measure_text(&mut self, text: &str) -> f64 {
        self.call("measureText", &[JsValue::from_str(text)])
            .and_then(|m| js_sys::Reflect::get(&m, &JsValue::from_str("width")).ok())
            .and_then(|w| w.as_f64())
            .unwrap_or(f64::NAN)
    }
    fn begin_path(&mut self) {
        let _ = self.call("beginPath", &[]);
    }
    fn move_to(&mut self, x: f64, y: f64) {
        self.call_nums("moveTo", &[x, y]);
    }
    fn arc_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, r: f64) {
        self.call_nums("arcTo", &[x1, y1, x2, y2, r]);
    }
    fn close_path(&mut self) {
        let _ = self.call("closePath", &[]);
    }
    fn fill(&mut self) {
        let _ = self.call("fill", &[]);
    }
    fn stroke(&mut self) {
        let _ = self.call("stroke", &[]);
    }
}

/// `:root` 的 CSS 变量（`cssVarColor`）：读不到 / 空串时用回退值。
fn css_var(style: Option<&web_sys::CssStyleDeclaration>, name: &str, fallback: &str) -> String {
    style
        .and_then(|s| s.get_property_value(name).ok())
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| fallback.to_owned())
}

/// 日期范围的一端（TS `fmtD`：`toLocaleDateString(lang, { year: 'numeric', month: 'short', day: 'numeric' })`）。
fn fmt_share_date(lang: &str, ts: i64) -> String {
    let date = js_sys::Date::new(&JsValue::from_f64(ts as f64));
    let opts = js_options(&[("year", "numeric"), ("month", "short"), ("day", "numeric")]);
    String::from(date.to_locale_date_string(lang, &opts))
}

/// 出一张分享图，返回 PNG 的 data URL（`buildShareImageDataUrl`）；拿不到画布 / 2D 上下文时 `None`。
///
/// `lang` 是界面语言（`AppState.lang`，日期范围按它格式化；空串按 `zh-CN`）。摘要须是全量口径的
/// `get-match-summary` 回包：摘要就绪前入口按钮禁用（IR2-A-01，见战绩页页头）。
pub fn build_share_image(summary: &MatchSummary, tr: Tr, lang: &str) -> Option<String> {
    let window = web_sys::window()?;
    let document = window.document()?;
    let canvas = document
        .create_element("canvas")
        .ok()?
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .ok()?;
    canvas.set_width((SHARE_W * SHARE_SCALE) as u32);
    canvas.set_height((SHARE_H * SHARE_SCALE) as u32);
    let ctx = canvas.get_context("2d").ok().flatten()?;
    let style = document
        .document_element()
        .and_then(|root| window.get_computed_style(&root).ok().flatten());
    let palette =
        SharePalette::from_lookup(|name, fallback| css_var(style.as_ref(), name, fallback));
    let font = css_var(style.as_ref(), "--hm-font", FONT_FALLBACK);
    let lang = if lang.is_empty() { "zh-CN" } else { lang };
    let fmt_date = |ts: i64| fmt_share_date(lang, ts);
    let env = ShareEnv {
        palette,
        font,
        tr,
        fmt_date: &fmt_date,
    };
    let mut painter = JsCanvas { ctx };
    draw_share_image(&mut painter, summary, &env);
    canvas.to_data_url_with_type("image/png").ok()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::MatchSummaryBucket;

    use super::*;
    use crate::i18n::I18n;

    /// 记录型画布：方法调用连同当时的 fillStyle / font 一起记下（同 TS 用例的假 context）；
    /// `measureText` 按每字 10px 量。
    #[derive(Default)]
    struct Recorder {
        fill: String,
        font: String,
        ops: Vec<Op>,
    }

    #[derive(Clone, Debug, PartialEq)]
    struct Op {
        op: &'static str,
        text: String,
        nums: Vec<f64>,
        fill: String,
        font: String,
    }

    impl Recorder {
        fn push(&mut self, op: &'static str, text: &str, nums: &[f64]) {
            self.ops.push(Op {
                op,
                text: text.to_owned(),
                nums: nums.to_vec(),
                fill: self.fill.clone(),
                font: self.font.clone(),
            });
        }

        fn texts(&self) -> Vec<&Op> {
            self.ops.iter().filter(|o| o.op == "fillText").collect()
        }

        fn count(&self, op: &str) -> usize {
            self.ops.iter().filter(|o| o.op == op).count()
        }
    }

    impl Canvas2d for Recorder {
        fn scale(&mut self, x: f64, y: f64) {
            self.push("scale", "", &[x, y]);
        }
        fn set_fill_style(&mut self, style: &str) {
            self.fill = style.to_owned();
        }
        fn set_stroke_style(&mut self, _style: &str) {}
        fn set_line_width(&mut self, _width: f64) {}
        fn set_font(&mut self, font: &str) {
            self.font = font.to_owned();
        }
        fn fill_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
            self.push("fillRect", "", &[x, y, w, h]);
        }
        fn stroke_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
            self.push("strokeRect", "", &[x, y, w, h]);
        }
        fn fill_text(&mut self, text: &str, x: f64, y: f64) {
            self.push("fillText", text, &[x, y]);
        }
        fn measure_text(&mut self, text: &str) -> f64 {
            text.chars().count() as f64 * 10.0
        }
        fn begin_path(&mut self) {}
        fn move_to(&mut self, x: f64, y: f64) {
            self.push("moveTo", "", &[x, y]);
        }
        fn arc_to(&mut self, _x1: f64, _y1: f64, _x2: f64, _y2: f64, _r: f64) {}
        fn close_path(&mut self) {}
        fn fill(&mut self) {
            self.push("fill", "", &[]);
        }
        fn stroke(&mut self) {}
    }

    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    fn bucket(w: i64, l: i64, total: i64) -> MatchSummaryBucket {
        MatchSummaryBucket {
            w,
            l,
            tied: total - w - l,
            total,
        }
    }

    fn draw(summary: &MatchSummary, tr: Tr) -> Recorder {
        let fmt_date = |ts: i64| format!("D{ts}");
        let env = ShareEnv {
            palette: SharePalette::fallback(),
            font: "TestSans, sans-serif".to_owned(),
            tr,
            fmt_date: &fmt_date,
        };
        let mut rec = Recorder::default();
        draw_share_image(&mut rec, summary, &env);
        rec
    }

    /// 同 TS `rendererShare.test.ts` 第一条：倍率只 scale 一次、字体栈走 --hm-font、标题 20/600、大数 40/600、外框只描一次。
    #[test]
    fn share_image_scales_once_and_uses_font_stack() {
        let mut summary = MatchSummary {
            w: 1,
            l: 1,
            total: 2,
            first_ts: Some(1),
            last_ts: Some(2),
            ..MatchSummary::default()
        };
        summary.by_class.insert("MAGE".to_owned(), bucket(1, 1, 2));
        summary.months.insert("2026-08".to_owned(), bucket(1, 1, 2));
        summary.bg.places = Some(vec![0; 8]);
        let rec = draw(&summary, tr_with(&[("share.range", "{from} — {to}")]));

        let scales: Vec<&Op> = rec.ops.iter().filter(|o| o.op == "scale").collect();
        assert_eq!(scales.len(), 1, "倍率只该在开头 scale 一次");
        assert_eq!(scales[0].nums, vec![2.0, 2.0]);
        assert_eq!(rec.ops[0].op, "scale", "scale 在一切绘制之前");
        assert_eq!(SHARE_W * SHARE_SCALE, 1800.0);
        assert_eq!(SHARE_H * SHARE_SCALE, 1000.0);

        let texts = rec.texts();
        assert!(texts.len() > 5, "只画了 {} 段字", texts.len());
        for o in &texts {
            assert!(
                o.font.ends_with("TestSans, sans-serif"),
                "字体栈没走 --hm-font：{}",
                o.font
            );
        }
        let title = texts.iter().find(|o| o.text == "HearthMate").expect("标题");
        assert!(title.font.starts_with("600 20px "));
        let total = texts.iter().find(|o| o.text == "2").expect("场次大数");
        assert!(total.font.starts_with("600 40px "));
        assert_eq!(rec.count("strokeRect"), 1, "外框又成了双线");
        assert!(
            texts.iter().any(|o| o.text == "D1 — D2"),
            "日期范围按界面语言格式化"
        );
        assert!(texts.iter().any(|o| o.text == "50%"));
        assert!(texts.iter().any(|o| o.text == "1-1"), "战绩跟在胜率后");
        assert!(
            texts.iter().any(|o| o.text == "08"),
            "月份标签取 YYYY-MM 的月"
        );
        assert!(
            !texts.iter().any(|o| o.text == "share.bg"),
            "没有战棋局不画战棋块"
        );
    }

    /// 同 TS 第二条：≥56 ok / <45 err / 中档 text-2（不是 accent）。
    #[test]
    fn rate_color_thresholds() {
        assert_eq!(share_rate_color(56, "OK", "ERR", "TEXT2"), "OK");
        assert_eq!(share_rate_color(55, "OK", "ERR", "TEXT2"), "TEXT2");
        assert_eq!(share_rate_color(45, "OK", "ERR", "TEXT2"), "TEXT2");
        assert_eq!(share_rate_color(44, "OK", "ERR", "TEXT2"), "ERR");
    }

    #[test]
    fn class_bars_take_top_five_by_games_and_color_by_rate() {
        let mut summary = MatchSummary {
            w: 10,
            l: 10,
            total: 20,
            ..MatchSummary::default()
        };
        for (k, w, l) in [
            ("A", 1, 0),
            ("B", 6, 4),
            ("C", 2, 2),
            ("D", 3, 5),
            ("E", 1, 1),
            ("F", 4, 4),
        ] {
            summary.by_class.insert(k.to_owned(), bucket(w, l, w + l));
        }
        let rec = draw(&summary, tr_with(&[("matches.barLine", "{w}-{l} {rate}%")]));
        let lines: Vec<String> = rec
            .texts()
            .iter()
            .filter(|o| o.nums.first() == Some(&450.0))
            .map(|o| o.text.clone())
            .collect();
        assert_eq!(
            lines,
            vec!["6-4 60%", "3-5 38%", "4-4 50%", "2-2 50%", "1-1 50%"],
            "按局数降序取前 5，同数保持摘要顺序"
        );
        let first_fill = rec
            .ops
            .iter()
            .filter(|o| o.op == "fill")
            .nth(3)
            .expect("第一行的胜率填充");
        assert_eq!(first_fill.fill, SharePalette::fallback().ok, "60% 用 ok 色");
    }

    #[test]
    fn bg_only_summary_swaps_lower_half_and_dashes_totals() {
        let mut summary = MatchSummary::default();
        summary.bg.games = 3;
        summary.bg.place_n = 3;
        summary.bg.place_sum = 9;
        summary.bg.top4 = 2;
        summary.bg.places = Some(vec![1, 0, 1, 0, 0, 1, 0, 0]);
        summary.bg.heroes.insert(
            "H1".to_owned(),
            MatchSummaryBgHero {
                name: "巫妖王阿尔萨斯很长的名字".to_owned(),
                games: 3,
                place_n: 3,
                place_sum: 9,
                top4: 2,
                ..MatchSummaryBgHero::default()
            },
        );
        let tr = tr_with(&[
            ("matches.bgAvgSub", "前四率 {rate}% · {n} 局"),
            ("share.bgHeroLine", "场均 {avg} · {rate}%"),
        ]);
        let rec = draw(&summary, tr);
        let texts: Vec<String> = rec.texts().iter().map(|o| o.text.clone()).collect();
        assert_eq!(
            texts.iter().filter(|t| *t == "—").count(),
            2,
            "场次与胜率写「—」"
        );
        assert!(
            texts.contains(&"share.gamesExclBg".to_owned()),
            "场次标签注明不含战棋"
        );
        assert!(texts.contains(&"share.bg".to_owned()));
        assert!(texts.contains(&"3.0".to_owned()), "场均名次一位小数");
        assert!(texts.contains(&"前四率 67% · 3 局".to_owned()));
        assert!(texts.contains(&"share.bgHeroes".to_owned()));
        assert!(texts.contains(&"场均 3.0 · 67%".to_owned()));
        assert!(
            texts.contains(&"巫妖王阿尔萨斯很长…".to_owned()),
            "英雄名按 104px 截断"
        );
        assert!(texts.contains(&"matches.bgPlaceWall".to_owned()));
        assert!(texts.contains(&"8".to_owned()), "单人名次墙 8 档");
        assert!(
            !texts.contains(&"share.byClass".to_owned()),
            "只有战棋局不画分职业"
        );
        assert!(!texts.contains(&"share.trend".to_owned()));
    }

    #[test]
    fn duo_only_headline_uses_top2() {
        let solo = MatchSummaryBg::default();
        let duo = MatchSummaryBg {
            games: 4,
            place_n: 4,
            place_sum: 10,
            top2: Some(3),
            ..MatchSummaryBg::default()
        };
        let head = bg_place_headline(&solo, Some(&duo)).expect("Duo 有名次");
        assert_eq!(
            head,
            BgHeadline {
                avg: 2.5,
                rate: 75,
                n: 4,
                duo: true
            }
        );
        assert_eq!(bg_place_headline(&solo, None), None);
    }

    #[test]
    fn clip_text_trims_to_width_with_ellipsis() {
        let mut rec = Recorder::default();
        assert_eq!(clip_text(&mut rec, "ABCDEFGHIJ", 104.0), "ABCDEFGHIJ");
        assert_eq!(clip_text(&mut rec, "ABCDEFGHIJKLMNOP", 104.0), "ABCDEFGHI…");
        assert_eq!(clip_text(&mut rec, "AB", 5.0), "A…", "至少留一个字");
    }

    #[test]
    fn month_trend_keeps_last_eight_sorted() {
        let mut summary = MatchSummary {
            w: 1,
            total: 1,
            ..MatchSummary::default()
        };
        for m in 1..=10 {
            summary
                .months
                .insert(format!("2026-{m:02}"), bucket(1, 0, 1));
        }
        summary.months.insert("2025-12".to_owned(), bucket(0, 1, 1));
        let rec = draw(&summary, tr_with(&[]));
        let labels: Vec<String> = rec
            .texts()
            .iter()
            .filter(|o| o.font.starts_with("400 11px"))
            .map(|o| o.text.clone())
            .collect();
        assert_eq!(labels, vec!["03", "04", "05", "06", "07", "08", "09", "10"]);
    }
}
