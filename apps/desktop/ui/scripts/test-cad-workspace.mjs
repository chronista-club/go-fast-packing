/** design 39: CAD の作業場を実 App + WKWebView で検証する。境界だけ疑似 IPC、実案件・会話エンジンは使わない。
 *  使い方: node apps/desktop/ui/scripts/test-cad-workspace.mjs [PNG保存先] [幅] [高さ]
 *  環境変数 GFP_CAD_FIXTURE_DIR に `gfp-plan` が描いた `GFP/plan-*.svg` を持つ案件のコピーを指すと、本物の図（階・3D・展開図）で
 *  図面パネルと 3D の大きさも確かめる。無ければ小さな架空の SVG を使う。
 *  GFP_CAD_HTML_OUT=<path> を付けると、検査のページを書き出すだけで終える（WKWebView を起こさない）。
 *  GFP_CAD_SNAPSHOT=axo を付けると、立体で壁を選んだ状態を撮って終える（架空の図のときだけ。残りの検査は走らない）。
 *  GFP_CAD_SNAPSHOT=preview は、平面で値を入れてプレビューしている状態を撮って終える。
 *  GFP_CAD_SNAPSHOT=drag は、平面で通り芯をドラッグしている途中（仮の線と見出しが出ている状態）を撮って終える。 */
