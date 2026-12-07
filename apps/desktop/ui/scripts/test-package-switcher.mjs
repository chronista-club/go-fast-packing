/** 設計記録: 実 App + WKWebView、境界だけ疑似 IPC。実案件は開かない。 */
import { build } from 'esbuild';
import { solidPlugin } from './solid-plugin.mjs';
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';
import { spawnSync } from 'node:child_process';

if (process.platform !== 'darwin') throw new Error('macOS WKWebView が必要です');
const directory = mkdtempSync(join(tmpdir(), 'gfp-packages-'));
const snapshot = process.argv[2] ?? '';
const width = Number(process.argv[3] ?? 1280);
const height = Number(process.argv[4] ?? 900);
try {
  const bundle = await build({
    stdin: {contents: `
      import { render } from '@solidjs/web'; import { createComponent, flush } from 'solid-js';
      import App from './src/App';
      const origClick = HTMLElement.prototype.click;
      HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
      const origDispatch = EventTarget.prototype.dispatchEvent;
      EventTarget.prototype.dispatchEvent = function(e) { const r = origDispatch.call(this, e); try { flush(); } catch {} return r; };
      const results={}; const calls=[]; const saved=new Map();
      const emit=(name,detail)=>window.dispatchEvent(new CustomEvent(name,{detail}));
      const post=value=>window.webkit.messageHandlers.result.postMessage(JSON.stringify(value));
      const check=(name,value)=>{results[name]=!!value;if(!value)throw new Error(name);};
      const tick=()=>new Promise(r=>{const c=new MessageChannel();c.port1.onmessage=()=>{c.port1.onmessage=()=>r();c.port2.postMessage(0);};c.port2.postMessage(0);});
      const button=text=>Array.from(document.querySelectorAll('button')).find(b=>b.textContent.trim()===text);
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
          if(c.type==='workflow')emit('gfp:workflow',{project_id:c.project_id,request_id:c.request_id,error:null,data:{ledger:{version:1,revision:0,tasks:[{id:'cad-task',tool:'cad',title:'図面の確認',instructions:'土間厚を確認',status:'todo',source:null,origin_task_id:null,created_at:'today',updated_at:'today'}]},gfp_dir:'/fixture/'+c.project_id+'/GFP',box_source:null}});
          if(c.type==='estimate_read')emit('gfp:estimate-workspace',{...c,view:{sessions:[{id:'plan-a',project_name:'A案',revision:1}],session:null,error:null}});
        });
      }};
      window.addEventListener('error',e=>post({error:e.message,...results}));
      let dispose; try { dispose=render(()=>createComponent(App,{}),document.getElementById('root')); } catch(e) {post({mountError:String(e),stack:e.stack});throw e;}
      (async()=>{try {
        await tick();
        const picker=()=>document.querySelector('button[aria-label="画面を切り替え"]');
        check('unselectedCase',picker()?.disabled && !document.querySelector('[role="menu"]'));
        activate('a');await tick();
        const draft=document.querySelector('.chat-input textarea');draft.value='この下書きを保持';draft.dispatchEvent(new Event('input',{bubbles:true}));
        emit('gfp:conversation-status',{project_id:'a',busy:true});
        const choose=async value=>{
          picker().click();await tick();
          const cards=Array.from(document.querySelectorAll('[role="menuitemradio"]'));
          check('cards',cards.length===10 && cards.every(card=>card.querySelector('.screen-picker-description')?.textContent));
          // spec 38: 共通4機能と専門6パッケージを見出し付きのグループに分ける。
          const groups=Array.from(document.querySelectorAll('[role="menu"] [role="group"]'));
          check('tierGroups',JSON.stringify(groups.map(g=>[document.getElementById(g.getAttribute('aria-labelledby'))?.textContent,Array.from(g.querySelectorAll('[role="menuitemradio"]')).map(c=>c.dataset.screen)]))
            ===JSON.stringify([['共通',['project','sources','drawing-review','delivery']],['専門パッケージ',['estimate-v2','cad','bim-cim','model','survey','site']]]));
          const card=cards.find(card=>card.dataset.screen===value);card.click();await tick();
          check('closedAfterSelection',!document.querySelector('[role="menu"]') && document.activeElement===picker());
        };
        const start=calls.length;
        const packages=[['drawing-review','図面レビュー'],['delivery','成果品・納品'],['estimate-v2','積算'],['cad','CAD'],['bim-cim','BIM/CIM'],['model','3Dモデリング'],['survey','測量・造成'],['site','現場']];
        const tierOf=id=>['drawing-review','delivery'].includes(id)?'共通':'専門パッケージ';
        for(const [id,label] of packages){
          await choose(id);
          check('selected:'+id,picker().dataset.screen===id && saved.get('a')?.last_screen===id);
          if(!['delivery','estimate-v2','cad'].includes(id))check('entry:'+id,document.querySelector('.package-entry h1')?.textContent===label && document.querySelector('.package-entry').textContent.includes('準備中')
            && document.querySelector('.package-entry-tier')?.textContent===tierOf(id));
          if(id==='delivery')check('deliveryWorkspace',!!document.querySelector('.delivery-workspace [aria-label="CADの清書物"]') && !!document.querySelector('.delivery-workspace [aria-label="積算の成果品と確認版出力"]') && !!document.querySelector('.delivery-workspace [aria-label="納品台帳"]'));
          // design 39: CAD は作業場（6 STEP）の中に図面タスクを折りたたみで持つ。
          if(id==='cad')check('cadWorkspace',!!document.querySelector('.cad-workspace [aria-label="CADのSTEP"]') && document.querySelectorAll('.cad-workspace [aria-label="CADのSTEP"] button').length===6 && !!document.querySelector('.cad-workspace details.estimate-work-tasks [name="task-title"]'));
          if(id==='estimate-v2'){
            check('estimateWorkspace',!!document.querySelector('.estimate-workspace'));
            const plan=document.querySelector('[aria-label="積算案"]');plan.value='plan-a';plan.dispatchEvent(new Event('change',{bubbles:true}));await tick();
            document.querySelectorAll('.estimate-step-nav button')[3].click();await tick();
          }
          check('draftAndTurn:'+id,document.querySelector('.chat-input textarea')===draft && draft.value==='この下書きを保持' && document.querySelector('.chat-input button:last-child').disabled);
          const rect=picker().getBoundingClientRect();const stage=document.querySelector('.app-stage').getBoundingClientRect();
          check('layout:'+id,rect.left>=0 && rect.right<=innerWidth && stage.width>=200 && document.documentElement.scrollWidth<=innerWidth);
        }
        check('onlyViewAndReadCommands',calls.slice(start).every(r=>(r.kind==='pane' && (['screen_changed','estimate_read','review_read'].includes(r.cmd.type)||(r.cmd.type==='workflow'&&r.cmd.action.type==='read'))) || (r.kind==='plan_gpu' && r.cmd.op==='query')));
        await choose('estimate-v2');
        check('estimateSelectionRetained',document.querySelector('[aria-label="積算案"]').value==='plan-a' && saved.get('a').estimate_step==='quantities');
        await choose('project');check('home',picker().dataset.screen==='project' && !!document.querySelector('.project-workflow') && !!document.querySelector('.workflow-flow-dashboard[aria-label="案件の一貫フロー"]'));
        await choose('sources');check('sources',picker().dataset.screen==='sources' && !document.querySelector('.package-entry'));
        picker().click();await tick();check('singleEstimateEntry',!document.querySelector('[role="menuitemradio"][data-screen="estimate-tool"]'));picker().click();
        await choose('project');button('図面 · 図面の確認未着手').click();await tick();
        button('積算に引き継ぐ').click();await tick();
        const tasks=document.querySelector('.estimate-workspace details.estimate-work-tasks');
        check('handoffInsideEstimate',picker().dataset.screen==='estimate-v2' && tasks?.open && tasks.querySelector('[name="task-title"]').value==='図面の確認 の積算');
        const taskRect=tasks.querySelector('[name="task-title"]').getBoundingClientRect();
        check('taskLayout',taskRect.width>50 && taskRect.right<=innerWidth && document.documentElement.scrollWidth<=innerWidth);
        await choose('cad');await choose('estimate-v2');
        check('taskDraftRetained',document.querySelector('.estimate-work-tasks [name="task-title"]').value==='図面の確認 の積算');
        await choose('site');activate('b');await tick();await choose('model');activate('a');await tick();
        check('caseRestore',picker().dataset.screen==='site');
        dispose();document.getElementById('root').textContent='';dispose=render(()=>createComponent(App,{}),document.getElementById('root'));await tick();activate('a');await tick();
        check('remountRestore',picker().dataset.screen==='site');
        await choose('estimate-v2');check('remountEstimateState',document.querySelector('[aria-label="積算案"]').value==='plan-a' && saved.get('a').estimate_step==='quantities');
        await choose('estimate-v2');document.querySelector('.estimate-work-tasks').open=true;
        picker().click();await tick();
        const menu=document.querySelector('[role="menu"]');const menuRect=menu.getBoundingClientRect();
        const cards=Array.from(menu.querySelectorAll('[role="menuitemradio"]'));const rects=cards.map(card=>card.getBoundingClientRect());
        check('cardColumn',rects.every((rect,i)=>rect.width>rect.height && (i===0 || rect.top>=rects[i-1].bottom)));
        check('menuFitsViewport',menuRect.left>=0 && menuRect.right<=innerWidth && menuRect.top>=0 && menuRect.bottom<=innerHeight);
        cards[2].dispatchEvent(new KeyboardEvent('keydown',{key:'End',bubbles:true,cancelable:true}));await tick();
        const last=cards.at(-1).getBoundingClientRect();
        check('lastCardReachable',document.activeElement===cards.at(-1) && last.top>=menuRect.top && last.bottom<=menuRect.bottom);
        cards.at(-1).dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}));await tick();
        check('escapeReturnsFocus',!document.querySelector('[role="menu"]') && document.activeElement===picker());
        picker().click();await tick();
        document.querySelector('.app-stage').dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));await tick();
        check('outsideCloses',!document.querySelector('[role="menu"]'));
        picker().click();await tick();
        post({ok:true,...results});
      }catch(e){post({error:String(e),...results})}})();
    `,resolveDir:resolve('apps/desktop/ui'),loader:'tsx',sourcefile:'package-fixture.tsx'},
    bundle:true,write:false,format:'iife',conditions:['browser'],preserveSymlinks:true,plugins:[solidPlugin()],loader:{'.svg':'text'},
  });
  const css=['node_modules/@chronista-club/creo-ui/dist/tokens.css','node_modules/@chronista-club/creo-ui/dist/components.css','src/index.css'].map(p=>readFileSync(resolve('apps/desktop/ui',p),'utf8')).join('\n');
  const html=join(directory,'test.html');
  writeFileSync(html,`<!doctype html><html lang="ja"><meta charset="utf-8"><style>${css}</style><div id="root"></div><script>${bundle.outputFiles[0].text}</script></html>`);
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
  const report=JSON.parse(result.stdout.split('\n').find(l=>l.startsWith('{'))||'{}');
  console.log(report);
  if(result.status!==0||!report.ok)throw new Error('パッケージ切替の検証失敗: '+result.stderr);
} finally {rmSync(directory,{recursive:true,force:true});}
