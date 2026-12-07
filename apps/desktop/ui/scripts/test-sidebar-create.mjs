/** 実 WKWebView で案件追加の位置、OS picker要求、選択後の作成を検証。 */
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
      import Sidebar from './src/shell/components/Sidebar';
      const origClick = HTMLElement.prototype.click;
      HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
      const origDispatch = EventTarget.prototype.dispatchEvent;
      EventTarget.prototype.dispatchEvent = function(e) { const r = origDispatch.call(this, e); try { flush(); } catch {} return r; };
      const report = {};
      const emit = value => window.webkit.messageHandlers.result.postMessage(JSON.stringify(value));
      const check = (key, value) => { if (!value) throw new Error(key); report[key] = true; };
      const [picked, setPicked] = createSignal(null);
      let created = ''; let picks = 0;
      render(() => createComponent(Sidebar, {
        rows: [{id:'existing',name:'既存案件',available:true,lastActiveMs:Date.now(),engine:'codex'}],
        activeId:'existing', busy:new Map(), confirmRemoveId:null,
        get pickedCaseDir(){return picked();}, mcp:{},
        onPickCaseDir:()=>{picks++;}, onCancelCreate:()=>setPicked(null),
        onBrowseBox:()=>{}, onCreateProject:name=>{created=name;setPicked(null);},
        onSettings:()=>{}, onSwitch:()=>{}, onRemoveClick:()=>{}, onRename:()=>{},
        onRelinkCaseDir:()=>{}, onMcpLogin:()=>{}, onMcpLogout:()=>{},
      }), document.getElementById('root'));
      const delay = () => new Promise(resolve=>setTimeout(resolve,0));
      (async()=>{
        await delay();
        check('initiallyCollapsed',!document.querySelector('.sidebar-new-form'));
        const toggle=document.querySelector('[aria-label="案件を追加"]');
        check('accessiblePicker',toggle?.getAttribute('aria-haspopup')==='dialog');
        check('existingVisible',document.querySelector('.session-title').textContent==='既存案件');
        const rowRect=document.querySelector('.session-row').getBoundingClientRect();
        const toggleRect=toggle.getBoundingClientRect();
        const sidebarRect=document.querySelector('.sidebar').getBoundingClientRect();
        check('addBelowCases',toggleRect.top>=rowRect.bottom && toggleRect.top-rowRect.bottom<32);
        check('addCentered',Math.abs((toggleRect.left+toggleRect.right-sidebarRect.left-sidebarRect.right)/2)<2);
        toggle.click(); await delay();
        check('directPicker',picks===1);
        check('cancelNoCreate',!document.querySelector('.sidebar-new-form')&&created==='');
        setPicked({path:'/tmp/case',suggested_name:'案件'}); await delay();
        check('opensAfterSelection',!!document.querySelector('.sidebar-new-form'));
        const input=document.querySelector('.sidebar-new-name'); input.value='入力途中';input.dispatchEvent(new Event('input',{bubbles:true}));
        toggle.click(); await delay();
        check('reopensPicker',picks===2);
        check('draftPreserved',document.querySelector('.sidebar-new-name').value==='入力途中');
        document.querySelector('.sidebar-pick-case').click(); await delay();
        check('folderChangeUsesPicker',picks===3);
        document.querySelector('.sidebar-new').click();
        check('createsWithDraft',created==='入力途中');
        check('closesAfterCreate',!document.querySelector('.sidebar-new-form'));
        emit({...report,passed:true});
      })().catch(error=>emit({...report,error:String(error)}));
    `, resolveDir: resolve('apps/desktop/ui'), sourcefile: 'workflow-smoke.tsx', loader: 'tsx' },
    bundle: true, write: false, loader: {'.svg':'text'}, format: 'iife', conditions: ['browser'], plugins: [solidPlugin()],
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
  if (result.status !== 0 || !report.passed) {
    throw new Error(`案件作成フォームの検証に失敗: ${result.stderr || ''}`);
  }
} finally { rmSync(directory, { recursive: true, force: true }); }
