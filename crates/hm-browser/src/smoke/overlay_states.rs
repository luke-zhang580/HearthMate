//! 覆盖窗排除/不可打出/已见/关联行的配对底片和语义回归。
//! 灰度在 sRGB 中按规范矩阵计算：https://www.w3.org/TR/filter-effects-1/#grayscaleEquivalent
use std::time::Instant;

use super::checks::Outcome;
use super::{OpenOpts, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::J;

impl Smoke {
    pub(super) async fn overlay_state_contrast(&self) -> R<Outcome> {
        let mut runs = Vec::new();
        for lang in ["zh-CN", "en-US"] {
            let mut opts = OpenOpts::main(1366, 900, lang);
            opts.page_overlay = true;
            let detail = self
                .with_page("ovl-constructed", opts, async |tab: &Tab| {
                    contrast_batches(tab, lang).await
                })
                .await?;
            runs.push(jobj! { "lang" => lang, "detail" => detail });
        }
        Ok(Outcome {
            pass: runs.iter().all(|r| r.at(&["detail", "pass"]).truthy()),
            detail: J::Arr(runs),
            expect: J::from(
                "中英文 × 全预设 × 明暗基底 × 11 组行色/面色/字色 × 两档透明度：排除/已见卡名 ≥3，关联/不可打出卡名 ≥4.5；灰度、淡化与删除线语义保留",
            ),
        })
    }
}

const BASES: [&str; 2] = ["dark", "light"];
const OPACITIES: [f64; 2] = [0.4, 1.0];
const VARIANTS: [&str; 11] = [
    "default",
    "dark-surface",
    "light-surface",
    "white-row",
    "black-row",
    "custom-blue",
    "custom-alpha",
    "tertiary-blue",
    "tertiary-red",
    "tertiary-gray",
    "tertiary-alpha",
];

// 一次 CDP 请求只跑一个 preset/base 的 22 组；总覆盖不变，避免 528 组串行挤进 60 秒请求预算。
async fn contrast_batches(tab: &Tab, lang: &str) -> R<J> {
    let setup = tab
        .eval(SETUP)
        .await
        .map_err(|e| format!("overlay state contrast {lang} setup: {e}"))?;
    let catalog = setup.get("catalog").items();
    if catalog.is_empty() {
        return Err(format!("overlay state contrast {lang}: empty skin catalog"));
    }
    let total_batches = catalog.len() * BASES.len();
    let expected_cases = total_batches * VARIANTS.len() * OPACITIES.len();
    let mut cases = Vec::with_capacity(expected_cases);
    let mut batches = Vec::with_capacity(total_batches);
    for preset in catalog {
        let preset_id = preset
            .get("id")
            .as_str()
            .ok_or_else(|| format!("overlay state contrast {lang}: preset without id"))?;
        for base in BASES {
            let context = format!(
                "overlay state contrast {lang} preset={preset_id} base={base} batch={}/{}",
                batches.len() + 1,
                total_batches,
            );
            eprintln!(
                "[cascade-smoke] {context} start ({}/{expected_cases} cases)",
                cases.len()
            );
            let input = jobj! {
                "original" => setup.get("settings"),
                "preset" => preset,
                "base" => base,
            };
            let started = Instant::now();
            let batch = tab
                .eval(&format!("({CONTRAST_BATCH})({})", input.to_compact()))
                .await
                .map_err(|e| {
                    format!(
                        "{context} after {:.2}s: {e}",
                        started.elapsed().as_secs_f64()
                    )
                })?;
            let batch_cases = batch.items();
            verify_batch(batch_cases, preset_id, base).map_err(|e| format!("{context}: {e}"))?;
            cases.extend_from_slice(batch_cases);
            let elapsed = started.elapsed().as_secs_f64();
            eprintln!(
                "[cascade-smoke] {context} done ({}/{expected_cases} cases, {elapsed:.2}s)",
                cases.len(),
            );
            batches.push(jobj! {
                "preset" => preset_id,
                "base" => base,
                "caseCount" => batch_cases.len(),
                "durationMs" => elapsed * 1000.0,
            });
        }
    }
    Ok(jobj! {
        "pass" => cases.len() == expected_cases && cases.iter().all(|c| c.get("pass").truthy()),
        "caseCount" => cases.len(),
        "method" => "Actual WASM rows from controlled host frames; opaque backings, grayscale in sRGB per CSS Filter Effects and row opacity over black/white underlays; no shadow credit. Does not assert arbitrary colours or physical native acceptance.",
        "cases" => cases,
        "batches" => batches,
    })
}

// 除总数外逐项核对身份，重复结果或漏掉一个组合均不得算作完整覆盖。
fn verify_batch(cases: &[J], preset: &str, base: &str) -> R<()> {
    let expected = VARIANTS.len() * OPACITIES.len();
    if cases.len() != expected {
        return Err(format!("expected {expected} cases, got {}", cases.len()));
    }
    for variant in VARIANTS {
        for opacity in OPACITIES {
            let matches = cases
                .iter()
                .filter(|case| {
                    case.get("preset").as_str() == Some(preset)
                        && case.get("base").as_str() == Some(base)
                        && case.get("variant").as_str() == Some(variant)
                        && case.get("opacity") == &J::Num(opacity)
                        && matches!(case.get("pass"), J::Bool(_))
                })
                .count();
            if matches != 1 {
                return Err(format!(
                    "expected one {preset}/{base}/{variant}/opacity={opacity}, got {matches}",
                ));
            }
        }
    }
    Ok(())
}

const SETUP: &str = r#"(async()=>{
 const frame=()=>new Promise(requestAnimationFrame),until=async p=>{const t=performance.now();while(!p()){if(performance.now()-t>5000)throw Error('state wait');await frame();}};
 await until(()=>document.querySelector('#deck-panel .cnt-single'));
 const original=window.__HM_MOCK__.getState();
 const secrets={...original.secrets,candidates:original.secrets.candidates.map((c,i)=>({...c,possible:i!==0}))};
 window.__HM_MOCK__.patchState({deck:{...original.deck,cards:original.deck.cards.map((c,i)=>i===0?{...c,linked:true}:c)},secrets,opp:{...original.opp,deckImported:false,guess:[{cardId:'CS2_029',name:original.lang==='zh-CN'?'火球术':'Fireball',cost:4,seen:false,unplayable:true,probPct:'85.0%',core:true},{cardId:'CS2_032',name:original.lang==='zh-CN'?'烈焰风暴':'Flamestrike',cost:7,seen:true,unplayable:false,probPct:'70.0%',core:true}]},oppPanel:{...original.oppPanel,sections:{...original.oppPanel.sections,secrets:true,guess:true},guessInferred:true}});
 await until(()=>document.querySelector('.secret-row.excluded')&&document.querySelector('.guess-unplayable')&&document.querySelector('.row.linked'));
 const catalog=(await(await fetch('/__mock/skin-catalog')).json()).builtins;
 return {settings:original.settings,catalog};
})()"#;

