//! 原生验收回归：象牙 + 深色面板仍保留浅色卡牌行，预览曾把按面板求值的浅字直接放在浅行上。

use super::checks::Outcome;
use super::{OpenOpts, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};
use serde_json::Value;

impl Smoke {
    pub(super) async fn skin_preview_contrast(&self) -> R<Outcome> {
        let mut runs = Vec::new();
        for (lang, width, height) in [("zh-CN", 820, 600), ("en-US", 1000, 700)] {
            let detail = self
                .with_page(
                    "skin-save-preset",
                    OpenOpts::main(width, height, lang),
                    async |tab: &Tab| {
                        tab.click(".nav-btn[data-tab=\"settings\"]", true).await?;
                        tab.wait_for("!!document.querySelector('.skin-preview-panel')", 5_000)
                            .await?;
                        tab.eval(CONTRAST).await
                    },
                )
                .await?;
            runs.push(jobj! { "lang" => lang, "detail" => detail });
        }
        Ok(Outcome {
            pass: runs.iter().all(|run| run.at(&["detail", "pass"]).truthy()),
            detail: Value::Array(runs),
            expect: json::js("全部内置预设 × 默认/深面/浅面/白行/黑行 × .4/1 透明度：三行卡名、数量、费用在黑白背底合成后对比度均 ≥ 4.5；中英无横向溢出；预览不写设置"),
        })
    }
}

const CONTRAST: &str = r#"(async () => {
 const frame=()=>new Promise(requestAnimationFrame);
 const until=async p=>{const start=performance.now();while(!p()){
   if(performance.now()-start>5000)throw Error('skin contrast preview did not settle');await frame();}};
 const panel=document.querySelector('.skin-preview-panel');
 const catalog=(await(await fetch('/__mock/skin-catalog')).json()).builtins;
 const original=window.__HM_MOCK__.getState().settings;
 const writes=()=>window.__HM_CALLS__.filter(c=>c.cmd==='set_setting').length;
 const beforeWrites=writes();
 const rgba=s=>{if(!/^rgba?\(/.test(s))throw Error('unsupported colour '+s);
   const a=s.match(/[\d.]+/g).map(Number);return [...a.slice(0,3),a[3]??1];};
 const over=(f,b)=>f.slice(0,3).map((v,i)=>v*f[3]+b[i]*(1-f[3]));
 const lum=c=>c.slice(0,3).map(v=>{v/=255;return v<=.04045?v/12.92:((v+.055)/1.055)**2.4})
   .reduce((a,v,i)=>a+v*[.2126,.7152,.0722][i],0);
 const ratio=(f,b)=>{const a=lum(over(f,b)),c=lum(b);return (Math.max(a,c)+.05)/(Math.min(a,c)+.05);};
 // 读取实际层叠色；费用底为纯色或旧版不透明灰阶渐变。逐级合成 alpha，透明面板分别压黑、白底。
 const sample=el=>{
   const css=getComputedStyle(el),chain=[];
   for(let n=el;n;n=n.parentElement){const style=getComputedStyle(n);
     if(n!==el&&style.backgroundImage!=='none')throw Error('unexpected ancestor image');
     chain.unshift(rgba(style.backgroundColor));if(n===panel)break;}
   let backgrounds=[[0,0,0],[255,255,255]].map(b=>chain.reduce((bg,fg)=>over(fg,bg),b));
   if(css.backgroundImage!=='none'){
     if(!el.classList.contains('skin-preview-cost')||!css.backgroundImage.startsWith('linear-gradient('))
       throw Error('unsupported text background '+css.backgroundImage);
     backgrounds=(css.backgroundImage.match(/rgba?\([^)]+\)/g)||[]).map(rgba);
     // 现有费用渐变的各通道同向变化，端点覆盖亮度极值；拒绝未建模的新配方。
     if(backgrounds.length!==2||backgrounds.some(c=>c[3]!==1)||
       ![1,-1].some(sign=>[0,1,2].every(i=>sign*(backgrounds[1][i]-backgrounds[0][i])>=0)))
       throw Error('unsupported cost gradient');
   }
   const fg=rgba(css.color),minimum=Math.min(...backgrounds.map(b=>ratio(fg,b)));
   if(!Number.isFinite(minimum))throw Error('invalid contrast calculation');
   return {text:el.textContent,color:css.color,background:css.backgroundColor,image:css.backgroundImage,
     backgrounds,minimum,pass:minimum>=4.5};
 };
 const variants=[['default',{}],['dark-surface',{surfaceRgb:'55 45 35'}],
   ['light-surface',{surfaceRgb:'240 240 245'}],['white-row',{rowRgb:'255 255 255'}],['black-row',{rowRgb:'0 0 0'}]];
 const cases=[];
 for(const preset of catalog)for(const [variant,overlay] of variants)for(const opacity of [.4,1]){
   const settings={...original,...preset.patch,overlayOpacity:opacity,skinAdvancedJson:JSON.stringify({overlay})};
   const expected=await(await fetch('/__mock/skin-evaluate',{method:'POST',headers:{'Content-Type':'application/json'},
     body:JSON.stringify({settings,overlayOpacity:opacity,prefersLight:false})})).json();
   if(!expected.valid)throw Error('invalid test skin '+preset.id+'/'+variant);
   window.__HM_MOCK__.patchState({settings});
   const alpha=Math.max(opacity,expected.overlayMinAlpha);
   await until(()=>['--hm-surface-rgb','--hm-row-rgb','--hm-text','--hm-text-2'].every(
     k=>panel.style.getPropertyValue(k).trim()===expected.overlay.cssVars[k].trim())&&
     Number(panel.style.getPropertyValue('--panel-alpha'))===alpha);
   await frame();await frame();
   const samples=[...panel.querySelectorAll('.skin-preview-name,.skin-preview-count,.skin-preview-cost')].map(sample);
   const fits=[...panel.querySelectorAll('.skin-preview-row')].every(row=>row.scrollWidth<=row.clientWidth);
   cases.push({preset:preset.id,variant,opacity,alpha,minimum:Math.min(...samples.map(s=>s.minimum)),fits,
     pass:samples.length===9&&samples.every(s=>s.pass)&&fits,samples});
 }
 return {pass:catalog.length>0&&cases.every(c=>c.pass)&&writes()===beforeWrites,
   presets:catalog.map(p=>p.id),caseCount:cases.length,writesBefore:beforeWrites,writesAfter:writes(),cases};
})()"#;
