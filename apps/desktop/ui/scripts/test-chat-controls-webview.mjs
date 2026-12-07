/**
 * memory: 設計記録
 * macOS の実 WKWebView で、Codex の入力設定と Claude の保存モデル表示を検証する。
 * host が codex_config を出すときは共有の設定一式 + GFP の 4 段階、出さないときは従来の表示。
 * 引数に出力先を渡すと、検証終了時の画面を PNG で保存する（見た目の確認用）。
 */
import { build } from 'esbuild';
import { solidPlugin } from './solid-plugin.mjs';
import { mkdtempSync, writeFileSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';
import { spawnSync } from 'node:child_process';

if (process.platform !== 'darwin') throw new Error('macOS WKWebView が必要です');
const out = process.argv[2] ? resolve(process.argv[2]) : null;
const directory = mkdtempSync(join(tmpdir(), 'gfp-chat-controls-'));
try {
  const bundle = await build({
    stdin: { contents: `
      import { render } from '@solidjs/web';
      import { flush } from 'solid-js';
      import App from './src/App';
      const origClick = HTMLElement.prototype.click;
      HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
      const origDispatch = EventTarget.prototype.dispatchEvent;
      EventTarget.prototype.dispatchEvent = function(e) { const r = origDispatch.call(this, e); try { flush(); } catch {} return r; };
      const calls = [];
      const post = value => window.webkit.messageHandlers.result.postMessage(JSON.stringify(value));
      const emit = (name, detail) => window.dispatchEvent(new CustomEvent(name, {detail}));
      const event = event => emit('gfp:echoes-event', {project_id:'p', event});
      window.addEventListener('error', e => post({error:e.message}));
      window.ipc = {postMessage(raw) {
        const msg = JSON.parse(raw); if(msg.kind !== 'echoes') return;
        calls.push(msg.cmd);
        if(msg.cmd.type === 'get_settings') setTimeout(() => emit('gfp:ai-settings', {
          request_id:msg.cmd.request_id, engine:'codex', error:null, installed:{codex:true,claude:true}, theme:'mint'
        }),0);
        // テーマの保存: window.themeFails が立っていれば失敗を返す
        if(msg.cmd.type === 'set_theme') setTimeout(() => emit('gfp:ai-settings', {
          request_id:msg.cmd.request_id, engine:'codex', installed:{codex:true,claude:true},
          error:window.themeFails ? '書き込めません' : null, theme:window.themeFails ? 'sora' : msg.cmd.theme
        }),0);
      }};
      render(App, document.getElementById('root'));
      const delay = () => new Promise(r=>setTimeout(r,80));
      (async()=>{try{
        await delay();
        emit('gfp:echoes-sessions',{active_project_id:'p',projects:[{id:'p',name:'UI検証',last_active_ms:0,engine:'codex'}]});
        event({kind:'codex_permission_state',conversation_key:'c',selected:'standard',effective:'standard',error:null});
        event({kind:'codex_config',request_id:null,error:null,config:{models:[{model:'test-model',label:'Test model',efforts:['low','high'],default_effort:'low'}],model:'test-model',effort:'low',selection:null,error:null}});
        await delay();
        const effort=document.querySelector('[aria-label="Codex effort"]');
        effort.value='high';effort.dispatchEvent(new Event('change',{bubbles:true}));
        const selection=calls.find(c=>c.type==='set_codex_selection');
        const savedOnlyAfterAck=effort.value==='low';
        event({kind:'codex_config',request_id:selection.request_id,error:null,config:null});
        emit('gfp:conversation-status',{project_id:'p',busy:true});
        await delay();
        const settingsDisabledWhileBusy=document.querySelector('[aria-label="Codex model"]').disabled;
        const disabledWithoutTurn=document.querySelector('[aria-label="応答を停止"]').disabled;
        event({kind:'codex_queue',request_id:null,error:null,queue:{thread_id:'thread',turn_id:'turn',ready:true,items:[],error:null}});
        await delay();
        event({kind:'codex_queue',request_id:null,error:null,queue:{thread_id:'thread',turn_id:'turn',ready:false,items:[],error:'一覧取得失敗'}});
        document.querySelector('[aria-label="応答を停止"]').click();
        const stop=calls.find(c=>c.type==='codex_input'&&c.action.kind==='interrupt');
        const stopRouted=stop?.project_id==='p'&&stop?.conversation_key==='c'&&stop?.thread_id==='thread'&&stop?.action.turn_id==='turn';
        event({kind:'codex_queue',request_id:stop?.request_id ?? 'not-sent',error:null,queue:null});
        await delay();
        const ackIsNotCompletion=!!document.querySelector('[aria-label="応答を停止"]')&&document.querySelector('[aria-label="応答を停止"]').disabled;
        event({kind:'turn_completed',session_id:'thread'});
        await delay();
        const completed=!document.querySelector('[aria-label="応答を停止"]');
        event({kind:'codex_queue',request_id:null,error:null,queue:{thread_id:'thread',turn_id:'queued-turn',ready:true,items:[],error:null}});
        await delay();
        const queueStartsBusy=!!document.querySelector('[aria-label="応答を停止"]');
        // 停止の失敗は 1 か所だけに出し、次の操作をふさがない。列は設定の下・入力欄のすぐ上。
        event({kind:'codex_queue',request_id:null,error:null,queue:{thread_id:'thread',turn_id:'queued-turn',ready:true,error:null,items:[
          {id:'q1',client_id:'c1',text:'2 階の床面積も拾って',editable:true}]}});
        await delay();
        document.querySelector('[aria-label="応答を停止"]').click();
        const stop2=calls.filter(c=>c.type==='codex_input'&&c.action.kind==='interrupt').at(-1);
        event({kind:'codex_queue',request_id:stop2.request_id,error:'停止できませんでした',queue:null});
        await delay();
        const stopFailureShownOnce=[...document.querySelectorAll('.companion-chat > *')].filter(e=>e.textContent.includes('停止できませんでした')).length===1;
        const nextUnblocked=!document.querySelector('.companion-chat > .codex-queue[role="status"]');
        const orderOf=sel=>parseInt(getComputedStyle(document.querySelector('.companion-chat > '+sel)).order);
        const queueAboveInput=orderOf('.chat-head')<orderOf('section.codex-queue')&&orderOf('section.codex-queue')<orderOf('.chat-input-wrap');
        // アプリの設定: 左下の歯車から画面中央のダイアログを開き、テーマをその場で切り替える。
        const gear=document.querySelector('.sidebar > .sidebar-foot > .sidebar-gear');
        const gearAtBottom=!!gear&&document.querySelector('.sidebar').lastElementChild.contains(gear);
        const noTopSettings=!document.querySelector('.sidebar-settings');
        gear.click();
        await delay();
        const dialog=document.querySelector('dialog.ai-settings-dialog');
        const settingsOpen=!!dialog?.open&&[...dialog.querySelectorAll('h3')].map(h=>h.textContent).join('/')==='ストレージ/ツール/連携/表示/Agent';
        // 起動時は保存済みのテーマ（mint）。選ぶと set_theme を送り、成功なら残り、失敗なら確定値へ戻る。
        const bootTheme=document.documentElement.dataset.theme;
        [...dialog.querySelectorAll('input[name="theme"]')][2].click();
        await delay();
        const saved=calls.filter(c=>c.type==='set_theme').at(-1);
        const themeSwitched=bootTheme==='mint-dark'&&saved?.theme==='sora'&&document.documentElement.dataset.theme==='sora-dark';
        window.themeFails=true;
        [...dialog.querySelectorAll('input[name="theme"]')][3].click();
        await delay();
        const themeReverted=document.documentElement.dataset.theme==='sora-dark'&&dialog.textContent.includes('書き込めません');
        window.themeFails=false;
        dialog.close();
        // Claude 再起動直後: transcript に SessionInit が無くても保存モデルを表示する。
        const projects=[
          {id:'p',name:'保存済み',last_active_ms:0,engine:'claude',model:'claude-sonnet-5-5'},
          {id:'q',name:'別の案件',last_active_ms:0,engine:'claude',model:'haiku'},
          {id:'r',name:'未設定',last_active_ms:0,engine:'claude',model:null},
        ];
        const attach=async id=>{
          emit('gfp:echoes-sessions',{active_project_id:id,projects});
          emit('gfp:echoes-event',{project_id:id,event:{kind:'replay_start'}});
          // ここは IPC 応答を待たない同期イベント。背景 WebView の timer throttle を避けて更新を流す。
          await Promise.resolve();
        };
        const picker=()=>document.querySelector('.echoes-model-select');
        await attach('p');
        const restoredBeforeFirstTurn=picker().value==='sonnet'&&!document.querySelector('.echoes-model-pending');
        event({kind:'session_init',session_id:'claude-session',model:'claude-fable-5',mcp_servers:[]});
        await Promise.resolve();
        const measuredModelWins=picker().value==='fable';
        picker().value='opus';picker().dispatchEvent(new Event('change',{bubbles:true}));
        event({kind:'session_init',session_id:'claude-session',model:'claude-sonnet-5-5',mcp_servers:[]});
        await Promise.resolve();
        const explicitChoiceWins=picker().value==='opus'&&!!document.querySelector('.echoes-model-pending')&&calls.filter(c=>c.type==='set_model').at(-1)?.model==='opus';
        await attach('q');
        const projectSwitchRestoresOwnModel=picker().value==='haiku'&&!document.querySelector('.echoes-model-pending');
        await attach('r');
        const unrecordedUsesDefault=picker().value==='opus';
        post({restoredBeforeFirstTurn,measuredModelWins,explicitChoiceWins,projectSwitchRestoresOwnModel,unrecordedUsesDefault,gearAtBottom,noTopSettings,settingsOpen,themeSwitched,themeReverted,stopFailureShownOnce,nextUnblocked,queueAboveInput,queueStartsBusy,settingsDisabledWhileBusy,selectionRouted:selection.project_id==='p'&&selection.conversation_key==='c'&&selection.model==='test-model'&&selection.effort==='high',savedOnlyAfterAck,disabledWithoutTurn,stopRouted,ackIsNotCompletion,completed,controlsNearInput:parseInt(getComputedStyle(document.querySelector('.companion-chat > .chat-head')).order)===1});
      }catch(e){post({error:String(e),stack:e.stack})}})();
    `, resolveDir: resolve('apps/desktop/ui'), sourcefile: 'chat-controls-smoke.tsx', loader: 'tsx' },
    bundle: true, write: false, format: 'iife', conditions: ['browser'], preserveSymlinks: true, plugins: [solidPlugin()],
    loader: { '.svg': 'text' },
  });
  const css = ['node_modules/@chronista-club/creo-ui/dist/tokens.css', 'src/index.css']
    .map(path => readFileSync(resolve('apps/desktop/ui', path), 'utf8')).join('\n');
  const html = join(directory, 'test.html');
  writeFileSync(html, `<html data-theme="oldschool-dark"><head><style>${css}</style>
    <style>body{background:var(--color-bg,#111);padding:12px}body>section{width:860px;margin-bottom:16px}</style></head>
    <body><div id="root"></div>
    <script>${bundle.outputFiles[0].text}</script></body></html>`);
  const swift = join(directory, 'test.swift');
  writeFileSync(swift, `
import Cocoa
import WebKit
let out: String? = CommandLine.arguments.count > 2 ? CommandLine.arguments[2] : nil
class Receiver: NSObject, WKScriptMessageHandler {
 var view: WKWebView!
 func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
  print(message.body)
  guard let out = out else { NSApplication.shared.terminate(nil); return }
  view.takeSnapshot(with: nil) { image, _ in
   if let tiff = image?.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff),
      let png = rep.representation(using: .png, properties: [:]) { try? png.write(to: URL(fileURLWithPath: out)) }
   NSApplication.shared.terminate(nil)
  }
 }
}
let app = NSApplication.shared
let receiver = Receiver()
let config = WKWebViewConfiguration()
config.userContentController.add(receiver, name: "result")
let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 900, height: 420), configuration: config)
receiver.view = view
view.loadHTMLString(try String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8), baseURL: nil)
DispatchQueue.main.asyncAfter(deadline: .now()+8) { app.terminate(nil) }
app.run()
`);
  const result = spawnSync('swift', out ? [swift, html, out] : [swift, html], { encoding: 'utf8', timeout: 90000 });
  const lines = result.stdout?.trim().split('\n') ?? [];
  const report = JSON.parse(lines.find(line => line.startsWith('{')) || '{}');
  console.log(report);
  const ok = report.queueStartsBusy && report.settingsDisabledWhileBusy && report.selectionRouted && report.savedOnlyAfterAck && report.disabledWithoutTurn && report.stopRouted && report.ackIsNotCompletion && report.completed && report.controlsNearInput
    && report.stopFailureShownOnce && report.nextUnblocked && report.queueAboveInput
    && report.gearAtBottom && report.noTopSettings && report.settingsOpen && report.themeSwitched && report.themeReverted
    && report.restoredBeforeFirstTurn && report.measuredModelWins && report.explicitChoiceWins && report.projectSwitchRestoresOwnModel && report.unrecordedUsesDefault;
  if (result.status !== 0 || !ok) throw new Error(`チャット入力設定の表示に失敗: ${result.stderr || ''}`);
} finally { rmSync(directory, { recursive: true, force: true }); }
