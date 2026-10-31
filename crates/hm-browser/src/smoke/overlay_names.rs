//! 覆盖窗各类卡名与独立行色/面色的真实层叠回归。
use super::checks::Outcome;
use super::{OpenOpts, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::J;

impl Smoke {
    pub(super) async fn overlay_name_contrast(&self) -> R<Outcome> {
        let mut runs = Vec::new();
        for (lang, width, height) in [("zh-CN", 1200, 900), ("en-US", 1366, 768)] {
            let mut opts = OpenOpts::main(width, height, lang);
            opts.page_overlay = true;
            let detail = self
                .with_page("ovl-constructed", opts, async |tab: &Tab| {
                    tab.eval(CONTRAST).await
                })
                .await?;
            runs.push(jobj! { "lang" => lang, "detail" => detail });
        }
        Ok(Outcome {
            pass: runs.iter().all(|r| r.at(&["detail", "pass"]).truthy()),
            detail: J::Arr(runs),
            expect: J::from("中英文 × 全部预设 × 7 组行色/面色/自定义字色 × 两档透明度 × 黑/白/缺图：普通/已知/未知卡名 ≥4.5；保留整行淡化的已用尽卡名 ≥3；斜体与删除线保留"),
        })
    }
}
const CONTRAST: &str = r#"(async()=>{
 const frame=()=>new Promise(requestAnimationFrame);
 const until=async p=>{const start=performance.now();while(!p()){if(performance.now()-start>5000)throw Error('overlay contrast wait');await frame();}};
 await until(()=>document.querySelector('#deck-panel .cnt-single')&&document.querySelector('#deck-panel .cnt-multi'));
 const original=window.__HM_MOCK__.getState().settings;
 const catalog=(await(await fetch('/__mock/skin-catalog')).json()).builtins;
 const rgba=s=>{if(!s.startsWith('rgb'))throw Error('unsupported colour '+s);const n=s.match(/[0-9.]+/g).map(Number);return [...n.slice(0,3),n[3]??1];};
 const over=(f,b)=>f.slice(0,3).map((v,i)=>v*f[3]+b[i]*(1-f[3]));
 const lum=c=>c.slice(0,3).map(v=>{v/=255;return v<=.04045?v/12.92:((v+.055)/1.055)**2.4}).reduce((a,v,i)=>a+v*[.2126,.7152,.0722][i],0);
 const contrast=(f,b)=>{const a=lum(f),c=lum(b);return (Math.max(a,c)+.05)/(Math.min(a,c)+.05);};
 const artImages={};for(const value of [0,255]){const canvas=document.createElement('canvas');canvas.width=256;canvas.height=59;const ctx=canvas.getContext('2d');ctx.fillStyle=`rgb(${value} ${value} ${value})`;ctx.fillRect(0,0,256,59);const image=new Image();image.src=canvas.toDataURL();await image.decode();artImages[value]=image.src;}
 const style=el=>{const s=getComputedStyle(el);return {color:s.color,background:s.backgroundColor,image:s.backgroundImage,opacity:Number(s.opacity),width:s.width,height:s.height,boxSizing:s.boxSizing,origin:s.backgroundOrigin,size:s.backgroundSize,position:s.backgroundPosition};};
 const sample=(el,row,art)=>{
   const rect=row.getBoundingClientRect(),shade=row.querySelector('.shade'),sr=shade.getBoundingClientRect(),rs=style(row),ss=style(shade),es=style(el);
   if(![1,.8].includes(rs.opacity)||getComputedStyle(row).filter!=='none'||ss.opacity!==1||!ss.image.startsWith('linear-gradient(to left,')||rs.origin!=='border-box'||rs.size!=='auto 100%')throw Error('unmodelled row '+JSON.stringify({rs,ss}));
   const stops=[...ss.image.matchAll(/(rgba?[(][^)]+[)]) ([0-9.]+)(px|%)/g)].map(m=>({color:rgba(m[1]),position:Number(m[2])*(m[3]==='%'?sr.width/100:sr.width/parseFloat(ss.width))}));
   if(stops.length!==6||stops.some(s=>s.color.slice(0,3).some((v,i)=>v!==stops[0].color[i])))throw Error('unexpected shade stops '+ss.image);
   const range=document.createRange();range.selectNodeContents(el);const textRect=range.getBoundingClientRect();
   const name=el.closest('.name'),nr=name.getBoundingClientRect(),ns=getComputedStyle(name),scale=nr.width/name.offsetWidth;const right=Math.min(textRect.right,nr.right-parseFloat(ns.paddingRight)*scale);const left=Math.max(textRect.left,nr.left+parseFloat(ns.paddingLeft)*scale);if(right-left<=2)throw Error('no visible text');const points=[left+1,(left+right)/2,right-1];
   const shadeAt=x=>{const d=sr.right-x;for(let i=1;i<stops.length;i++){const a=stops[i-1],b=stops[i];if(d<=b.position){const t=Math.max(0,Math.min(1,(d-a.position)/(b.position-a.position)));return a.color.map((v,j)=>v+(b.color[j]-v)*t);}}return stops.at(-1).color;};
   const parents=[];for(let n=el.parentElement;n&&n!==row;n=n.parentElement){const s=style(n);if(s.opacity!==1||s.image!=='none')throw Error('unmodelled text parent');parents.unshift(rgba(s.background));}
   const values=[];
   for(const x of points)for(const underlay of [[0,0,0],[255,255,255]]){
     let bg=over(rgba(rs.background),underlay);
     // 256x59 的受控 tile 仍用组件真实 auto 100% / right center；缺图沿用行底。
     if(art!==null&&x>=rect.right-rect.height*256/59)bg=[art,art,art];
     bg=over(rgba(ss.background),bg);bg=over(shadeAt(x),bg);for(const p of parents)bg=over(p,bg);
     const own=over(rgba(es.background),bg),paint=over(rgba(es.color),own);
     const visibleBg=over([...over([...own,es.opacity],bg),rs.opacity],underlay),visibleFg=over([...over([...paint,es.opacity],bg),rs.opacity],underlay);
     const ratio=contrast(visibleFg,visibleBg);if(!Number.isFinite(ratio))throw Error('nonfinite contrast');
     values.push({x,underlay,background:visibleBg,foreground:visibleFg,ratio});
   }
   return {text:el.textContent,kind:row.classList.contains('depleted')?'depleted':row.classList.contains('known')?'known':row.classList.contains('unknown')?'unknown':'normal',rowClass:row.className,elementClass:el.className,style:es,row:rs,shade:ss,stateStyle:{italic:ns.fontStyle==='italic',struck:ns.textDecorationLine.includes('line-through')},visibleText:{left,right,ellipsized:right<textRect.right},geometry:{row:rect.toJSON(),shade:sr.toJSON(),text:textRect.toJSON()},minimum:Math.min(...values.map(v=>v.ratio)),values};
 };
 const cases=[];
 const variants=[['default',{}],['dark-surface',{overlay:{surfaceRgb:'55 45 35'}}],['light-surface',{overlay:{surfaceRgb:'240 240 245'}}],['white-row',{overlay:{rowRgb:'255 255 255'}}],['black-row',{overlay:{rowRgb:'0 0 0'}}],['custom-blue',{overlay:{rowRgb:'0 0 0'},text:{onTile:'#1976d2'}}],['custom-alpha',{overlay:{rowRgb:'255 255 255'},text:{onTile:'rgba(119,119,119,.1)'}}]];
 for(const preset of catalog)for(const [variant,advanced] of variants)for(const opacity of [.4,1]){
   const settings={...original,...preset.patch,overlayOpacity:opacity,skinAdvancedJson:JSON.stringify(advanced)};
   const expected=await(await fetch('/__mock/skin-evaluate',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({settings,overlayOpacity:opacity,prefersLight:false,restoreSettings:null})})).json();
   if(!expected.valid)throw Error('invalid name test skin');
   await window.__TAURI__.core.invoke('set_setting',{patch:settings});
   await until(()=>['--hm-text-on-tile','--hm-tile-text-bg','--hm-row-rgb','--hm-surface-rgb'].every(k=>document.documentElement.style.getPropertyValue(k).trim()===expected.overlay.cssVars[k].trim()));await frame();await frame();
   const rows=['#deck-panel .row:not(.depleted)', '#opp-panel .row.known', '#opp-panel .row.unknown', '#deck-panel .row.depleted'].map(s=>{const row=document.querySelector(s);if(!row)throw Error('no row '+s);return row;});
   for(const art of [null,0,255]){
     // 只替换卡图输入，保留实际组件结构、字体、令牌、背景层、尺寸、遮罩和透明度。
     for(const row of rows)row.style.backgroundImage=art===null?'none':`url("${artImages[art]}")`;
     await frame();
     const samples=rows.map(row=>({...sample(row.querySelector('.name>span'),row,art),threshold:row.classList.contains('depleted')?3:4.5}));
     const pass=samples.every(s=>s.minimum>=s.threshold&&(!['unknown','depleted'].includes(s.kind)||(s.kind==='unknown'?s.stateStyle.italic:s.stateStyle.struck)));cases.push({preset:preset.id,variant,opacity,art,pass,minimum:Math.min(...samples.map(s=>s.minimum)),samples});
   }
 }
 return {pass:catalog.length>0&&cases.length===catalog.length*42&&cases.every(c=>c.pass),method:'Actual WASM normal/known/unknown/depleted rows; controlled black/white/missing art; computed shade, backing and row opacity over black/white row underlays. Visible name area only; ellipsis permitted. Does not credit text shadows or assert arbitrary colours.',caseCount:cases.length,cases};
})()
"#;
