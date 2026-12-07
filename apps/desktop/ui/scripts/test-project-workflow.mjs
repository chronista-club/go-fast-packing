/** 設計記録: 実 WKWebView + 疑似 IPC。保存・再開と案件切替を検証。 */
import { build } from 'esbuild';
import { solidPlugin } from './solid-plugin.mjs';
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';
import { spawnSync } from 'node:child_process';

if (process.platform !== 'darwin') throw new Error('macOS WKWebView が必要です');
const snapshotPath = process.argv[2] ?? "";
const directory = mkdtempSync(join(tmpdir(), 'gfp-workflow-webview-'));
try {
  const bundle = await build({
    stdin: { contents: `
      import { render } from '@solidjs/web';
      import { createComponent, createSignal, flush } from 'solid-js';
      import ProjectWorkflow from './src/workspace/components/ProjectWorkflow';
      const origClick = HTMLElement.prototype.click;
      HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
      const origDispatch = EventTarget.prototype.dispatchEvent;
      EventTarget.prototype.dispatchEvent = function(e) { const r = origDispatch.call(this, e); try { flush(); } catch {} return r; };
      import { EMPTY_PLAN } from './src/apps/cad/plan';
      const report = {};
      const emit = value => window.webkit.messageHandlers.result.postMessage(JSON.stringify(value));
      window.addEventListener('error', e => emit({error:e.message}));
      const ledgers = new Map(); const requests=[]; let failSave = false; let prompt=''; let previews=0;
      const [project,setProject]=createSignal('a'); const [screen,setScreen]=createSignal('project');
      window.ipc={postMessage(raw){
        const req=JSON.parse(raw);requests.push(req);
        if(req.kind!=='pane' || req.cmd.type!=='workflow') return;
        const {project_id,request_id,action}=req.cmd;
        setTimeout(() => {
          let ledger=ledgers.get(project_id) ?? {version:1,revision:0,tasks:[]};
          let error=null;
          if(action.type==='save') {
            if(failSave) error='保存できません';
            else {
              const task={...action.task,id:action.id ?? 'task-'+(ledger.revision+1),created_at:'today',updated_at:'today'};
              ledger={...ledger,revision:ledger.revision+1,tasks:action.id?ledger.tasks.map(t=>t.id===action.id?task:t):[...ledger.tasks,task]};
              ledgers.set(project_id,ledger);
            }
          }
          window.dispatchEvent(new CustomEvent('gfp:workflow',{detail:{project_id,request_id,error,data:error?null:{ledger,gfp_dir:'/cases/'+project_id+'/GFP',box_source:{folder_id:'123',name:'サンプル案件',received_at:'2026-10-04'}}}}));
        },10);
      }};
      const sources={project_id:'a',scanning:false,error:null,diff:null,snapshot:{id:'snap',taken_at:'today',confidence:'confirmed',files:[{path:'意匠/平面.pdf',kind:'pdf',status:'indexed',sha256:'abc',size:100,mtime_ms:1}],sheets:[{file:'意匠/平面.pdf',page:1,drawing_no:'A-01',name:'平面図',discipline:'意匠'}]}};
      const mount=()=>render(()=>createComponent(ProjectWorkflow,{
        renderEstimate:tasks=>tasks,get projectId(){return project();},projectName:'サンプル案件',get screen(){return screen();},sources,pages:new Map(),plan:EMPTY_PLAN,onNavigate:setScreen,onRenderPage(){previews++;},onRetryPage(){},onAskCompanion(text){prompt=text;}
      }),document.getElementById('root'));
      let dispose=mount();
      const delay=()=>new Promise(r=>setTimeout(r,60));
      const button=text=>Array.from(document.querySelectorAll('button')).find(b=>b.textContent.trim()===text);
      const input=(name,value)=>{const el=document.querySelector('[name="'+name+'"]');el.value=value;el.dispatchEvent(new Event(el.tagName==='SELECT'?'change':'input',{bubbles:true}));};
      const check=(name,condition)=>{report[name]=!!condition;if(!condition)throw new Error(name);};
      (async()=>{
        await delay();
        check('home',document.body.textContent.includes('資料の初回受領日')&&document.body.textContent.includes('/cases/a/GFP'));
        document.querySelector('.workflow-tool').click(); await delay();
        input('task-title','1階の壁芯寸法を確認');input('task-instructions','通り芯と壁の位置を照合する');input('task-source','意匠/平面.pdf');
        failSave=true;button('保存').click();await delay();
        check('saveFailureRetainsDraft',document.querySelector('[role=alert]').textContent.includes('保存できません')&&document.querySelector('[name=task-title]').value==='1階の壁芯寸法を確認');
        failSave=false;button('保存').click();await delay();
        check('saved',ledgers.get('a').tasks.length===1&&button('保存').disabled&&previews>0);
        button('チャットに依頼文を入れる').click();
        check('promptWithoutSubmit',prompt.includes('意匠/平面.pdf')&&prompt.includes('snap')&&!requests.some(r=>r.cmd?.type==='submit'));
        button('積算に引き継ぐ').click();await delay();
        check('handoffDraft',screen()==='estimate-v2'&&document.querySelector('[name=task-source]').value==='意匠/平面.pdf');
        button('保存').click();await delay();
        check('handoffSaved',ledgers.get('a').tasks[1].origin_task_id==='task-1');
        check('unifiedEstimate',screen()==='estimate-v2' && document.querySelector('.estimate-work-tasks').open);
        setScreen('cad');await delay(); input('task-instructions','A案件の未保存内容');
        setProject('b');await delay();check('caseIsolation',document.querySelector('[name=task-title]').value==='');
        input('task-title','B案件の下書き');setProject('a');await delay();
        check('draftSurvivesSwitch',document.querySelector('[name=task-instructions]').value==='A案件の未保存内容');
        button('下書きを破棄').click();
        dispose(); document.getElementById('root').textContent=''; setScreen('project');dispose=mount();await delay();
        check('reopen',document.querySelectorAll('.workflow-task-list li').length===2);
        setScreen('cad');await delay();document.querySelector('.workflow-task-list button').click();await delay();
        check('reopenedTaskSource',document.querySelector('[name=task-source]').value==='意匠/平面.pdf');
        check('cadPreviewLanguage',!document.querySelector('.workflow-preview').textContent.includes('積算セッションに束ねて'));
        emit({initial:true,refreshed:true,secure:isSecureContext,...report});
      })().catch(error=>emit({error:String(error),...report}));
    `, resolveDir: resolve('apps/desktop/ui'), sourcefile: 'workflow-smoke.tsx', loader: 'tsx' },
    bundle: true, write: false, format: 'iife', conditions: ['browser'], plugins: [solidPlugin()],
  });
  const html = join(directory, 'test.html');
  const css = readFileSync('apps/desktop/ui/node_modules/@chronista-club/creo-ui/dist/tokens.css','utf8') + readFileSync('apps/desktop/ui/src/index.css','utf8');
  writeFileSync(html, `<html lang="ja" data-theme="mint-dark"><style>${css}</style><div id="root"></div><script>${bundle.outputFiles[0].text}</script></html>`);
  const swift = join(directory, 'test.swift');
  writeFileSync(swift, `
import Cocoa
import WebKit
class Receiver: NSObject, WKScriptMessageHandler {
 func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
  print(message.body)
  if CommandLine.arguments.count > 2 && !CommandLine.arguments[2].isEmpty {
   view.takeSnapshot(with: nil) { image, error in
    if let tiff = image?.tiffRepresentation, let rep = NSBitmapImageRep(data:tiff), let png = rep.representation(using:.png, properties:[:]) {
     try? png.write(to:URL(fileURLWithPath:CommandLine.arguments[2]))
    }
    NSApplication.shared.terminate(nil)
   }
  } else { NSApplication.shared.terminate(nil) }
 }
}
let app = NSApplication.shared
let receiver = Receiver()
let config = WKWebViewConfiguration()
config.userContentController.add(receiver, name: "result")
let view = WKWebView(frame: NSRect(x:0,y:0,width:1000,height:760), configuration: config)
let window = NSWindow(contentRect:view.frame, styleMask:[.titled], backing:.buffered, defer:false)
window.contentView = view
view.loadHTMLString(try String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8), baseURL: nil)
DispatchQueue.main.asyncAfter(deadline: .now()+5) { app.terminate(nil) }
app.run()
`);
  const result = spawnSync('swift', [swift, html, snapshotPath], { encoding: 'utf8', timeout: 60000 });
  const lines = result.stdout?.trim().split('\n') ?? [];
  const report = JSON.parse(lines.find(line => line.startsWith('{')) || '{}');
  console.log(report);
  if (result.status !== 0 || !report.initial || !report.refreshed || report.secure !== false) {
    throw new Error(`プロジェクト作業フローの検証に失敗: ${result.stderr || ''}`);
  }
} finally { rmSync(directory, { recursive: true, force: true }); }
