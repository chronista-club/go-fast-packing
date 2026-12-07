/** macOS の実 WKWebView で、埋め込み HTML の Box 初回取得・更新を検証。 */
import { build } from 'esbuild';
import { solidPlugin } from './solid-plugin.mjs';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';
import { spawnSync } from 'node:child_process';

if (process.platform !== 'darwin') throw new Error('macOS WKWebView が必要です');
const directory = mkdtempSync(join(tmpdir(), 'gfp-box-webview-'));
try {
  const bundle = await build({
    stdin: { contents: `
      import { render } from '@solidjs/web';
      import { createComponent, createSignal, flush } from 'solid-js';
      import BoxDiscovery from './src/workspace/components/BoxDiscovery';
      const origClick = HTMLElement.prototype.click;
      HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
      const origDispatch = EventTarget.prototype.dispatchEvent;
      EventTarget.prototype.dispatchEvent = function(e) { const r = origDispatch.call(this, e); try { flush(); } catch {} return r; };
      window.addEventListener('error', event => window.webkit.messageHandlers.result.postMessage(JSON.stringify({error:event.message})));
      const requests = [];
      window.ipc = {postMessage(raw) {
        const req = JSON.parse(raw); requests.push(req);
        if(req.kind !== 'boxbrowse') return;
        const items = req.folder_id === '1' ? [{id:'2',name:'図面',type:'folder'}, {id:'3',name:'仕様.pdf',type:'file'}] : [{id:'4',name:'平面.pdf',type:'file',size:2048},{id:'5',name:'説明.txt',type:'file'}];
        setTimeout(() => window.dispatchEvent(new CustomEvent('gfp:box-items',{detail:{request_id:req.request_id,items}})), 0);
      }};
      let opened; const [opening,setOpening] = createSignal({pending:false});
      render(() => createComponent(BoxDiscovery,{folder:{id:'1',name:'案件'},onClose(){},onOpenCase(folder){opened=folder;setOpening({pending:true,message:'資料を取得中'});},get opening(){return opening();}}), document.getElementById('root'));
      const delay = () => new Promise(resolve => setTimeout(resolve,80));
      (async () => {
        await delay();
        const initial = document.querySelectorAll('.box-discovery-item').length === 2;
        document.querySelector('.box-discovery-item').click();
        await delay();
        const nested = requests.at(-1).folder_id === '2' && document.querySelectorAll('nav button').length === 2;
        const input = document.querySelector('input'); input.value = '平面'; input.dispatchEvent(new Event('input',{bubbles:true}));
        document.querySelector('.box-case-open button').click();
        const openingWorks = opened.id === '1' && document.querySelector('.box-case-open button').disabled && document.querySelector('.box-case-open').textContent.includes('資料を取得中');
        setOpening({pending:false,error:'取得失敗'});
        const retryWorks = !document.querySelector('.box-case-open button').disabled && document.querySelector('.box-case-open [role=alert]').textContent.includes('取得失敗');
        const filtered = document.querySelectorAll('.box-discovery-item').length === 1;
        document.querySelector('.box-discovery-item').click();
        const selected = document.querySelector('.box-discovery-detail').textContent.includes('平面.pdf');
        document.querySelector('nav button').click(); await delay();
        const back = requests.at(-1).folder_id === '1';
        window.webkit.messageHandlers.result.postMessage(JSON.stringify({initial,refreshed:nested && filtered && selected && back && openingWorks && retryWorks,secure:isSecureContext}));
      })();
    `, resolveDir: resolve('apps/desktop/ui'), sourcefile: 'box-smoke.tsx', loader: 'tsx' },
    bundle: true, write: false, format: 'iife', conditions: ['browser'], plugins: [solidPlugin()],
  });
  const html = join(directory, 'test.html');
  writeFileSync(html, `<div id="root"></div><script>${bundle.outputFiles[0].text}</script>`);
  const swift = join(directory, 'test.swift');
  writeFileSync(swift, `
import Cocoa
import WebKit
class Receiver: NSObject, WKScriptMessageHandler {
 func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
  print(message.body)
  NSApplication.shared.terminate(nil)
 }
}
let app = NSApplication.shared
let receiver = Receiver()
let config = WKWebViewConfiguration()
config.userContentController.add(receiver, name: "result")
let view = WKWebView(frame: .zero, configuration: config)
view.loadHTMLString(try String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8), baseURL: nil)
DispatchQueue.main.asyncAfter(deadline: .now()+5) { app.terminate(nil) }
app.run()
`);
  const result = spawnSync('swift', [swift, html], { encoding: 'utf8', timeout: 60000 });
  const lines = result.stdout?.trim().split('\n') ?? [];
  const report = JSON.parse(lines.find(line => line.startsWith('{')) || '{}');
  console.log(report);
  if (result.status !== 0 || !report.initial || !report.refreshed || report.secure !== false) {
    throw new Error(`Box 初回取得・更新に失敗: ${result.stderr || ''}`);
  }
} finally { rmSync(directory, { recursive: true, force: true }); }
