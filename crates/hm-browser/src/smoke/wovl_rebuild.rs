//! 悬浮层「本地重建」接线（hm-ui 悬浮层壳的子节点增删观察）。折叠头、区块弹层翻格、墓地折叠这类纯视图变化
//! 会增删面板行而不经宿主帧：壳观察 `<body>` 子树的子节点增删，下一帧核对卡牌大图锚点、按缓存键重涂协同高亮；只看
//! 子节点增删、不看属性，卡牌大图 / 自绘 tip 子树里的增删也不算（重涂与核对自己就改这两处，算进来会自激）。
//!
//! 双墓地语义场景（两侧墓地有牌）：点一行卡组墓地（卡牌 id 全页唯一）钉住大图，来源行挂上 `.synergy-src` /
//! `.synergy-locked`；此后不推宿主帧，每步之后等 rAF 两拍再量：
//! 1. 只摘来源行的协同 class、给面板挂 `data-*` 属性、在 `#card-pop` / `#hm-tip` 里增删子节点——都不排重涂，class 不回来；
//! 2. 在 `#deck-body` 里增删一个子节点（本地重建）——下一帧重涂，class 回来；
//! 3. 点卡组墓地区头折起（真本地重建，锚点行卸下）——下一帧核对锚点，钉住的大图收起。

use super::{crash_logs, frames_init, outcome, push_frame, raf_settle, strs};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::JsExt;
use crate::smoke::checks::Outcome;
use crate::smoke::Smoke;
use serde_json::Value;

/// 夹具累积帧：对局中，卡组 / 对手面板与两侧墓地都在（同 `wovl_lock` 区块折叠场景用的帧）。
const GAME_FRAME: super::ReplayFrame = super::ReplayFrame::Grave;

/// 页内步骤（`__hmRebuild()`，一次跑完返回各步观测）。量 class 前都等 rAF 两拍 + 150 ms（重涂排在 rAF 里）。
const REBUILD_JS: &str = r#"(() => {
  const raf = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const settle = async () => { await raf(); await sleep(150); };
  const until = async (f, ms) => {
    const t0 = performance.now();
    while (performance.now() - t0 < ms) { if (f()) return true; await sleep(25); }
    return !!f();
  };
  const pop = () => document.getElementById('card-pop');
  const popShown = () => { const p = pop(); return !!p && !p.classList.contains('hidden') && p.getClientRects().length > 0; };
  const outsidePop = (el) => !el.closest('#card-pop');
  const sameId = (id) => [...document.querySelectorAll('[data-card-id]')].filter((e) => outsidePop(e) && e.dataset.cardId === id);
  window.__hmRebuild = async () => {
    const rows = [...document.querySelectorAll('#deck-panel .grave-block .row[data-card-id]')];
    const row = rows.find((r) => r.dataset.cardId && sameId(r.dataset.cardId).length === 1);
    if (!row) return { error: '卡组墓地里没有卡牌 id 全页唯一的行', rows: rows.length };
    const marks = () => ({ src: row.classList.contains('synergy-src'), locked: row.classList.contains('synergy-locked') });
    const out = { id: row.dataset.cardId };
    row.click();
    out.pinned = await until(() => popShown() && pop().classList.contains('is-pinned') && marks().src && marks().locked, 4000);
    out.afterPin = marks();
    row.classList.remove('synergy-src', 'synergy-locked');
    await settle();
    out.afterClass = marks();
    document.getElementById('deck-panel').setAttribute('data-hm-probe', '1');
    await settle();
    out.afterAttr = marks();
    for (const host of [pop(), document.getElementById('hm-tip')]) {
      const n = document.createElement('i');
      host.appendChild(n);
      n.remove();
    }
    await settle();
    out.afterSelfManaged = marks();
    const n = document.createElement('i');
    document.getElementById('deck-body').appendChild(n);
    n.remove();
    await settle();
    out.afterLocal = marks();
    out.popBeforeFold = popShown();
    document.querySelector('#deck-panel .grave-head').click();
    await settle();
    out.fold = {
      expanded: document.querySelector('#deck-panel .grave-head')?.getAttribute('aria-expanded') ?? null,
      rowConnected: row.isConnected,
      popShown: popShown(),
    };
    return out;
  };
})();"#;

impl Smoke {
    /// 悬浮层本地重建接线：见模块头。
    pub(in crate::smoke) async fn w32(&self) -> R<Outcome> {
        let init = vec![
            frames_init(&self.repo, &[GAME_FRAME])?,
            REBUILD_JS.to_owned(),
        ];
        let res = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                push_frame(tab, GAME_FRAME).await?;
                tab.wait_for(
                    "!!document.querySelector('#deck-panel .grave-block .row[data-card-id]')",
                    10_000,
                )
                .await?;
                raf_settle(tab, 250).await?;
                let mut res = tab.eval("window.__hmRebuild()").await?;
                res.set("crash", strs(crash_logs(tab)));
                Ok(res)
            })
            .await?;
        let bad = judge(&res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "点卡组墓地一行：大图钉住、来源行挂 .synergy-src / .synergy-locked；不推宿主帧时，只改 class / data-* 属性、在 #card-pop / #hm-tip 里增删子节点都不重涂（class 不回来），在 #deck-body 里增删子节点后下一帧重涂（class 回来）；点区头折起卡组墓地后下一帧钉住的大图收起",
        ))
    }
}

fn judge(res: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    if let Some(err) = res.prop("error").as_str() {
        bad.push(format!("{err}（{}）", res.to_compact()));
        return bad;
    }
    let on = |step: &str| {
        let m = res.prop(step);
        m.prop("src").truthy() && m.prop("locked").truthy()
    };
    let off = |step: &str| {
        let m = res.prop(step);
        !m.prop("src").truthy() && !m.prop("locked").truthy()
    };
    if !res.prop("pinned").truthy() || !on("afterPin") {
        bad.push(format!(
            "点行后大图没钉住或来源行没挂协同 class：{}",
            res.prop("afterPin").to_compact()
        ));
        return bad;
    }
    for (step, what) in [
        ("afterClass", "只改来源行的 class"),
        ("afterAttr", "给面板挂 data-* 属性"),
        ("afterSelfManaged", "在 #card-pop / #hm-tip 里增删子节点"),
    ] {
        if !off(step) {
            bad.push(format!("{what}之后排了重涂（class 被涂回来，会自激）"));
        }
    }
    if !on("afterLocal") {
        bad.push("在 #deck-body 里增删子节点（本地重建）之后下一帧没有重涂".to_owned());
    }
    let fold = res.prop("fold");
    if fold.prop("expanded").as_str() != Some("false") || fold.prop("rowConnected").truthy() {
        bad.push(format!(
            "点区头没折起卡组墓地（场景不成立）：{}",
            fold.to_compact()
        ));
    } else if !res.prop("popBeforeFold").truthy() || fold.prop("popShown").truthy() {
        bad.push(format!(
            "锚点行随折叠卸下后，下一帧钉住的大图没有收起：{}",
            fold.to_compact()
        ));
    }
    if !res.prop("crash").items().is_empty() {
        bad.push(format!("页面报错：{}", res.prop("crash").to_compact()));
    }
    bad
}
