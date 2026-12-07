/** 実 WKWebView + mock IPC: 新会話の重複防止・失敗復帰・案件分離・設定再取得。 */
import { build } from 'esbuild';
import { solidPlugin } from './solid-plugin.mjs';
import { mkdtempSync, writeFileSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';
import { spawnSync } from 'node:child_process';

if (process.platform !== 'darwin') throw new Error('macOS WKWebView が必要です');
const out = process.argv[2] ? resolve(process.argv[2]) : null;
const directory = mkdtempSync(join(tmpdir(), 'gfp-new-conversation-'));
try {
  const bundle = await build({
    stdin: { contents: `
      import { render } from '@solidjs/web';
      import { createSignal, flush } from 'solid-js';
      import NewConversation from './src/integrations/agent-chat/components/NewConversation';
      const origClick = HTMLElement.prototype.click;
      HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
      const origDispatch = EventTarget.prototype.dispatchEvent;
      EventTarget.prototype.dispatchEvent = function(e) { const r = origDispatch.call(this, e); try { flush(); } catch {} return r; };
      const calls=[];
      const [project,setProject]=createSignal('p');
      const [busy,setBusy]=createSignal(false);
      const post=value=>window.webkit.messageHandlers.result.postMessage(JSON.stringify(value));
      window.addEventListener('error', e=>post({error:e.message}));
      const emit=(request_id,error,project_id=project())=>window.dispatchEvent(new CustomEvent('gfp:new-conversation',{detail:{project_id,request_id,error}}));
      render(()=>NewConversation({get projectId(){return project()},conversationKey:"current",get busy(){return busy()},send:c=>calls.push(c)}),document.getElementById('legacy'));
      const delay=()=>new Promise(r=>setTimeout(r,40));
      (async()=>{try {
        await delay();
        const open=()=>document.querySelector('.conversation-history-button').click();
        const submit=()=>document.querySelector('dialog footer button:last-child').click();
        open();submit();submit();
        const request=calls[0];
        const bound=request.type==='new_conversation'&&request.project_id==='p'&&request.conversation_key==='current';
        const deduplicated=calls.length===1;
        emit('stale',null);await delay();
        const ignoresStale=document.querySelector('dialog').open;
        emit(request.request_id,'保存失敗');await delay();
        const retryable=document.querySelector('[role="alert"]').textContent==='保存失敗'&&!document.querySelector('dialog footer button:last-child').disabled;
        submit();emit(calls[1].request_id,null);await delay();
        const successCloses=!document.querySelector('dialog').open;
        const refreshesConversation=calls.some(c=>c.type==='attach'&&c.project_id==='p');
        setBusy(true);await delay();
        const rejectsBusy=document.querySelector('.conversation-history-button').disabled;
        setBusy(false);open();submit();const last=calls.at(-1);
        setProject('other');await delay();emit(last.request_id,'古い失敗','p');await delay();
        const ignoresOldProject=!document.querySelector('dialog').open&&!document.querySelector('[role="alert"]');
        post({bound,deduplicated,ignoresStale,retryable,successCloses,refreshesConversation,rejectsBusy,ignoresOldProject});
      }catch(e){post({error:String(e)})}})();
    `, resolveDir: resolve('apps/desktop/ui'), sourcefile: 'new-conversation-smoke.tsx', loader: 'tsx' },
    bundle: true, write: false, format: 'iife', conditions: ['browser'], preserveSymlinks: true, plugins: [solidPlugin()],
  });
  const css = ['node_modules/@chronista-club/creo-ui/dist/tokens.css', 'src/index.css']
    .map(path => readFileSync(resolve('apps/desktop/ui', path), 'utf8')).join('\n');
  const html = join(directory, 'test.html');
  writeFileSync(html, `<html data-theme="mint-dark"><head><style>${css}</style>
    <style>body{background:var(--color-bg,#111);padding:12px}body>section{width:860px;margin-bottom:16px}</style></head>
    <body><section id="legacy"></section><section id="shared"></section><section id="unsupported"></section>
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
DispatchQueue.main.asyncAfter(deadline: .now()+30) { app.terminate(nil) }
app.run()
`);
  const result = spawnSync('swift', out ? [swift, html, out] : [swift, html], { encoding: 'utf8', timeout: 90000 });
  const lines = result.stdout?.trim().split('\n') ?? [];
  const report = JSON.parse(lines.find(line => line.startsWith('{')) || '{}');
  console.log(report);
  const ok = ['bound','deduplicated','ignoresStale','retryable','successCloses','refreshesConversation','rejectsBusy','ignoresOldProject'].every(key=>report[key]===true);
  if (result.status !== 0 || !ok) throw new Error(`新しい会話の操作に失敗: ${result.stderr || ''}`);
} finally { rmSync(directory, { recursive: true, force: true }); }
