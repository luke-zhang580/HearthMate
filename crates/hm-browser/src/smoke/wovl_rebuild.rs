//! 炉石内悬停后的联动描边随记牌器本地重建恢复。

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
  window.__hmRebuild = async () => {
    const rows = [...document.querySelectorAll('#deck-panel .grave-block .row[data-card-id]')];
    const row = rows.find((r) => r.dataset.cardId);
    if (!row) return { error: '卡组墓地里没有牌行', rows: rows.length };
    const marks = () => ({ src: row.classList.contains('synergy-src') });
    const out = { id: row.dataset.cardId };
    const hs = window.__HM_MOCK__.getState().hs;
    window.__HM_MOCK__.patchState({hs:{...hs, memReader:{...hs.memReader, hoverCardId:row.dataset.cardId}}});
    out.hovered = await until(() => marks().src, 4000);
    row.classList.remove('synergy-src');
    await settle();
    out.afterClass = marks();
    document.getElementById('deck-panel').setAttribute('data-hm-probe', '1');
    await settle();
    out.afterAttr = marks();
    for (const host of [document.getElementById('legend-pop'), document.getElementById('hm-tip')]) {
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
    document.querySelector('#deck-panel .grave-head').click();
    await settle();
    out.fold = {
      expanded: document.querySelector('#deck-panel .grave-head')?.getAttribute('aria-expanded') ?? null,
      rowConnected: row.isConnected,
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
            "炉石内悬停标记来源行。只有面板子节点增删重新涂色，单改属性或更新图例和提示不触发重涂。",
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
        m.prop("src").truthy()
    };
    let off = |step: &str| {
        let m = res.prop(step);
        !m.prop("src").truthy()
    };
    if !res.prop("hovered").truthy() {
        bad.push("炉石内悬停未标记来源行".to_owned());
        return bad;
    }
    for (step, what) in [
        ("afterClass", "只改来源行的 class"),
        ("afterAttr", "给面板挂 data-* 属性"),
        ("afterSelfManaged", "在 #legend-pop / #hm-tip 里增删子节点"),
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
    }
    if !res.prop("crash").items().is_empty() {
        bad.push(format!("页面报错：{}", res.prop("crash").to_compact()));
    }
    bad
}
