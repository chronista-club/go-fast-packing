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
      import BoxFolders from './src/workspace/components/BoxFolders';
      window.addEventListener('error', event => window.webkit.messageHandlers.result.postMessage(JSON.stringify({error: event.message})));
      let requests = 0;
      window.ipc = { postMessage(raw) {
        const request = JSON.parse(raw);
        if (request.kind !== 'box') return;
        requests++;
        setTimeout(() => window.dispatchEvent(new CustomEvent('gfp:box-folders', {
          detail: { request_id: request.request_id, root: {id:'0',name:'案件'}, folders: [{id:'123',name:'サンプル案件A'}] }
        })), 0);
      }};
      try { render(BoxFolders, document.getElementById('root')); } catch(error) { window.webkit.messageHandlers.result.postMessage(JSON.stringify({error: String(error), stack: error.stack})); }
      setTimeout(() => {
        const initial = requests === 1 && document.body.textContent.includes('サンプル案件A') && document.body.textContent.includes('案件');
        document.querySelector('button').click();
        setTimeout(() => window.webkit.messageHandlers.result.postMessage(JSON.stringify({
          initial, refreshed: requests === 2, secure: isSecureContext,
          uuidAvailable: typeof crypto.randomUUID === 'function'
        })), 50);
      }, 100);
    `, resolveDir: resolve('apps/desktop/ui'), sourcefile: 'box-smoke.tsx', loader: 'tsx' },
    bundle: true, write: false, format: 'iife', conditions: ['browser'], preserveSymlinks: true, plugins: [solidPlugin()],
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