import { build } from 'esbuild';
import { solidPlugin } from './solid-plugin.mjs';
import { mkdtempSync, readdirSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';
import { spawnSync } from 'node:child_process';

if (process.platform !== 'darwin') throw new Error('macOS WKWebView が必要です');
const directory = mkdtempSync(join(tmpdir(), 'gfp-cad-workspace-'));
const snapshot = process.argv[2] ?? '';
const width = Number(process.argv[3] ?? 1280);
const height = Number(process.argv[4] ?? 900);
const fixtureDir = process.env.GFP_CAD_FIXTURE_DIR ?? '';
// 本物の図があればそれを使う（階名はファイル名 `plan-<階>.svg` から）。無ければ null = 架空の SVG。
const realSheets = fixtureDir ? readdirSync(join(fixtureDir, 'GFP')).filter(f => /^plan-.+\.svg$/.test(f)).sort()
  .map(f => ({floor: f.slice('plan-'.length, -'.svg'.length), path: 'GFP/' + f, svg: readFileSync(join(fixtureDir, 'GFP', f), 'utf8')})) : null;
if (realSheets && !realSheets.length) throw new Error('GFP_CAD_FIXTURE_DIR に plan-*.svg がありません');
try {
  const bundle = await build({
    stdin: {contents: `
      import { render } from '@solidjs/web'; import { createComponent, flush } from 'solid-js';
      import App from './src/App';
      const origClick = HTMLElement.prototype.click;
      HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
      const origDispatch = EventTarget.prototype.dispatchEvent;
      EventTarget.prototype.dispatchEvent = function(e) { const r = origDispatch.call(this, e); try { flush(); } catch {} return r; };
      import { Box3, OrthographicCamera } from 'three';
      import { fitOrbitCamera, makeOrbitModel, pickOrbit, readOrbitScene, sceneUpTo } from './src/apps/cad/orbit';
      const results={}; const calls=[]; const saved=new Map();
      const emit=(name,detail)=>window.dispatchEvent(new CustomEvent(name,{detail}));
      const post=value=>window.webkit.messageHandlers.result.postMessage(JSON.stringify(value));
      const check=(name,value)=>{results[name]=!!value;if(!value)throw new Error(name);};
      const tick=()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
      const button=(text,root=document)=>Array.from(root.querySelectorAll('button')).find(b=>b.textContent.trim()===text);
      // 架空の図: 階 2 枚・3D・展開図 1 枚。壁 1 本と室名だけの小さな SVG（実案件の図ではない）。
      const svg=(label)=>\`<svg xmlns="http://www.w3.org/2000/svg" width="420" height="300" viewBox="0 0 420 300"><rect x="20" y="20" width="380" height="260" fill="none" stroke="#222" stroke-width="4"/><text x="40" y="60" font-size="20" fill="#222">\${label}</text></svg>\`;
      // 架空の立体（単位 3b）: 1F の床（居間）と南北の壁。壁の箱は cad-plan と同じ頂点順。名前は下の架空の幾何（W-S・居間）と揃える。
      const box=(x0,y0,x1,y1,z0,z1)=>{const f=[[x0,y0],[x1,y0],[x1,y1],[x0,y1]];const out=[];
        for(const [z,faces] of [[z1,[[0,1,2],[0,2,3]]],[z0,[[2,1,0],[3,2,0]]]])for(const t of faces)for(const i of t)out.push([f[i][0],f[i][1],z]);
        for(let e=0;e<4;e++){const a=f[e],b=f[(e+1)%4];out.push([a[0],a[1],z0],[b[0],b[1],z0],[b[0],b[1],z1],[a[0],a[1],z0],[b[0],b[1],z1],[a[0],a[1],z1]);}
        return out;};
      const slab=(z)=>[[0,0,z],[4000,0,z],[4000,3000,z],[0,0,z],[4000,3000,z],[0,3000,z]];
      const wallColor=[244,241,234];
      // 保存済みの 3D の図に入っている形（1F だけ。階の一覧や開口を持たない、以前の cad-plan が描いた形）。
      const fakeScene={version:1,units:'mm',building:'架空の家',top:'1F',from:'se',meshes:[
        {kind:'floor',floor:'1F',name:'居間',color:[226,212,182],vertices:slab(2)},
        {kind:'wall',floor:'1F',name:'W-S',color:wallColor,vertices:box(0,-60,4000,60,0,2400)},
        {kind:'wall',floor:'1F',name:'W-N',color:wallColor,vertices:box(0,2940,4000,3060,0,2400)}]};
      // 文書から届く今の形（native が cad-plan の orbit_scene で配る形）。2 階建てで、1F の南の壁に扉 D1。northThickness で北の壁の厚さを変えられる。
      const liveScene=(northThickness=120)=>({version:1,units:'mm',building:'架空の家',top:'2F',from:'se',
        floors:[{name:'1F',level:0,height:2400},{name:'2F',level:2400,height:2400}],
        meshes:[
          {kind:'floor',floor:'1F',name:'居間',color:[226,212,182],vertices:slab(2)},
          {kind:'wall',floor:'1F',name:'W-S',color:wallColor,vertices:box(0,-60,1100,60,0,2400)},
          {kind:'wall',floor:'1F',name:'W-S',color:wallColor,vertices:box(1900,-60,4000,60,0,2400)},
          {kind:'wall',floor:'1F',name:'W-S',color:wallColor,vertices:box(1100,-60,1900,60,2000,2400)},
          {kind:'wall',floor:'1F',name:'W-N',color:wallColor,vertices:box(0,3000-northThickness/2,4000,3000+northThickness/2,0,2400)},
          {kind:'floor',floor:'2F',name:'寝室',color:[226,212,182],vertices:slab(2402)},
          {kind:'wall',floor:'2F',name:'W-N',color:wallColor,vertices:box(0,2940,4000,3060,2400,4800)}],
        openings:[{floor:'1F',name:'D1',wall:'W-S',kind:'door',vertices:box(1100,-60,1900,60,0,2000)}]});
      const svg3d=()=>svg('架空 3D').replace('</svg>','<metadata id="gfp-orbit-scene" data-encoding="base64">'+btoa(unescape(encodeURIComponent(JSON.stringify(fakeScene))))+'</metadata></svg>');
      const realSheets=${JSON.stringify(realSheets)};
      const sheets=realSheets ? realSheets.map(s=>({...s,mtime_ms:Date.now()})) : [
        {floor:'1F',path:'GFP/plan-1F.svg',mtime_ms:Date.now(),svg:svg('架空 1F')},
        {floor:'2F',path:'GFP/plan-2F.svg',mtime_ms:Date.now(),svg:svg('架空 2F')},
        {floor:'3D',path:'GFP/plan-3D.svg',mtime_ms:Date.now(),svg:svg3d()},
        {floor:'展開-和室',path:'GFP/plan-展開-和室.svg',mtime_ms:Date.now(),svg:svg('架空 和室 展開図')},
      ];
      const floors=sheets.filter(s=>s.floor!=='3D' && !s.floor.startsWith('展開-')).map(s=>s.floor);
      const elevs=sheets.filter(s=>s.floor.startsWith('展開-')).map(s=>s.floor.slice(3)+' 展開図');
      // 検証結果（design 39 単位2）。階名は図から。室名・面積は架空で、実案件の値ではない。
      const report={errors:[],warnings:[{message:floors[0]+': 外壁の輪と Σ部屋 の差 1.00 ㎡'}],floors:floors.map((name,i)=>({name,floor_area_m2:50+i,rooms_area_m2:49+i,
        rooms:[{name:'居間',use:'ldk',area_m2:20,floor_area:true},{name:'和室',use:null,area_m2:12,floor_area:true},{name:'バルコニー',use:'balcony',area_m2:3,floor_area:false}],
        spans_x:[['X1-X2',1820]],spans_y:[['Y1-Y2',2730]],underlay:i===0?'意匠/平面.pdf p.1':null,sketch_lines:i===0?29:0,
        elevations:i===0?[{name:'居間',room:'居間',height_mm:2400,faces:[],wall_gross_m2:30,openings_m2:4,wall_net_m2:26,to_confirm:['東: 左から 1 つ目は差引'],
          quantity_scope:{finishes:[{part:'壁',specified:true,spec:'ビニルクロス'},{part:'天井',specified:false,spec:null},{part:'床',specified:false,spec:null},{part:'廻り縁',specified:false,spec:null},{part:'幅木',specified:true,spec:null}],
            openings:[{face:'東',ordinal:1,name:'窓',span:1,keep:null}],to_confirm:['天井・床・廻り縁は finish が無く行にしない']}}]:[]}))};
      const exportsList=[{path:'GFP/plan.pdf',kind:'pdf',mtime_ms:Date.now(),size:61440}];
      // 単位 3a: 階の図に当たり判定の幾何を添える（SVG 座標、viewBox は図から読む。架空の値で、図の線とは一致しない）。
      const vb=(svgText)=>{const m=svgText.match(/viewBox="([^"]+)"/);return m?m[1].trim().split(' ').filter(Boolean).map(Number):[0,0,1000,1000];};
      const geometryFor=(svgText)=>{const [x0,y0,w,h]=vb(svgText);const cx=x0+w/2,cy=y0+h/2;return {view_box:[x0,y0,w,h],
        points:[{name:'A',x:cx-w/4,y:cy+h/4,doc_x:0,doc_y:0},{name:'B',x:cx+w/4,y:cy+h/4,doc_x:4000,doc_y:0}],grid:{x:[{name:'X1',x:cx-w/4,at_mm:0,line:[[cx-w/4,y0+h*0.08],[cx-w/4,y0+h*0.92]],bubble:{center:[cx-w/4,y0+h*0.04],radius:h*0.03}}],y:[]},
        walls:[{name:'W-S',kind:'exterior',thickness_mm:120,from:'A',to:'B',axis:[[cx-w/4,cy+h/4],[cx+w/4,cy+h/4]],polygon:[[cx-w/4,cy+h/4+60],[cx+w/4,cy+h/4+60],[cx+w/4,cy+h/4-60],[cx-w/4,cy+h/4-60]]}],
        openings:[{name:'D1',kind:'door',wall:'W-S',at_mm:1500,width_mm:800,polygon:[[cx-w/20,cy+h/4+60],[cx+w/20,cy+h/4+60],[cx+w/20,cy+h/4-60],[cx-w/20,cy+h/4-60]]}],
        rooms:[{name:'居間',use:'ldk',polygon:[[cx-w/4,cy+h/4],[cx+w/4,cy+h/4],[cx+w/4,cy-h/4],[cx-w/4,cy-h/4]]}]};};
      // 2 枚目の階は「文書より古い図」（幾何なし・stale）。理由の表示と描き直しの導線を見る（1 枚目には層を出す）。
      const sheetsWithGeometry=sheets.map(s=>floors.includes(s.floor)?(s.floor===floors[1]?{...s,stale:true}:{...s,geometry:geometryFor(s.svg)}):s);
      // 単位 3b: 架空の図では、文書から導いた立体と階ごとの今の値も配る（本物の図のときは保存済みの図の中の形だけ = 文書を読めないときの互換表示）。
      const floorValues=floors.map(name=>({floor:name,geometry:geometryFor(sheets.find(s=>s.floor===name).svg)}));
      const planWith=(orbit)=>({project_id:'a',view:{documents:[{path:'GFP/plan.gfp',mtime_ms:Date.now(),sheets:sheetsWithGeometry,report,exports:exportsList,...(realSheets?{}:{orbit,floors:floorValues})}],error:null}});
      const plan=planWith(liveScene());
      // 単位 3c: 画面のコマンドで直す検査のための、架空の native の状態（本文の版・壁の厚さ・履歴）。応答はこの検査が代わりに返す（境界だけ疑似）。
      const state={version:'v1',thickness:120,entries:[{id:'h0',at_ms:Date.now(),actor:'external',label:'履歴を取り始める前の文書',version:'v1'}],head:0};
      const resetState=()=>{state.version='v1';state.thickness=120;state.entries=state.entries.slice(0,1);state.head=0;};
      const thick=(g,t)=>g?{...g,walls:g.walls.map(w=>({...w,thickness_mm:t}))}:g;
      const planNow=()=>{const d=plan.view.documents[0];return {project_id:'a',view:{documents:[{...d,version:state.version,
        history:{entries:state.entries,head:state.head,total:state.entries.length,can_undo:state.head>0,can_redo:state.head<state.entries.length-1,external_change:false},
        sheets:d.sheets.map(s=>({...s,geometry:thick(s.geometry,state.thickness)})),floors:(d.floors??[]).map(f=>({...f,geometry:thick(f.geometry,state.thickness)}))}],error:null}};};
      const editLabel=(c)=>c.op==='remove_opening'?'階 '+c.floor+' の開口 "'+c.name+'" を消す':c.op==='move_grid'?'grid の '+c.axis+' "'+c.name+'" を '+c.at+' へ':'階 1F の wall "'+c.name+'" を thickness='+c.thickness+' へ';
      // 単位 3d: 通り芯を動かした後の形（架空の図では、図の座標と文書の mm は同じ刻み）。壁の厚さのコマンドは、厚さだけ変える。
      const moved=(l,axis,by)=>({...l,[axis]:l[axis]+by,at_mm:l.at_mm+by,line:l.line.map(([x,y])=>axis==='x'?[x+by,y]:[x,y+by]),
        ...(l.bubble?{bubble:{...l.bubble,center:axis==='x'?[l.bubble.center[0]+by,l.bubble.center[1]]:[l.bubble.center[0],l.bubble.center[1]+by]}}:{})});
      const applied=(g,c)=>!g?g:c.op==='remove_opening'?{...g,openings:g.openings.filter(o=>o.name!==c.name)}:c.op==='move_grid'?{...g,grid:{...g.grid,[c.axis]:g.grid[c.axis].map(l=>l.name===c.name?moved(l,c.axis,c.at-l.at_mm):l)}}:thick(g,c.thickness);
      const sources={project_id:'a',scanning:false,snapshot:{id:'s',taken_at:'2026-11-09T00:00:00Z',confidence:'exact',files:[{path:'意匠/平面.pdf',kind:'pdf',size:1,mtime_ms:1,status:'indexed'}],sheets:[]}};
      const activate=id=>{
        emit('gfp:echoes-sessions',{active_project_id:id,projects:[{id:'a',name:'サンプル案件 A',engine:'claude',last_active_ms:Date.now()},{id:'b',name:'サンプル案件 B',engine:'claude',last_active_ms:Date.now()}]});
        emit('gfp:pane-state',{project_id:id,pane:saved.get(id) ?? null});
      };
      window.__GFP_TITLEBAR__=true;
      window.ipc={postMessage(raw){
        const request=JSON.parse(raw);calls.push(request);
        const c=request.cmd;
        if(request.kind!=='pane')return;
        queueMicrotask(()=>{
          if(c.type==='screen_changed'){
            saved.set(c.project_id,{last_screen:c.screen,companion_open:c.companion_open,companion_side:c.companion_side,estimate_session_id:c.estimate_session_id,estimate_step:c.estimate_step,cad_step:c.cad_step});
            emit('gfp:pane-saved',{project_id:c.project_id,request_id:c.request_id,error:null});
          }
          if(c.type==='plan_preview')emit('gfp:plan-preview',{project_id:c.project_id,request_id:c.request_id,error:null,preview:{document:c.document,base_version:state.version,command:c.command,summary:editLabel(c.command),
            report:{...report,floors:report.floors.map(f=>({...f,rooms:f.rooms.map((r,i)=>i===0?{...r,area_m2:r.area_m2-0.5}:r)}))},
            floors:planNow().view.documents[0].floors.map(f=>({...f,geometry:applied(f.geometry,c.command),svg:svg('プレビューの図')})),orbit:liveScene(300)}});
          if(c.type==='plan_adopt'){state.thickness=c.command.thickness;state.version='v'+(state.entries.length+1);
            state.entries=[...state.entries.slice(0,state.head+1),{id:'h'+state.entries.length,at_ms:Date.now(),actor:'gui',label:editLabel(c.command),version:state.version}];state.head=state.entries.length-1;
            // native と同じ順: 新しい版の図面文書を配り直してから、結果を返す。
            emit('gfp:plan',planNow());emit('gfp:plan-edit',{project_id:c.project_id,request_id:c.request_id,error:null,conflict:false});}
          if(c.type==='plan_undo'||c.type==='plan_redo'){state.head+=c.type==='plan_undo'?-1:1;state.version=state.entries[state.head].version;state.thickness=state.head===0?120:150;
            emit('gfp:plan',planNow());emit('gfp:plan-edit',{project_id:c.project_id,request_id:c.request_id,error:null,conflict:false});}
          if(c.type==='workflow')emit('gfp:workflow',{project_id:c.project_id,request_id:c.request_id,error:null,data:{ledger:{version:1,revision:0,tasks:[{id:'cad-task',tool:'cad',title:'図面の確認',instructions:'土間厚を確認',status:'todo',source:null,origin_task_id:null,created_at:'today',updated_at:'today'}]},gfp_dir:'/fixture/'+c.project_id+'/GFP',box_source:null}});
        });
      }};
      window.addEventListener('error',e=>post({error:e.message,errorAt:(e.filename||'')+':'+e.lineno+':'+e.colno,errorStack:e.error&&e.error.stack?String(e.error.stack).slice(0,600):null,...results}));
      window.addEventListener('unhandledrejection',e=>post({error:'unhandledrejection: '+String(e.reason&&e.reason.stack||e.reason),...results}));
      // 検証のためだけに、描いた絵を後から読めるようにする（選んだ部材が実際に色づいて描かれたかを画素で見る）。App の描き方は変えない。
      {const getContext=HTMLCanvasElement.prototype.getContext;
       HTMLCanvasElement.prototype.getContext=function(type,attrs){return getContext.call(this,type,String(type).startsWith('webgl')?{...attrs,preserveDrawingBuffer:true}:attrs);};}
      let dispose; try { dispose=render(()=>createComponent(App,{}),document.getElementById('root')); } catch(e) {post({mountError:String(e),stack:e.stack});throw e;}
      (async()=>{try {
        await tick(); activate('a'); await tick();
        const draft=document.querySelector('.chat-input textarea');draft.value='この下書きを保持';draft.dispatchEvent(new Event('input',{bubbles:true}));
        const picker=()=>document.querySelector('button[aria-label="画面を切り替え"]');
        picker().click();await tick();document.querySelector('[role="menuitemradio"][data-screen="cad"]').click();await tick();
        const ws=()=>document.querySelector('.cad-workspace');
        const steps=()=>Array.from(document.querySelectorAll('.cad-workspace [aria-label="CADのSTEP"] button'));
        const current=()=>document.querySelector('.cad-workspace [aria-label="CADのSTEP"] [aria-current="step"]')?.textContent;
        const tabs=()=>Array.from(document.querySelectorAll('.cad-workspace [role="tab"]')).map(t=>t.textContent.trim());
        check('workspace',!!ws() && steps().map(b=>b.textContent).join('/')==='手書き・下図/平面/立体/展開図/数量/清書' && current()==='手書き・下図');
        check('tasksInside',!!ws().querySelector('details.estimate-work-tasks [name="task-title"]'));
        check('emptyGuide',ws().textContent.includes('手書き図面から CAD に落とし込む'));
        emit('gfp:plan',plan);emit('gfp:sources',sources);await tick();
        // 単位2: 下図 STEP の資料選択と階の表示。
        check('underlayPanel',!!ws().querySelector('select[aria-label="下図にする資料"] option[value="意匠/平面.pdf"]') && ws().textContent.includes('候補線 29 本'));
        check('underlayFloors',tabs().join('/')===floors.join('/') && !!ws().querySelector('.planpane-img'));
        steps()[1].click();await tick();check('planFloors',current()==='平面' && tabs().join('/')===floors.join('/') && saved.get('a')?.cad_step==='plan');
        check('planReport',!!ws().querySelector('[aria-label="検証の注意"]') && ws().querySelectorAll('[aria-label="'+floors[0]+' の部屋"] tbody tr').length===3 && ws().textContent.includes('床面積に入らない'));
        // 単位 3a: 当たり判定の層は <img> と同じ箱に重なり（1px 以内）、壁を押すと選択の札が出て、外すと消える。
        {const img=ws().querySelector('.planpane-img').getBoundingClientRect();const ov=ws().querySelector('svg.planpane-overlay').getBoundingClientRect();
         const near=(a,b)=>Math.abs(a-b)<=1;
         check('overlayAligned',near(img.left,ov.left)&&near(img.top,ov.top)&&near(img.width,ov.width)&&near(img.height,ov.height)&&img.width>100);
         ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]').dispatchEvent(new MouseEvent('click',{bubbles:true}));await tick();
         check('selectWall',!!ws().querySelector('.cad-selection') && ws().querySelector('.cad-selection').textContent.includes('壁 W-S') && ws().querySelector('svg.planpane-overlay [data-name="W-S"]').classList.contains('selected'));
         // 強調が実際に描かれている（塗りが透明でなく、多角形が図の箱の中に見える大きさで置かれている）。
         {const sel=ws().querySelector('svg.planpane-overlay [data-name="W-S"]');const cs=getComputedStyle(sel);const r=sel.getBoundingClientRect();const im=ws().querySelector('.planpane-img').getBoundingClientRect();
          results.selectedStyle={fill:cs.fill,stroke:cs.stroke,strokeWidth:cs.strokeWidth,rect:[Math.round(r.left),Math.round(r.top),Math.round(r.width),Math.round(r.height)],img:[Math.round(im.left),Math.round(im.top),Math.round(im.width),Math.round(im.height)],overlayDisplay:getComputedStyle(ws().querySelector('svg.planpane-overlay')).display,overlayZ:getComputedStyle(ws().querySelector('svg.planpane-overlay')).zIndex,imgPos:getComputedStyle(ws().querySelector('.planpane-img')).position};
          check('selectedStyled',cs.fill!=='transparent' && cs.fill!=='rgba(0, 0, 0, 0)' && r.width>10 && r.height>2 && r.left>=im.left-1 && r.right<=im.right+1);}
         const th=ws().querySelector('input[aria-label="厚さ (mm)"]');th.value='150';th.dispatchEvent(new Event('input',{bubbles:true}));await tick();
         // 相談文は入力欄が空のときだけ入る（下書きは置き換えない）。ここでは一度空にしてから頼み、後で下書きを戻す。
         document.querySelector('.chat-input textarea').value='';document.querySelector('.chat-input textarea').dispatchEvent(new Event('input',{bubbles:true}));await tick();
         button('この修正をチャットで頼む',ws()).click();await tick();
         check('editPrompt',document.querySelector('.chat-input textarea').value.includes('thickness=150') && !calls.some(r=>r.cmd?.type==='submit'));
         // チャットを畳む・開くと器の幅（1000px 以下では高さ）だけが変わる。図の大きさが変わらなくても層は図に重なったまま。
         {const frames=n=>new Promise(r=>{const step=()=>n-->0?requestAnimationFrame(step):r();step();});const toggle=document.querySelector('.companion-toggle');
          toggle.click();await tick();await frames(2);
          const img2=ws().querySelector('.planpane-img').getBoundingClientRect();const ov2=ws().querySelector('svg.planpane-overlay').getBoundingClientRect();
          results.afterToggle={img:[Math.round(img2.left),Math.round(img2.top),Math.round(img2.width),Math.round(img2.height)],overlay:[Math.round(ov2.left),Math.round(ov2.top),Math.round(ov2.width),Math.round(ov2.height)]};
          check('overlayAlignedAfterToggle',near(img2.left,ov2.left)&&near(img2.top,ov2.top)&&near(img2.width,ov2.width)&&near(img2.height,ov2.height)&&img2.width>100);
          toggle.click();await tick();await frames(2);}
         document.querySelector('.chat-input textarea').value='この下書きを保持';document.querySelector('.chat-input textarea').dispatchEvent(new Event('input',{bubbles:true}));
         button('選択を外す',ws()).click();await tick();check('deselect',!ws().querySelector('.cad-selection'));
         // 古い図の階: 層は無く、理由と「描き直しをチャットで頼む」が出て、押すと plan_render の相談文（送信なし）。見終えたら 1 枚目へ戻す。
         if(floors[1]){const tabButtons=()=>Array.from(ws().querySelectorAll('[role="tab"]'));tabButtons().find(t=>t.textContent.trim()===floors[1]).click();await tick();
          check('staleNotice',!ws().querySelector('svg.planpane-overlay') && ws().textContent.includes('図面文書より古い') && !!button('描き直しをチャットで頼む',ws()));
          document.querySelector('.chat-input textarea').value='';document.querySelector('.chat-input textarea').dispatchEvent(new Event('input',{bubbles:true}));await tick();
          button('描き直しをチャットで頼む',ws()).click();await tick();
          check('stalePrompt',document.querySelector('.chat-input textarea').value.includes('plan_render') && document.querySelector('.chat-input textarea').value.includes('"'+floors[1]+'"') && !calls.some(r=>r.cmd?.type==='submit'));
          document.querySelector('.chat-input textarea').value='この下書きを保持';document.querySelector('.chat-input textarea').dispatchEvent(new Event('input',{bubbles:true}));
          tabButtons().find(t=>t.textContent.trim()===floors[0]).click();await tick();}}
        // 図の器: 図は器の幅に収まり、器は潰れない（#173 で落ちた規則を戻した、design 39）。
        {const canvas=ws().querySelector('.planpane-canvas').getBoundingClientRect();const img=ws().querySelector('.planpane-img').getBoundingClientRect();
         check('planFits',canvas.height>=300 && img.width>100 && img.width<=canvas.width+1 && img.height<=canvas.height+1);}
        // 単位 3c: 値を入れてプレビューし、採用で書く。履歴で取り消し、やり直す。通り芯を図の上で選ぶ。
        if(!realSheets){
         const card=()=>ws().querySelector('.cad-selection');
         const heading=()=>card()?.querySelector('h3')?.textContent ?? '';
         const shown=()=>decodeURIComponent(escape(atob(ws().querySelector('.planpane-img').getAttribute('src').split(',')[1])));
         const history=()=>ws().querySelector('[aria-label="履歴"]');
         const aligned=()=>{const img=ws().querySelector('.planpane-img').getBoundingClientRect();const ov=ws().querySelector('svg.planpane-overlay').getBoundingClientRect();
           const near=(a,b)=>Math.abs(a-b)<=1;return near(img.left,ov.left)&&near(img.top,ov.top)&&near(img.width,ov.width)&&near(img.height,ov.height);};
         emit('gfp:plan',planNow());await tick();
         ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]').dispatchEvent(new MouseEvent('click',{bubbles:true}));await tick();
         check('editPreviewNeedsChange',button('プレビュー',ws()).disabled && !!history() && history().querySelectorAll('li').length===1 && button('取り消す',ws()).disabled);
         const th=ws().querySelector('input[aria-label="厚さ (mm)"]');th.value='150';th.dispatchEvent(new Event('input',{bubbles:true}));await tick();
         button('プレビュー',ws()).click();await tick();await tick();
         results.editPreview={banner:!!ws().querySelector('.cad-preview-banner'),figure:shown().includes('プレビューの図'),heading:heading(),changes:ws().querySelector('[aria-label="面積の変化"]')?.textContent ?? null};
         check('editPreviewShown',results.editPreview.banner && results.editPreview.figure && heading().includes('厚さ 120 mm') && !!results.editPreview.changes && !button('採用する',ws()).disabled);
         check('editPreviewLayout',document.documentElement.scrollWidth<=innerWidth && aligned());
         check('editPreviewNotWritten',!calls.some(r=>r.cmd?.type==='plan_adopt') && state.version==='v1');
         // GFP_CAD_SNAPSHOT=preview のときは、プレビュー中の画面を撮って終える（見た目の確認用）。
         if(${JSON.stringify(process.env.GFP_CAD_SNAPSHOT ?? '')}==='preview'){card().scrollIntoView({block:'center'});await tick();post({ok:true,snapshot:'preview',...results});return;}
         button('採用する',ws()).click();await tick();await tick();
         check('editAdopted',!ws().querySelector('.cad-preview-banner') && ws().textContent.includes('採用しました') && heading().includes('厚さ 150 mm') && th.value==='150' && button('プレビュー',ws()).disabled);
         check('editHistoryGrew',history().querySelectorAll('li').length===2 && history().querySelector('li').textContent.includes('画面') && history().querySelector('li').textContent.includes('いまの版') && !button('取り消す',ws()).disabled && button('やり直す',ws()).disabled);
         button('取り消す',ws()).click();await tick();await tick();
         check('editUndone',ws().textContent.includes('取り消しました') && heading().includes('厚さ 120 mm') && !button('やり直す',ws()).disabled && history().querySelector('li').textContent.includes('取り消し済み'));
         button('やり直す',ws()).click();await tick();await tick();
         check('editRedone',ws().textContent.includes('やり直しました') && heading().includes('厚さ 150 mm') && button('やり直す',ws()).disabled);
         // 通り芯: 描かれた線の上の太い透明な線が当たり。図の箱の中にあり、選ぶと色が付いて札に位置の欄が出る。
         {const line=ws().querySelector('svg.planpane-overlay line[data-kind="grid_x"][data-name="X1"]');const r=line.getBoundingClientRect();const im=ws().querySelector('.planpane-img').getBoundingClientRect();
          results.gridLine={rect:[Math.round(r.left),Math.round(r.top),Math.round(r.width),Math.round(r.height)],img:[Math.round(im.left),Math.round(im.top),Math.round(im.width),Math.round(im.height)],before:getComputedStyle(line).stroke};
          check('gridLineOverFigure',r.height>im.height*0.5 && r.left>=im.left-1 && r.right<=im.right+1 && r.top>=im.top-1 && r.bottom<=im.bottom+1);
          line.dispatchEvent(new MouseEvent('click',{bubbles:true}));await tick();
          results.gridLine.after=getComputedStyle(line).stroke;
          check('gridSelected',heading()==='通り芯 X1（X 方向、位置 0 mm）' && line.classList.contains('selected') && results.gridLine.after!==results.gridLine.before && !!ws().querySelector('input[aria-label="通り芯の位置 (mm)"]'));
          const at=ws().querySelector('input[aria-label="通り芯の位置 (mm)"]');at.value='100';at.dispatchEvent(new Event('input',{bubbles:true}));await tick();
          check('gridPreviewReady',!button('プレビュー',ws()).disabled);}
         // 単位 3d（一切れ目）: 通り芯を図の上でドラッグする。動かす先を仮に示し、離すと欄に値が入ってプレビューが出る。図面文書には書かない。
         // 押す・動かす・離すは、作り物の PointerEvent で送る（実際のマウスではない）。
         {const overlay=()=>ws().querySelector('svg.planpane-overlay');
          const line=()=>overlay().querySelector('line[data-kind="grid_x"][data-name="X1"]');
          const fire=(target,type,x,y)=>target.dispatchEvent(new PointerEvent(type,{clientX:x,clientY:y,button:0,buttons:type==='pointerup'?0:1,pointerId:1,pointerType:'mouse',isPrimary:true,bubbles:true,cancelable:true}));
          const previews=()=>calls.filter(r=>r.cmd?.type==='plan_preview');
          const middle=(el)=>{const r=el.getBoundingClientRect();return [r.left+r.width/2,r.top+r.height/2];};
          // 図の 1 px が何 mm か（架空の図は 420 × 300）。層は図と同じ箱に重なっている（overlayAligned）。
          const scaleNow=()=>{const im=ws().querySelector('.planpane-img').getBoundingClientRect();return Math.max(420/im.width,300/im.height);};
          const at=()=>ws().querySelector('input[aria-label="通り芯の位置 (mm)"]');
          {const bubble=overlay().querySelector('circle.bubble[data-kind="grid_x"][data-name="X1"]');const b=bubble?.getBoundingClientRect();const l=line().getBoundingClientRect();
           results.dragCursor={cursor:getComputedStyle(line()).cursor,bubbleCursor:bubble?getComputedStyle(bubble).cursor:null,bubble:b?[Math.round(b.left),Math.round(b.top),Math.round(b.width),Math.round(b.height)]:null};
           // 掴める図形は、動く向きの指の形。丸い記号は線の上の端にあり、線と一緒に選ばれている。
           check('dragHandles',overlay().classList.contains('draggable') && results.dragCursor.cursor==='ew-resize' && results.dragCursor.bubbleCursor==='ew-resize'
             && b.width>4 && Math.abs((b.left+b.width/2)-(l.left+l.width/2))<=1 && b.bottom<=l.top+1 && bubble.classList.contains('selected'));}
          const scale=scaleNow();const [x,y]=middle(line());const before=previews().length;
          // 右へ 60 px、下へ 25 px。通り芯 X は横の動きだけ数える。値は 10 mm 刻み（元の位置は 0）。
          const want=Math.round(60*scale/10)*10;
          fire(line(),'pointerdown',x,y);fire(line(),'pointermove',x+60,y+25);await tick();
          {const ghost=overlay().querySelector('.planpane-drag');const label=overlay().querySelector('.planpane-drag-label');
           const g=ghost?.querySelector('line')?.getBoundingClientRect();const t=label?.getBoundingClientRect();const o=overlay().getBoundingClientRect();
           results.drag={scale,want,label:label?.textContent ?? null,ghostX:g?Math.round((g.left+g.width/2)*10)/10:null,expectX:Math.round((x+want/scale)*10)/10,
             labelRect:t?[Math.round(t.left),Math.round(t.top),Math.round(t.width),Math.round(t.height)]:null,pointer:[Math.round(x+60),Math.round(y+25)],fontPx:label?Math.round(parseFloat(getComputedStyle(label).fontSize)/scale*10)/10:null};
           // 仮の線は、丸めた後の値の位置。見出しは指の近くで、層の中に収まり、画面で 13 px の文字。
           check('dragGhost',overlay().classList.contains('dragging') && want>0 && results.drag.label==='通り芯 X1: 0 → '+want.toLocaleString('ja-JP')+' mm' && Math.abs(results.drag.ghostX-results.drag.expectX)<=1.5);
           check('dragLabel',t.width>40 && t.height>8 && Math.abs(results.drag.fontPx-13)<=0.5 && Math.hypot((t.left+t.width/2)-(x+60),(t.top+t.height/2)-(y+25))<=t.width/2+60
             && t.left>=o.left-1 && t.right<=o.right+1 && t.top>=o.top-1 && t.bottom<=o.bottom+1);
           check('dragNotAskedYet',previews().length===before);
           // GFP_CAD_SNAPSHOT=drag のときは、ドラッグ中の画面を撮って終える（見た目の確認用）。
           if(${JSON.stringify(process.env.GFP_CAD_SNAPSHOT ?? '')}==='drag'){ws().querySelector('.planpane')?.scrollIntoView({block:'start'});await tick();post({ok:true,snapshot:'drag',...results});return;}}
          fire(line(),'pointerup',x+60,y+25);await tick();await tick();
          {const [nx]=middle(line());
           results.dragDrop={value:at()?.value ?? null,command:previews().at(-1)?.cmd.command ?? null,lineX:Math.round(nx*10)/10,expectX:Math.round((x+want/scale)*10)/10};
           // 離すと、欄に値が入り、プレビューを 1 回だけ頼む。図はプレビューの形（通り芯が動いた先）になる。図面文書には書いていない。
           check('dragDropped',!overlay().querySelector('.planpane-drag') && !overlay().classList.contains('dragging') && heading()==='通り芯 X1（X 方向、位置 0 mm）' && at().value===String(want)
             && previews().length===before+1 && JSON.stringify(results.dragDrop.command)===JSON.stringify({op:'move_grid',axis:'x',name:'X1',at:want}));
           check('dragPreviewShown',!!ws().querySelector('.cad-preview-banner') && !button('採用する',ws()).disabled && Math.abs(results.dragDrop.lineX-results.dragDrop.expectX)<=1.5);
           check('dragNotWritten',state.version==='v2' && calls.filter(r=>r.cmd?.type==='plan_adopt').length===1);}
          // プレビュー中の図をさらにドラッグすると、見えている位置から数える。Escape でやめると、頼まない。
          {const [px,py]=middle(line());const count=previews().length;
           fire(line(),'pointerdown',px,py);fire(line(),'pointermove',px-30,py);await tick();
           const label=overlay().querySelector('.planpane-drag-label')?.textContent ?? '';const back=Math.round((want-30*scale)/10)*10;
           const escape=new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true});document.body.dispatchEvent(escape);await tick();
           const gone=!overlay().querySelector('.planpane-drag');
           fire(line(),'pointerup',px-30,py);await tick();
           results.dragCancel={label,back,prevented:escape.defaultPrevented};
           check('dragFromPreview',label==='通り芯 X1: '+want.toLocaleString('ja-JP')+' → '+back.toLocaleString('ja-JP')+' mm');
           check('dragEscape',escape.defaultPrevented && gone && previews().length===count && at().value===String(want) && !!ws().querySelector('.cad-preview-banner'));}
          button('やめる',ws()).click();await tick();
          check('dragPreviewDropped',!ws().querySelector('.cad-preview-banner') && state.version==='v2');
          // 図が縮んで見えているとき（器を低くして、図を半分ほどの大きさにする）も、指の動きと図の動きが合う。
          // 架空の図は小さく、ふだんは 1 px = 1 mm で見えているので、縮尺が 1 でない場合をここで作る。
          {const canvas=ws().querySelector('.planpane-canvas');const old=canvas.style.height;canvas.style.height='150px';await tick();await tick();await tick();
           const s2=scaleNow();const [ax,ay]=middle(line());const w2=Math.round(40*s2/10)*10;
           fire(line(),'pointerdown',ax,ay);fire(line(),'pointermove',ax+40,ay);await tick();
           const label=overlay().querySelector('.planpane-drag-label');const g=overlay().querySelector('.planpane-drag line')?.getBoundingClientRect();
           results.dragScaledAt={scale:Math.round(s2*100)/100,want:w2,label:label?.textContent ?? null,ghostX:g?Math.round((g.left+g.width/2)*10)/10:null,expectX:Math.round((ax+w2/s2)*10)/10,
             fontPx:label?Math.round(parseFloat(getComputedStyle(label).fontSize)/s2*10)/10:null};
           document.body.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}));fire(line(),'pointerup',ax+40,ay);await tick();
           check('dragScaled',s2>1.5 && w2>40 && results.dragScaledAt.label==='通り芯 X1: 0 → '+w2.toLocaleString('ja-JP')+' mm' && Math.abs(results.dragScaledAt.ghostX-results.dragScaledAt.expectX)<=1.5 && Math.abs(results.dragScaledAt.fontPx-13)<=0.5);
           canvas.style.height=old;await tick();await tick();await tick();
           check('dragScaleRestored',Math.abs(scaleNow()-scale)<0.01);}
          // 単位 3d の二切れ目: 開口を足す・消す。架空の図は小さい（壁 W-S は 210 mm）ので、足すのは「短い壁には置けない」の道を通る。
          {const wall=overlay().querySelector('polygon[data-kind="wall"][data-name="W-S"]');const w=wall.getBoundingClientRect();
           check('openingButtons',!!button('扉を足す',ws()) && !!button('窓を足す',ws()) && button('扉を足す',ws()).getAttribute('aria-pressed')==='false');
           button('扉を足す',ws()).click();await tick();
           results.placing={pressed:button('扉を足す',ws()).getAttribute('aria-pressed'),cursor:getComputedStyle(wall).cursor,hint:ws().querySelector('.cad-place-hint')?.textContent ?? null};
           check('openingPlacing',results.placing.pressed==='true' && overlay().classList.contains('placing') && results.placing.cursor==='crosshair' && (results.placing.hint ?? '').includes('扉を置く壁を押してください'));
           const before=previews().length;
           // 実物と同じく、押す・離す・クリックの順に送る（クリックだけを送ると、直前のドラッグの後のクリックとして無視される）。
           const at=[w.left+w.width/2,w.top+w.height/2];
           fire(wall,'pointerdown',at[0],at[1]);fire(wall,'pointerup',at[0],at[1]);
           wall.dispatchEvent(new MouseEvent('click',{clientX:at[0],clientY:at[1],bubbles:true,cancelable:true}));await tick();
           results.placeShort=ws().querySelector('.cad-edit-status')?.textContent ?? null;
           check('openingTooShort',previews().length===before && (results.placeShort ?? '').includes('より短いので置けません') && overlay().classList.contains('placing'));
           const escape=new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true});document.body.dispatchEvent(escape);await tick();
           check('openingPlacingEscape',escape.defaultPrevented && !overlay().classList.contains('placing') && !ws().querySelector('.cad-place-hint'));
           // 消す: 開口 D1 を選び、「この開口を消す」でプレビューを頼む。図面文書には書かない。
           {const d1=overlay().querySelector('polygon[data-kind="opening"][data-name="D1"]');fire(d1,'pointerdown',0,0);fire(d1,'pointerup',0,0);d1.dispatchEvent(new MouseEvent('click',{bubbles:true}));await tick();}
           button('この開口を消す',ws()).click();await tick();await tick();
           results.remove={command:previews().at(-1)?.cmd.command ?? null,gone:!overlay().querySelector('polygon[data-kind="opening"][data-name="D1"]')};
           check('openingRemovePreview',JSON.stringify(results.remove.command)===JSON.stringify({op:'remove_opening',floor:'1F',name:'D1'}) && results.remove.gone && !!ws().querySelector('.cad-preview-banner') && state.version==='v2');
           button('やめる',ws()).click();await tick();}}
         button('選択を外す',ws()).click();await tick();
         check('editNoSubmit',!calls.some(r=>r.cmd?.type==='submit'));
         // 後の検査のために、架空の状態と図面文書の配信を元に戻す。
         resetState();emit('gfp:plan',plan);await tick();
        }
        steps()[2].click();await tick();check('axo',current()==='立体' && tabs().join('/')==='3D');
        {const orbit=ws().querySelector('.plan-orbit-viewport canvas') ?? ws().querySelector('.plan-orbit-still') ?? ws().querySelector('.planpane-img');
         check('axoHeight',!!orbit && orbit.getBoundingClientRect().height>=200);}
        // 単位 3b: 立体の面をクリックして部材を選ぶ。実 WebGL の絵と、App と同じ初期視点の計算で押す場所を決める。
        {const sheet3d=sheets.find(s=>s.floor==='3D');const savedScene=sheet3d?readOrbitScene(sheet3d.svg):null;const canvas=ws().querySelector('.plan-orbit-viewport canvas');
         // 架空の図: 形は文書から届いたもの（2 階建て）。最初に積む階は保存済みの図の指定（1F まで）。本物の図: 保存済みの図の中の形。
         const full=realSheets?savedScene:liveScene();
         const first=full && !realSheets?sceneUpTo(full,'1F'):full;
         results.orbitInteractive=!!first && !!canvas;
         if(first && canvas){
          const composer=document.querySelector('.chat-input textarea');const setDraft=v=>{composer.value=v;composer.dispatchEvent(new Event('input',{bubbles:true}));};
          const frames=n=>new Promise(r=>{const step=()=>n-->0?requestAnimationFrame(step):r();step();});
          // 合成した pointer には実体が無く、OrbitControls の setPointerCapture が例外になる。この canvas だけ無害にする。
          canvas.setPointerCapture=()=>{};canvas.releasePointerCapture=()=>{};
          const pointer=(type,x,y,el=canvas)=>el.dispatchEvent(new PointerEvent(type,{bubbles:true,cancelable:true,pointerId:1,pointerType:'mouse',isPrimary:true,button:0,buttons:type==='pointerup'?0:1,clientX:x,clientY:y}));
          const clickAt=async(x,y)=>{pointer('pointerdown',x,y);pointer('pointerup',x,y);await tick();await frames(2);};
          // App の初期視点と同じカメラ（同じ関数・同じ縦横比）で、画面の格子点から「手前に見えている部材」を探す。
          // 形を差し替えても App は視点を変えないので、カメラは最初に見せた形（fitTo）で合わせ、当たりは今の形（shown）で見る。
          const findPick=(want,shown=first,fitTo=first)=>{const r=canvas.getBoundingClientRect();const cam=new OrthographicCamera();
            fitOrbitCamera(cam,new Box3().setFromObject(makeOrbitModel(fitTo)),r.width/r.height,(savedScene??fitTo).from);
            const model=makeOrbitModel(shown);
            for(let j=1;j<40;j++)for(let i=1;i<40;i++){const nx=i/20-1,ny=j/20-1;const t=pickOrbit(model,cam,nx,ny);if(t && want(t))return {t,x:r.left+(nx+1)/2*r.width,y:r.top+(1-ny)/2*r.height};}
            return null;};
          const pixels=(size,el=canvas)=>{const c=document.createElement('canvas');c.width=size?size:el.width;c.height=size?size:el.height;const g=c.getContext('2d');g.drawImage(el,0,0,c.width,c.height);return g.getImageData(0,0,c.width,c.height).data;};
          // 強調の青（壁・床の地の色と背景には無い色）が描かれた画素の数。
          const blue=()=>{const d=pixels();let n=0;for(let i=0;i<d.length;i+=4)if(d[i+2]>d[i]+40 && d[i+2]>120)n++;return n;};
          // 絵の粗い写し（32×32 の明るさ）と、2 枚の違いの大きさ。視点が変わったかを見る。
          const picture=(el=canvas)=>{const d=pixels(32,el);const out=[];for(let i=0;i<d.length;i+=4)out.push((d[i]+d[i+1]+d[i+2])/3);return out;};
          const differ=(a,b)=>a.reduce((sum,v,i)=>sum+Math.abs(v-b[i]),0)/a.length;
          const card=()=>ws().querySelector('.cad-selection');
          const heading=()=>card()?.querySelector('h3')?.textContent ?? '';
          await frames(3);
          check('orbitNoHighlightAtFirst',blue()===0 && !card());
          check('orbitHint',ws().querySelector('.plan-orbit-tools').textContent.includes('クリックで部材を選ぶ'));
          const wall=findPick(t=>t.sel.kind==='wall' && (realSheets || t.sel.name==='W-S'));
          check('orbitWallVisible',!!wall);
          await clickAt(wall.x,wall.y);
          results.orbitPicked={target:wall.t,heading:heading(),eyebrow:card()?.querySelector('.workflow-eyebrow')?.textContent ?? null,blue:blue()};
          check('orbitPickWall',!!card() && heading().startsWith('壁 '+wall.t.sel.name) && card().querySelector('.workflow-eyebrow').textContent.includes(wall.t.floor) && card().querySelector('.workflow-eyebrow').textContent.includes('GFP/plan.gfp'));
          check('orbitHighlightDrawn',blue()>50);
          // 架空の図では名前が文書の値と揃うので、今の値が札に出る（立体で選んで、値は文書から）。
          if(!realSheets)check('orbitCardValues',card().textContent.includes('厚さ 120 mm') && !!card().querySelector('input[aria-label="厚さ (mm)"]'));
          if(!realSheets){
           // 値を変えずにチャットへ。入力中の下書きは置き換えず、次の行に足す。送信しない。
           button('この部材をチャットに入れる',ws()).click();await tick();
           results.orbitMention=composer.value;
           check('orbitMentionAppends',composer.value.startsWith('この下書きを保持\\n[選んだ部材] GFP/plan.gfp · 階 '+wall.t.floor+' · wall "'+wall.t.sel.name+'"') && composer.value.endsWith('\\n') && !calls.some(r=>r.cmd?.type==='submit'));
           // もう一度押しても同じ行は増えない。
           button('この部材をチャットに入れる',ws()).click();await tick();
           check('orbitMentionOnce',composer.value===results.orbitMention);
           setDraft('');await tick();button('この部材をチャットに入れる',ws()).click();await tick();
           check('orbitMentionHeader',composer.value.startsWith('[CADの閲覧対象]') && composer.value.includes('STEP: 立体') && composer.value.includes('[選んだ部材] GFP/plan.gfp'));
          } else {
           // 本物の図のときは、値はこの検査の架空の幾何（壁 W-S だけ）で、文書の値は配っていない。本物の壁の名前は架空の幾何に無いので
           // 「見つからない」と出て入れられない。幾何の無い階の壁は名前だけで入れられる。どちらも値を作らない。
           const mention=button('この部材をチャットに入れる',ws());
           results.orbitRealMention={heading:heading(),disabled:mention.disabled};
           check('orbitUnknownNotMentionable',heading().includes('図面文書に見つからない')?mention.disabled:!mention.disabled);
          }
          // 床を押すと、その部屋になる（選び直し）。
          const floorHit=findPick(t=>t.sel.kind==='room');
          if(floorHit){await clickAt(floorHit.x,floorHit.y);check('orbitPickRoom',heading().startsWith('部屋 '+floorHit.t.sel.name));}
          // ドラッグ（回転）は選択を変えない。視点を戻してから次へ。
          {const before=heading();pointer('pointerdown',wall.x,wall.y);pointer('pointermove',wall.x+40,wall.y+10);pointer('pointerup',wall.x+40,wall.y+10);await tick();await frames(2);
           check('orbitDragKeepsSelection',heading()===before);
           button('視点を戻す',ws()).click();await tick();await frames(2);}
          if(!realSheets){
           // 開口: 壁の穴を押すと開口になり、穴が薄い青で示される。値は文書から。
           const door=findPick(t=>t.sel.kind==='opening');
           check('orbitOpeningVisible',!!door);
           await clickAt(door.x,door.y);
           results.orbitOpening={heading:heading(),blue:blue()};
           check('orbitPickOpening',heading().startsWith('開口 D1') && card().textContent.includes('位置 1,500 mm') && blue()>50);
           // 表示する階: 最初は保存済みの図の指定（1F まで）。2F まで積むと、同じ場所は 2F の床に隠れる。canvas は作り直さない（視点を保つ）。
           const floorSelect=()=>ws().querySelector('select[aria-label="表示する階"]');
           check('orbitFloorSelect',!!floorSelect() && Array.from(floorSelect().options).map(o=>o.textContent).join('/')==='1F まで/2F まで' && floorSelect().value==='1F');
           const upper=findPick(t=>t.sel.name==='寝室',full,first);
           check('orbitUpperVisible',!!upper && !!findPick(t=>t.sel.name==='居間'));
           floorSelect().value='2F';floorSelect().dispatchEvent(new Event('change',{bubbles:true}));await tick();await frames(3);
           check('orbitFloorSwitchKeepsCanvas',ws().querySelector('.plan-orbit-viewport canvas')===canvas);
           await clickAt(upper.x,upper.y);
           check('orbitPickUpperFloor',heading().startsWith('部屋 寝室') && card().querySelector('.workflow-eyebrow').textContent.includes('2F'));
           floorSelect().value='1F';floorSelect().dispatchEvent(new Event('change',{bubbles:true}));await tick();await frames(3);
           // 1F までに戻すと 2F の面は無いので、同じ場所からは 2F の部材を選べない。
           await clickAt(upper.x,upper.y);
           check('orbitUpperHidden',!heading().includes('寝室'));
           // 文書が変わっても視点を保つ: 回した後に、Agent が北の壁を厚くした（形が変わる）。canvas は同じで、絵は回したままに近い。視点を戻すと大きく変わる。
           {const r=canvas.getBoundingClientRect();const cx=r.left+r.width/2,cy=r.top+r.height/2;
            pointer('pointerdown',cx,cy);pointer('pointermove',cx+60,cy+8);pointer('pointermove',cx+120,cy+16);pointer('pointerup',cx+120,cy+16);await tick();await frames(3);
            const rotated=picture();
            emit('gfp:plan',plan);await tick();await frames(3);
            const sameContent=differ(rotated,picture());
            emit('gfp:plan',planWith(liveScene(300)));await tick();await frames(3);
            const afterEdit=picture();
            const kept=ws().querySelector('.plan-orbit-viewport canvas')===canvas;
            emit('gfp:plan',plan);await tick();await frames(3);
            button('視点を戻す',ws()).click();await tick();await frames(3);
            const afterReset=picture();
            results.orbitView={sameContent,edit:differ(rotated,afterEdit),reset:differ(rotated,afterReset)};
            check('orbitSameContentKeepsPicture',sameContent<0.05);
            check('orbitKeepsViewOnDocumentChange',kept && results.orbitView.reset>2 && results.orbitView.edit<results.orbitView.reset*0.4);}
           // 平面と共有: 立体で選んだ壁は、平面へ移ると図の上でも選ばれている（架空の図は名前が揃う）。戻ると立体でも色づいたまま。
           await clickAt(wall.x,wall.y);
           check('orbitPickAfterReset',heading().startsWith('壁 W-S'));
           steps()[1].click();await tick();
           check('orbitSharedToPlan',!!ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"].selected') && !!card());
           steps()[2].click();await tick();await frames(4);
           check('orbitSharedBack',!!card() && heading().startsWith('壁 W-S'));
           const again=ws().querySelector('.plan-orbit-viewport canvas');
           {const c=document.createElement('canvas');c.width=again.width;c.height=again.height;const g=c.getContext('2d');g.drawImage(again,0,0);const d=g.getImageData(0,0,c.width,c.height).data;let n=0;for(let i=0;i<d.length;i+=4)if(d[i+2]>d[i]+40 && d[i+2]>120)n++;
            results.orbitSharedBlue=n;check('orbitSharedHighlight',n>50);}
           // GFP_CAD_SNAPSHOT=axo のときは、立体で壁を選んだ状態を撮って終える（見た目の確認用）。
           if(${JSON.stringify(process.env.GFP_CAD_SNAPSHOT ?? '')}==='axo'){ws().querySelector('.planpane')?.scrollIntoView({block:'start'});await tick();await frames(2);post({ok:true,snapshot:'axo',...results});return;}
           // 静止画（保存済みの図）へ切り替えられ、3D に戻せる。
           button('静止画',ws()).click();await tick();
           check('orbitStill',!!ws().querySelector('.plan-orbit-still') && !ws().querySelector('.plan-orbit-viewport canvas'));
           button('3Dで操作',ws()).click();await tick();await frames(3);
           check('orbitBackToInteractive',!!ws().querySelector('.plan-orbit-viewport canvas'));
           button('選択を外す',ws()).click();await tick();await frames(2);check('orbitDeselectButton',!card());
           // 案件を切り替えたら立体を作り直す（別の建物に、前の案件の視点・表示する階を持ち越さない）。視点を保つのは同じ文書の形が変わったときだけ。
           {const mine=ws().querySelector('.plan-orbit-viewport canvas');mine.setPointerCapture=()=>{};mine.releasePointerCapture=()=>{};
            await frames(3);const initial=picture(mine);
            floorSelect().value='2F';floorSelect().dispatchEvent(new Event('change',{bubbles:true}));await tick();
            const r=mine.getBoundingClientRect();const cx=r.left+r.width/2,cy=r.top+r.height/2;
            pointer('pointerdown',cx,cy,mine);pointer('pointermove',cx+60,cy+8,mine);pointer('pointermove',cx+120,cy+16,mine);pointer('pointerup',cx+120,cy+16,mine);await tick();await frames(3);
            const turned=picture(mine);
            saved.set('b',{last_screen:'cad',companion_open:true,companion_side:'right',cad_step:'axo'});
            // 案件 b の図面は先に届けておく。届く前に切り替えると図面パネルごと外れて作り直され、「持ち越さない」ことの検査にならない。
            emit('gfp:plan',{project_id:'b',view:plan.view});await tick();
            activate('b');await tick();await frames(4);
            const theirs=ws().querySelector('.plan-orbit-viewport canvas');
            results.orbitCaseSwitch={current:current(),recreated:!!theirs && theirs!==mine,floor:floorSelect()?.value ?? null,fromInitial:theirs?differ(initial,picture(theirs)):null,fromTurned:theirs?differ(turned,picture(theirs)):null};
            check('orbitCaseSwitchRecreates',current()==='立体' && !!theirs && theirs!==mine && floorSelect().value==='1F');
            check('orbitCaseSwitchResetsView',results.orbitCaseSwitch.fromInitial<0.5 && results.orbitCaseSwitch.fromTurned>2);
            activate('a');await tick();emit('gfp:plan',plan);await tick();await frames(4);
            const back=ws().querySelector('.plan-orbit-viewport canvas');
            check('orbitCaseSwitchBack',current()==='立体' && !!back && back!==theirs && back!==mine && differ(initial,picture(back))<0.5);}
          } else {
           // 何も無い隅を押すと選択が外れ、色も戻る。
           const r=canvas.getBoundingClientRect();await clickAt(r.left+3,r.top+3);
           check('orbitDeselect',!card() && blue()===0);
          }
          setDraft('この下書きを保持');await tick();
         }}
        steps()[3].click();await tick();check('elevation',current()==='展開図' && tabs().join('/')===elevs.join('/'));
        check('elevationPanel',!!ws().querySelector('[aria-label="居間 の要確認"]') && !!button('展開図を起こす: 和室',ws()));
        steps()[4].click();await tick();check('quantitiesGuide',current()==='数量' && tabs().length===0 && ws().textContent.includes('plan_quantities') && !!button('数量を出す: 居間',ws()));
        check('quantityScope',!!ws().querySelector('[aria-label="居間 の記入状況"]') && ws().textContent.includes('天井: 未記入') && ws().textContent.includes('東 1 窓: keep 未記入') && ws().textContent.includes('記入の要確認 1 件'));
        steps()[5].click();await tick();check('exportGuide',current()==='清書' && ws().textContent.includes('plan_export') && button('次のSTEPを見る',ws()).disabled);
        check('exportPanel',ws().querySelector('[aria-label="書き出した清書物"]').textContent.includes('GFP/plan.pdf') && !!button('DXF（AutoCAD / Jw_cad）を書き出す',ws()));
        check('draftKept',document.querySelector('.chat-input textarea')===draft && draft.value==='この下書きを保持');
        check('noSubmit',!calls.some(r=>r.cmd?.type==='submit'));
        // 画面を離れて戻っても STEP を復元する。再 mount でも同じ。
        picker().click();await tick();document.querySelector('[role="menuitemradio"][data-screen="project"]').click();await tick();
        picker().click();await tick();document.querySelector('[role="menuitemradio"][data-screen="cad"]').click();await tick();
        check('stepKept',current()==='清書');
        activate('b');await tick();activate('a');await tick();check('caseRestore',current()==='清書');
        dispose();document.getElementById('root').textContent='';dispose=render(()=>createComponent(App,{}),document.getElementById('root'));await tick();activate('a');await tick();emit('gfp:plan',plan);await tick();
        check('remountRestore',current()==='清書' && picker().dataset.screen==='cad');
        // 画面の収まり（1000px 以下はチャットが下段）。撮影は平面 STEP で。
        steps()[1].click();await tick();
        const rect=ws().getBoundingClientRect();
        check('layout',rect.width>=300 && document.documentElement.scrollWidth<=innerWidth && !!ws().querySelector('.planpane-img'));
        // 撮影は壁を選んだ状態の図で（当たり判定の層の強調が見える）。
        ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')?.dispatchEvent(new MouseEvent('click',{bubbles:true}));await tick();
        ws().querySelector('.planpane')?.scrollIntoView({block:'start'});await tick();
        post({ok:true,realSheets:!!realSheets,...results});
      }catch(e){post({error:String(e),...results})}})();
    `,resolveDir:resolve('apps/desktop/ui'),loader:'tsx',sourcefile:'cad-workspace-fixture.tsx'},
    bundle:true,write:false,format:'iife',conditions:['browser'],preserveSymlinks:true,plugins:[solidPlugin()],loader:{'.svg':'text'},
  });
  const css=['node_modules/@chronista-club/creo-ui/dist/tokens.css','node_modules/@chronista-club/creo-ui/dist/components.css','src/index.css'].map(p=>readFileSync(resolve('apps/desktop/ui',p),'utf8')).join('\n');
  const html=join(directory,'test.html');
  writeFileSync(html,`<!doctype html><html lang="ja"><meta charset="utf-8"><style>${css}</style><div id="root"></div><script>${bundle.outputFiles[0].text}</script></html>`);
  // GFP_CAD_HTML_OUT を指すと、検査のページだけを書き出して終える（別のブラウザや開発者ツールで開いて調べる用。
  // 結果は window.webkit.messageHandlers.result.postMessage で届くので、開く側で受け口を用意する）。
  if(process.env.GFP_CAD_HTML_OUT){writeFileSync(process.env.GFP_CAD_HTML_OUT,readFileSync(html));console.log('wrote '+process.env.GFP_CAD_HTML_OUT);process.exit(0);}
  const swift=join(directory,'test.swift');
  writeFileSync(swift,`
import Cocoa
import WebKit
class Receiver: NSObject, WKScriptMessageHandler {
 var view: WKWebView!
 func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
  print(message.body)
  if CommandLine.arguments[2].isEmpty { NSApplication.shared.terminate(nil); return }
  view.takeSnapshot(with:nil) { image, _ in
   if let tiff=image?.tiffRepresentation, let rep=NSBitmapImageRep(data:tiff), let png=rep.representation(using:.png,properties:[:]) { try? png.write(to:URL(fileURLWithPath:CommandLine.arguments[2])) }
   NSApplication.shared.terminate(nil)
  }
 }
}
let app=NSApplication.shared
let receiver=Receiver()
let config=WKWebViewConfiguration()
config.userContentController.add(receiver,name:"result")
let view=WKWebView(frame:NSRect(x:0,y:0,width:${width},height:${height}),configuration:config)
receiver.view=view
let window=NSWindow(contentRect:view.frame,styleMask:[.titled],backing:.buffered,defer:false)
window.contentView=view
window.orderFrontRegardless()
view.loadHTMLString(try String(contentsOfFile:CommandLine.arguments[1],encoding:.utf8),baseURL:nil)
DispatchQueue.main.asyncAfter(deadline:.now()+30) { app.terminate(nil) }
app.run()
`);
  const result=spawnSync('swift',[swift,html,snapshot],{encoding:'utf8',timeout:45000});
  process.stdout.write(result.stdout ?? '');
  process.stderr.write(result.stderr ?? '');
  const line=(result.stdout ?? '').trim().split('\n').at(-1) ?? '';
  const parsed=JSON.parse(line || '{}');
  console.log(parsed);
  if(!parsed.ok) process.exit(1);
} finally {
  rmSync(directory,{recursive:true,force:true});
}
