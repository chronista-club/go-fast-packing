/**
 * macOS の実 WKWebView で、Codex の入力設定（design 11）の切替を検証する。
 * host が codex_config を出すときは共有の設定一式 + GFP の 4 段階、出さないときは従来の表示。
 * 引数に出力先を渡すと、両方の状態の画面を PNG で保存する（見た目の確認用）。
 */
import { build } from 'esbuild';
import { solidPlugin } from './solid-plugin.mjs';
import { mkdtempSync, writeFileSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';
import { spawnSync } from 'node:child_process';

if (process.platform !== 'darwin') throw new Error('macOS WKWebView が必要です');
const out = process.argv[2] ? resolve(process.argv[2]) : null;
const directory = mkdtempSync(join(tmpdir(), 'gfp-codex-settings-'));
try {
  const bundle = await build({
    stdin: { contents: `
      import { render } from '@solidjs/web';
      import ChatLog from './src/integrations/agent-chat/components/ChatLog';
      import { emptyChatState } from './src/integrations/agent-chat/echoes';
      const post = value => window.webkit.messageHandlers.result.postMessage(JSON.stringify(value));
      window.addEventListener('error', event => post({ error: event.message }));
      const calls = [];
      const permission = { conversation_key: 'c', selected: 'full_access', effective: 'full_access', error: null };
      const mount = (id, state, supportsMode = true) => render(() => ChatLog({
        state, logRef: () => {}, engine: 'codex', modelValue: 'default', modelPending: false, onModelChange: () => {},
        codexPermissionPending: false, onCodexPermissionChange: mode => calls.push(['permission', mode]),
        onCodexSelection: (model, effort) => calls.push(['selection', model, effort]),
        onCodexMode: supportsMode ? mode => calls.push(['mode', mode]) : undefined,
        permissionMode: 'default', onPermissionModeChange: () => {}, onPermissionDecide: () => {},
      }), document.getElementById(id));
      const legacy = emptyChatState(); legacy.codexPermission = permission;
      const shared = emptyChatState(); shared.codexPermission = permission;
      shared.codexConfig = {
        models: [{ model: 'gpt-5.5-codex', label: 'GPT-5.5 Codex', efforts: ['low', 'medium', 'high'], default_effort: 'medium' }],
        model: 'gpt-5.5-codex', effort: 'medium', selection: null, error: null,
        runtime: { approval: 'never', cwd: '/案件/GFP', reviewer: 'user', preset: 'full-access', sandbox: 'dangerFullAccess',
          network_access: true, writable_roots: ['/案件/GFP'], profile: null, mode: 'default' },
      };
      try { mount('legacy', legacy); mount('shared', shared); mount('unsupported', shared, false); } catch (error) { post({ error: String(error), stack: error.stack }); }
      setTimeout(() => {
        const L = document.getElementById('legacy'), S = document.getElementById('shared');
        const effort = S.querySelector('select[aria-label="Codex effort"]');
        effort.value = 'high'; effort.dispatchEvent(new Event('change', { bubbles: true }));
        const mode = S.querySelector('select[aria-label="Codex mode"]');
        mode.value = 'plan'; mode.dispatchEvent(new Event('change', { bubbles: true }));
        post({
          loadingVisible: L.textContent.includes('モデル候補を取得中') && L.textContent.includes('フルアクセス') && L.textContent.includes('適用済み設定'),
          unsupportedDisabled: document.querySelector('#unsupported select[aria-label="Codex mode"]').disabled,
          sharedControls: !!S.querySelector('select[aria-label="Codex model"]') && !!effort && !!mode,
          sharedPermissionSlot: S.querySelector('.codex-permissions button')?.textContent === 'フルアクセス',
          // GFP は config/read を実効範囲と見なさない。「確認中」を出さず、受理された設定を出す。
          // 共有部品の native 実効権限（「実効権限: approval / sandbox」）も出さない。4 段階側の対応表の文字列とは区別する。
          noRuntimePending: !S.textContent.includes('実効権限を確認中') && !S.textContent.includes('実効権限: '),
          appliedEffective: !!S.querySelector('.codex-permissions-effective'),
          // 確定値が届くまで選択は画面に残らない（保存結果で反映）
          effortReverted: effort.value === 'medium', modeReverted: mode.value === 'default',
          calls,
        });
      }, 150);
    `, resolveDir: resolve('apps/desktop/ui'), sourcefile: 'codex-settings-smoke.tsx', loader: 'tsx' },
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
DispatchQueue.main.asyncAfter(deadline: .now()+8) { app.terminate(nil) }
app.run()
`);
  const result = spawnSync('swift', out ? [swift, html, out] : [swift, html], { encoding: 'utf8', timeout: 90000 });
  const lines = result.stdout?.trim().split('\n') ?? [];
  const report = JSON.parse(lines.find(line => line.startsWith('{')) || '{}');
  console.log(report);
  const ok = report.unsupportedDisabled && report.loadingVisible && report.sharedControls && report.sharedPermissionSlot && report.noRuntimePending
    && report.appliedEffective && report.effortReverted && report.modeReverted
    && JSON.stringify(report.calls) === JSON.stringify([['selection', 'gpt-5.5-codex', 'high'], ['mode', 'plan']]);
  if (result.status !== 0 || !ok) throw new Error(`Codex 入力設定の表示に失敗: ${result.stderr || ''}`);
} finally { rmSync(directory, { recursive: true, force: true }); }
