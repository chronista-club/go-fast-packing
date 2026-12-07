/**
 * macOS の実 WKWebView で、Codex の送信待ちの列と画像添付（design 12）を検証する。
 * 列の行と操作・画像の貼り付けで付くチップと外す操作・「次に実行」ボタンを確かめる。
 * 引数に出力先を渡すと画面を PNG で保存する（見た目の確認用）。
 */
import { build } from 'esbuild';
import { solidPlugin } from './solid-plugin.mjs';
import { mkdtempSync, writeFileSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';
import { spawnSync } from 'node:child_process';

if (process.platform !== 'darwin') throw new Error('macOS WKWebView が必要です');
const out = process.argv[2] ? resolve(process.argv[2]) : null;
const directory = mkdtempSync(join(tmpdir(), 'gfp-codex-queue-'));
try {
  const bundle = await build({
    stdin: { contents: `
      import { render } from '@solidjs/web';
      import { CodexQueuePanel } from '@chronista-club/agent-chat/codex-queue';
      import { createImageAttachments } from '@chronista-club/agent-chat/images';
      import Composer from './src/integrations/agent-chat/components/Composer';
      const post = value => window.webkit.messageHandlers.result.postMessage(JSON.stringify(value));
      window.addEventListener('error', event => post({ error: event.message }));
      const acts = [];
      const queue = { thread_id: 'thread', turn_id: 'turn', ready: true, error: null, items: [
        { id: 'q1', client_id: 'c1', text: '2 階の床面積も拾って', editable: true },
        { id: 'q2', client_id: 'c2', text: '外壁の仕上げを確認して', editable: true },
      ] };
      const images = createImageAttachments(() => true);
      let queued = 0, stopped = 0;
      try {
        render(() => [
          CodexQueuePanel({ queue, busy: false, edits: {}, edit: () => {}, act: action => { acts.push(action); return true; } }),
          Composer({ value: '基礎の数量を見直して', busy: true, onStop: () => { stopped++; }, onInput: () => {}, onSend: () => {}, images,
            queue: { disabled: false, onQueue: () => { queued++; } } }),
        ], document.getElementById('root'));
      } catch (error) { post({ error: String(error), stack: error.stack }); }
      // 1x1 の PNG を貼り付ける（同期で判定し、画像なら既定動作を止める）
      const png = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='), c => c.charCodeAt(0));
      const dt = new DataTransfer();
      dt.items.add(new File([png], 'shot.png', { type: 'image/png' }));
      const textarea = document.querySelector('.chat-input textarea');
      const paste = new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true });
      textarea.dispatchEvent(paste);
      setTimeout(() => {
        const stop = document.querySelector('[aria-label="応答を停止"]');
        stop?.click();
        const rows = document.querySelectorAll('.codex-queue-row').length;
        document.querySelector('[data-queue-down]').click();
        document.querySelector('[data-queue-delete]').click();
        document.querySelector('.chat-input-queue').click();
        const chips = document.querySelectorAll('.conversation-attachment').length;
        post({
          filePicker: !!document.querySelector('.chat-input input[type="file"]'), stopped, stopEnabled: !!stop && !stop.disabled, rows, heading: document.querySelector('.codex-queue-heading')?.textContent?.includes('次に実行する · 2'),
          pastePrevented: paste.defaultPrevented, chips, queued,
          acts,
          wire: images.attachments().map(a => a.mediaType),
        });
      }, 300);
    `, resolveDir: resolve('apps/desktop/ui'), sourcefile: 'codex-queue-smoke.tsx', loader: 'tsx' },
    bundle: true, write: false, format: 'iife', conditions: ['browser'], preserveSymlinks: true, plugins: [solidPlugin()],
  });
  const css = ['node_modules/@chronista-club/creo-ui/dist/tokens.css', 'src/index.css']
    .map(path => readFileSync(resolve('apps/desktop/ui', path), 'utf8')).join('\n');
  const html = join(directory, 'test.html');
  writeFileSync(html, `<html data-theme="mint-dark"><head><style>${css}</style>
    <style>body{background:var(--color-bg,#111);padding:12px}body>section{width:860px;margin-bottom:16px}</style></head>
    <body><section id="root" class="companion-chat" style="width:520px"></section>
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
  const ok = report.filePicker && report.stopped === 1 && report.stopEnabled && report.rows === 2 && report.heading && report.pastePrevented && report.chips === 1 && report.queued === 1
    && JSON.stringify(report.acts) === JSON.stringify([{ kind: 'reorder', ids: ['q2', 'q1'] }, { kind: 'delete', id: 'q1' }])
    && JSON.stringify(report.wire) === JSON.stringify(['image/png']);
  if (result.status !== 0 || !ok) throw new Error(`Codex の送信待ちの列・画像添付の表示に失敗: ${result.stderr || ''}`);
} finally { rmSync(directory, { recursive: true, force: true }); }
