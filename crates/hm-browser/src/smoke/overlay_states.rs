//! 覆盖窗排除/已见/关联行的配对底片和语义回归。
//! 灰度在 sRGB 中按规范矩阵计算：https://www.w3.org/TR/filter-effects-1/#grayscaleEquivalent
use super::checks::Outcome;
use super::{OpenOpts, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};
use serde_json::Value;

impl Smoke {
    pub(super) async fn overlay_state_contrast(&self) -> R<Outcome> {
        let mut runs = Vec::new();
        for lang in ["zh-CN", "en-US"] {
            let mut opts = OpenOpts::main(1366, 900, lang);
            opts.page_overlay = true;
            let detail = self
                .with_page("ovl-constructed", opts, async |tab: &Tab| {
                    // 每个预设有 44 组输入；逐预设推进，避免完整矩阵共用一次 CDP
                    // 请求的 60 秒期限。页面、输入顺序和最终全量断言保持一致。
                    let start = format!("(window.__hmStateContrast = {CONTRAST}, true)");
                    tab.eval(&start).await?;
                    loop {
                        let step = tab.eval("window.__hmStateContrast.next()").await?;
                        if step.prop("done").truthy() {
                            return Ok(step.prop("value").clone());
                        }
                    }
                })
                .await?;
            runs.push(jobj! { "lang" => lang, "detail" => detail });
        }
        Ok(Outcome {
            pass: runs.iter().all(|r| r.at(&["detail", "pass"]).truthy()),
            detail: Value::Array(runs),
            expect: json::js("中英文 × 全预设 × 明暗基底 × 11 组行色/面色/字色 × 两档透明度：排除/已见卡名 ≥3，关联卡名 ≥4.5；灰度、淡化与删除线语义保留"),
        })
    }
}
const CONTRAST: &str = r#"(async function*(){
 const frame=()=>new Promise(requestAnimationFrame),until=async p=>{const t=performance.now();while(!p()){if(performance.now()-t>5000)throw Error('state wait');await frame();}};
 await until(()=>document.querySelector('#deck-panel .cnt-single'));
 const original=window.__HM_MOCK__.getState();
 const secrets={...original.secrets,candidates:original.secrets.candidates.map((c,i)=>({...c,possible:i!==0}))};
 window.__HM_MOCK__.patchState({deck:{...original.deck,cards:original.deck.cards.map((c,i)=>i===0?{...c,linked:true}:c)},secrets,opp:{...original.opp,deckImported:false,guess:[{cardId:'CS2_029',name:original.lang==='zh-CN'?'火球术':'Fireball',cost:4,seen:false,probPct:'85.0%',core:true},{cardId:'CS2_032',name:original.lang==='zh-CN'?'烈焰风暴':'Flamestrike',cost:7,seen:true,probPct:'70.0%',core:true}]},oppPanel:{...original.oppPanel,sections:{...original.oppPanel.sections,secrets:true,guess:true},guessInferred:true}});
 await until(()=>document.querySelector('.secret-row.excluded')&&document.querySelector('.row.linked'));
 const catalog=(await(await fetch('/__mock/skin-catalog')).json()).builtins;
 const rgba=s=>{const a=s.match(/[0-9.]+/g).map(Number);return [...a.slice(0,3),a[3]??1];};
 const over=(f,b)=>f.slice(0,3).map((x,i)=>x*f[3]+b[i]*(1-f[3]));
 const lum=c=>c.map(x=>{x/=255;return x<=.04045?x/12.92:((x+.055)/1.055)**2.4}).reduce((a,x,i)=>a+x*[.2126,.7152,.0722][i],0);
 const ratio=(a,b)=>{a=lum(a);b=lum(b);return (Math.max(a,b)+.05)/(Math.min(a,b)+.05);};
 const gray=c=>Array(3).fill(c.reduce((a,x,i)=>a+x*[.2126,.7152,.0722][i],0));
 const variants=[['default',{}],['dark-surface',{overlay:{surfaceRgb:'55 45 35'}}],['light-surface',{overlay:{surfaceRgb:'240 240 245'}}],['white-row',{overlay:{rowRgb:'255 255 255'}}],['black-row',{overlay:{rowRgb:'0 0 0'}}],['custom-blue',{overlay:{rowRgb:'0 0 0'},text:{onTile:'#1976d2'}}],['custom-alpha',{overlay:{rowRgb:'255 255 255'},text:{onTile:'rgba(119,119,119,.1)'}}],['tertiary-blue',{overlay:{surfaceRgb:'0 0 0'},text:{tertiary:'#1976d2'}}],['tertiary-red',{overlay:{surfaceRgb:'0 0 0'},text:{tertiary:'#ff0000'}}],['tertiary-gray',{overlay:{surfaceRgb:'0 0 0'},text:{tertiary:'#777777'}}],['tertiary-alpha',{overlay:{surfaceRgb:'255 255 255'},text:{tertiary:'rgba(119,119,119,.1)'}}]];
 const cases=[];
 for(const preset of catalog){
 for(const base of ['dark','light'])for(const [variant,advanced] of variants)for(const opacity of [.4,1]){
  const settings={...original.settings,...preset.patch,skinBase:base,overlayOpacity:opacity,skinAdvancedJson:JSON.stringify(advanced)};
  const expected=await(await fetch('/__mock/skin-evaluate',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({settings,overlayOpacity:opacity,prefersLight:false})})).json();
  await window.__TAURI__.core.invoke('set_setting',{patch:settings});
  await until(()=>['--hm-tile-text-bg','--hm-tile-depleted-bg','--hm-tile-depleted-text','--hm-text-3','--hm-surface-rgb','--hm-tile-linked-text','--hm-tile-linked-bg','--hm-tile-excluded-text','--hm-tile-excluded-bg'].filter(k=>expected.overlay.cssVars[k]!==undefined).every(k=>document.documentElement.style.getPropertyValue(k).trim()===expected.overlay.cssVars[k].trim()));await frame();await frame();
  const samples=[['excluded','.secret-row.excluded',3],['seen','#opp-panel .row.depleted',3],['linked','.row.linked',4.5]].map(([kind,selector,threshold])=>{
   const row=document.querySelector(selector),el=row?.querySelector('.name>span');if(!el)throw Error('missing '+selector);const es=getComputedStyle(el),rs=getComputedStyle(row),ns=getComputedStyle(el.parentElement),fg=rgba(es.color),bg=rgba(es.backgroundColor),alpha=Number(rs.opacity);
   if(bg[3]!==1||es.backgroundImage!=='none'||es.opacity!=='1'||ns.opacity!=='1'||!el.getClientRects().length)throw Error('unmodelled backing');
   if(!['none','grayscale(1)'].includes(rs.filter))throw Error('unmodelled filter');
   const grayscale=rs.filter==='grayscale(1)',paint=over(fg,bg),beforeBg=grayscale?gray(bg.slice(0,3)):bg.slice(0,3),beforeFg=grayscale?gray(paint):paint;
   const values=[0,255].map(v=>{const underlay=[v,v,v],background=over([...beforeBg,alpha],underlay),foreground=over([...beforeFg,alpha],underlay);return {underlay,background,foreground,ratio:ratio(foreground,background)};});
   return {kind,text:el.textContent,rowClass:row.className,color:es.color,background:es.backgroundColor,opacity:alpha,filter:rs.filter,struck:ns.textDecorationLine.includes('line-through'),threshold,minimum:Math.min(...values.map(v=>v.ratio)),values};
  });cases.push({preset:preset.id,base,variant,opacity,samples,pass:samples.every(s=>s.minimum>=s.threshold&&(s.kind==='excluded'?s.filter==='grayscale(1)'&&s.opacity===.8&&s.struck:s.kind==='seen'?s.opacity===.8&&s.struck:s.filter==='none'&&s.opacity===1&&!s.struck))});
 }
 yield preset.id;
 }
 return {pass:catalog.length>0&&cases.length===catalog.length*44&&cases.every(c=>c.pass),caseCount:cases.length,method:'Actual WASM rows from controlled host frames; opaque backings, grayscale in sRGB per CSS Filter Effects and row opacity over black/white underlays; no shadow credit. Does not assert arbitrary colours or physical native acceptance.',cases};
})()
"#;