const CONTRAST_BATCH: &str = r#"(async({original,preset,base})=>{
 const frame=()=>new Promise(requestAnimationFrame),until=async p=>{const t=performance.now();while(!p()){if(performance.now()-t>5000)throw Error('state wait');await frame();}};
 const rgba=s=>{const a=s.match(/[0-9.]+/g).map(Number);return [...a.slice(0,3),a[3]??1];};
 const over=(f,b)=>f.slice(0,3).map((x,i)=>x*f[3]+b[i]*(1-f[3]));
 const lum=c=>c.map(x=>{x/=255;return x<=.04045?x/12.92:((x+.055)/1.055)**2.4}).reduce((a,x,i)=>a+x*[.2126,.7152,.0722][i],0);
 const ratio=(a,b)=>{a=lum(a);b=lum(b);return (Math.max(a,b)+.05)/(Math.min(a,b)+.05);};
 const gray=c=>Array(3).fill(c.reduce((a,x,i)=>a+x*[.2126,.7152,.0722][i],0));
 const variants=[['default',{}],['dark-surface',{overlay:{surfaceRgb:'55 45 35'}}],['light-surface',{overlay:{surfaceRgb:'240 240 245'}}],['white-row',{overlay:{rowRgb:'255 255 255'}}],['black-row',{overlay:{rowRgb:'0 0 0'}}],['custom-blue',{overlay:{rowRgb:'0 0 0'},text:{onTile:'#1976d2'}}],['custom-alpha',{overlay:{rowRgb:'255 255 255'},text:{onTile:'rgba(119,119,119,.1)'}}],['tertiary-blue',{overlay:{surfaceRgb:'0 0 0'},text:{tertiary:'#1976d2'}}],['tertiary-red',{overlay:{surfaceRgb:'0 0 0'},text:{tertiary:'#ff0000'}}],['tertiary-gray',{overlay:{surfaceRgb:'0 0 0'},text:{tertiary:'#777777'}}],['tertiary-alpha',{overlay:{surfaceRgb:'255 255 255'},text:{tertiary:'rgba(119,119,119,.1)'}}]];
 const cases=[];
 for(const [variant,advanced] of variants)for(const opacity of [.4,1]){
  try {
  const settings={...original,...preset.patch,skinBase:base,overlayOpacity:opacity,skinAdvancedJson:JSON.stringify(advanced)};
  const expected=await(await fetch('/__mock/skin-evaluate',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({settings,overlayOpacity:opacity,prefersLight:false,restoreSettings:null})})).json();
  if(!expected.valid)throw Error('invalid state test skin');
  await window.__TAURI__.core.invoke('set_setting',{patch:settings});
  await until(()=>['--hm-tile-text-bg','--hm-tile-depleted-bg','--hm-tile-depleted-text','--hm-text-3','--hm-surface-rgb','--hm-tile-linked-text','--hm-tile-linked-bg','--hm-tile-excluded-text','--hm-tile-excluded-bg'].filter(k=>expected.overlay.cssVars[k]!==undefined).every(k=>document.documentElement.style.getPropertyValue(k).trim()===expected.overlay.cssVars[k].trim()));await frame();await frame();
  const samples=[['excluded','.secret-row.excluded',3],['unplayable','.guess-unplayable:not(.depleted)',4.5],['seen','#opp-panel .row.depleted',3],['linked','.row.linked',4.5]].map(([kind,selector,threshold])=>{
   const row=document.querySelector(selector),el=row?.querySelector('.name>span');if(!el)throw Error('missing '+selector);const es=getComputedStyle(el),rs=getComputedStyle(row),ns=getComputedStyle(el.parentElement),fg=rgba(es.color),bg=rgba(es.backgroundColor),alpha=Number(rs.opacity);
   if(bg[3]!==1||es.backgroundImage!=='none'||es.opacity!=='1'||ns.opacity!=='1'||!el.getClientRects().length)throw Error('unmodelled backing');
   if(!['none','grayscale(1)'].includes(rs.filter))throw Error('unmodelled filter');
   const grayscale=rs.filter==='grayscale(1)',paint=over(fg,bg),beforeBg=grayscale?gray(bg.slice(0,3)):bg.slice(0,3),beforeFg=grayscale?gray(paint):paint;
   const values=[0,255].map(v=>{const underlay=[v,v,v],background=over([...beforeBg,alpha],underlay),foreground=over([...beforeFg,alpha],underlay);return {underlay,background,foreground,ratio:ratio(foreground,background)};});
   return {kind,text:el.textContent,rowClass:row.className,color:es.color,background:es.backgroundColor,opacity:alpha,filter:rs.filter,struck:ns.textDecorationLine.includes('line-through'),threshold,minimum:Math.min(...values.map(v=>v.ratio)),values};
  });cases.push({preset:preset.id,base,variant,opacity,samples,pass:samples.every(s=>s.minimum>=s.threshold&&(s.kind==='excluded'?s.filter==='grayscale(1)'&&s.opacity===.8&&s.struck:s.kind==='seen'?s.opacity===.8&&s.struck:s.filter==='none'&&s.opacity===1&&!s.struck))});
  } catch(error) {throw Error(`${preset.id}/${base}/${variant}/opacity=${opacity}: ${error.message}`);}
 }
 return cases;
})
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches_require_each_variant_and_opacity_once() {
        let mut cases: Vec<J> = VARIANTS
            .iter()
            .flat_map(|variant| {
                OPACITIES.map(|opacity| {
                    jobj! {
                        "preset" => "linked",
                        "base" => "dark",
                        "variant" => *variant,
                        "opacity" => opacity,
                        "pass" => true,
                    }
                })
            })
            .collect();
        assert!(verify_batch(&cases, "linked", "dark").is_ok());
        assert!(verify_batch(&cases[..cases.len() - 1], "linked", "dark").is_err());
        let last = cases.last().expect("cases").clone();
        let first = cases[0].clone();
        *cases.last_mut().expect("cases") = first;
        assert!(verify_batch(&cases, "linked", "dark").is_err());
        *cases.last_mut().expect("cases") = last;
        assert!(verify_batch(&cases, "linked", "light").is_err());
        cases[0].set("pass", false);
        assert!(verify_batch(&cases, "linked", "dark").is_ok());
        assert!(!cases.iter().all(|case| case.get("pass").truthy()));
    }
}
