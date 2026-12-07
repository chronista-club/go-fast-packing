/**
 * 公開サイトを実 WKWebView で開き、トップの 3D モデルが実際に描かれることと、使い方のリンクが生きていることを確かめる。
 * macOS 専用・手動（CI では回さない）。Three.js は CDN から読むのでネットワークが要る。
 *
 *   node apps/portal/scripts/check-webview.mjs [baseURL] [snapshotDir] [sizes]
 *
 * baseURL を省く（空文字）と public/ をこの script が配る。配備前後の確認には image を動かした URL や https://gfp.works を渡す。
 * sizes はトップを開く画面の大きさ（既定 "1280x900,390x844"）。構図を変えたときは他の大きさでも画像を見る。
 * この Mac の画面より大きい窓は正しく撮れない（3D だけ小さく淡く写る）。画面に収まる大きさを渡す。
 * 2026-11-11 の障害（モデルが別コンテナのパスを指していて 502）は、ページは 200 を返すので HTTP の確認では見えなかった。
 * ここでは WebGL の canvas に描かれた画素（= モデルの線）があるかまで見る。
 */
import { createServer } from 'node:http';
import { mkdtempSync, readFileSync, writeFileSync, rmSync, existsSync, statSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve, extname, normalize } from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

if (process.platform !== 'darwin') throw new Error('macOS WKWebView が必要です');
const pub = resolve(fileURLToPath(new URL('../public', import.meta.url)));
const snapshotDir = process.argv[3] ?? '';
const sizes = (process.argv[4] ?? '1280x900,390x844').split(',');
if (snapshotDir) mkdirSync(snapshotDir, { recursive: true });

const types = { '.html': 'text/html; charset=utf-8', '.css': 'text/css', '.js': 'text/javascript', '.glb': 'model/gltf-binary' };
let server = null;
let base = process.argv[2] ?? '';
if (!base) {
  server = createServer((req, res) => {
    let path = normalize(decodeURIComponent(new URL(req.url, 'http://x').pathname));
    let file = join(pub, path);
    if (!file.startsWith(pub)) { res.writeHead(403).end(); return; }
    if (existsSync(file) && statSync(file).isDirectory()) file = join(file, 'index.html');
    if (!existsSync(file)) { res.writeHead(404).end(); return; }
    res.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream' }).end(readFileSync(file));
  });
  await new Promise(r => server.listen(0, '127.0.0.1', r));
  base = `http://127.0.0.1:${server.address().port}`;
}
base = base.replace(/\/$/, '');

const directory = mkdtempSync(join(tmpdir(), 'gfp-portal-'));
// ページに差し込む検査。結果は messageHandlers.result へ 1 回だけ返す。
const probe = `
(async () => {
  const errors = [];
  addEventListener('error', e => errors.push(String(e.message)));
  const post = v => window.webkit.messageHandlers.result.postMessage(JSON.stringify(v));
  const wait = ms => new Promise(r => setTimeout(r, ms));
  const page = location.pathname;
  const out = { page, title: document.title, errors };
  if (page === '/') {
    const hint = () => document.getElementById('hint');
    const hidden = () => !hint() || getComputedStyle(hint()).display === 'none';
    const glb = () => performance.getEntriesByType('resource').find(e => /\\.glb(\\?|$)/.test(e.name));
    const deadline = Date.now() + 20000;
    while (Date.now() < deadline && !hidden() && !(glb() && glb().responseEnd > 0)) await wait(200);
    await wait(2000); // モデルの配置と最初の描画を待つ
    const entry = glb();
    out.model = entry ? new URL(entry.name).pathname : null;
    out.modelStatus = entry ? (await fetch(entry.name, { method: 'HEAD' }).then(r => r.status).catch(() => 0)) : null;
    out.hintVisible = !hidden(); // 読み込みに失敗するとページ自身が hint を消す
    // 描画済みの canvas を同じフレームの中で写して、見える線の画素を数える（背景は透過。色が出るのはモデルの線だけ）。
    // alpha だけで数えない: 奥行きの霧に溶けた線は alpha を持ったまま背景と同じ色になり、目には見えない。
    const drawn = () => new Promise(res => requestAnimationFrame(() => requestAnimationFrame(() => {
      const gl = document.querySelector('#stage canvas');
      if (!gl) return res(null);
      const c = document.createElement('canvas'); c.width = 320; c.height = Math.max(1, Math.round(320 * gl.height / gl.width));
      const ctx = c.getContext('2d'); ctx.drawImage(gl, 0, 0, c.width, c.height);
      const d = ctx.getImageData(0, 0, c.width, c.height).data; let n = 0;
      for (let i = 3; i < d.length; i += 4) if (d[i] > 40 && Math.max(d[i - 3], d[i - 2], d[i - 1]) > 60) n++;
      res(n / (d.length / 4));
    })));
    out.drawn = await drawn();
    // いちばん遠くまで引いても線が見えること（hint が scroll to zoom と案内している）
    const stageCanvas = document.querySelector('#stage canvas');
    if (stageCanvas) {
      for (let i = 0; i < 10; i++) stageCanvas.dispatchEvent(new WheelEvent('wheel', { deltaY: 240, bubbles: true, cancelable: true }));
      await wait(1200); // 慣性が収まるまで
      out.drawnZoomedOut = await drawn();
      // 画像は置いたときの構図で撮る（resize でページが距離を決め直す）
      dispatchEvent(new Event('resize'));
      await wait(600);
    }
    out.hosts = [...new Set(performance.getEntriesByType('resource').map(e => new URL(e.name).host))].sort();
    out.overflowX = document.documentElement.scrollWidth > innerWidth + 1;
    out.text = document.querySelector('.overlay').innerText;
  } else {
    // サイト内のリンクは応答を確かめる。別 origin の gfp.works を指すリンクは、それだけで不合格（-1）にする
    // （Portal は / から始まるパスだけを使う。host 付きで書くと、別のコンテナが配る場所を指しても気づけない）。
    out.links = {};
    for (const a of document.querySelectorAll('a[href]')) {
      const u = new URL(a.href);
      if (!/^https?:$/.test(u.protocol)) continue;
      if (u.origin === location.origin) out.links[u.pathname] ??= await fetch(u.href).then(r => r.status).catch(() => 0);
      else if (/(^|\\.)gfp\\.works$/.test(u.host)) out.links[u.href] = -1;
    }
    out.assets = {};
    for (const el of document.querySelectorAll('link[href], script[src]')) { const u = el.getAttribute('href') ?? el.getAttribute('src'); out.assets[u] = await fetch(u).then(r => r.status).catch(() => 0); }
    out.themed = getComputedStyle(document.body).backgroundColor;
    out.text = document.querySelector('.container').innerText;
  }
  post(out);
})();`;
const swift = join(directory, 'check.swift');
writeFileSync(swift, `
import Cocoa
import WebKit
class Receiver: NSObject, WKScriptMessageHandler {
 var view: WKWebView!
 func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
  print(message.body)
  if CommandLine.arguments[3].isEmpty { NSApplication.shared.terminate(nil); return }
  view.takeSnapshot(with:nil) { image, _ in
   if let tiff=image?.tiffRepresentation, let rep=NSBitmapImageRep(data:tiff), let png=rep.representation(using:.png,properties:[:]) { try? png.write(to:URL(fileURLWithPath:CommandLine.arguments[3])) }
   NSApplication.shared.terminate(nil)
  }
 }
}
let app=NSApplication.shared
let receiver=Receiver()
let config=WKWebViewConfiguration()
config.userContentController.add(receiver,name:"result")
config.userContentController.addUserScript(WKUserScript(source: try String(contentsOfFile:CommandLine.arguments[2],encoding:.utf8), injectionTime:.atDocumentEnd, forMainFrameOnly:true))
let size=CommandLine.arguments[4].split(separator:"x").map{CGFloat(Double($0)!)}
let view=WKWebView(frame:NSRect(x:0,y:0,width:size[0],height:size[1]),configuration:config)
receiver.view=view
let window=NSWindow(contentRect:view.frame,styleMask:[.titled],backing:.buffered,defer:false)
window.contentView=view
window.orderFrontRegardless()
view.load(URLRequest(url:URL(string:CommandLine.arguments[1])!, cachePolicy:.reloadIgnoringLocalAndRemoteCacheData))
DispatchQueue.main.asyncAfter(deadline:.now()+40) { print("{\\"timeout\\":true}"); app.terminate(nil) }
app.run()
`);
const probeFile = join(directory, 'probe.js');
writeFileSync(probeFile, probe);

// 非同期で待つ（同期の spawn は event loop を止め、この script 自身が配る public/ に応答できなくなる）
function open(path, size, name) {
  const shot = snapshotDir ? join(snapshotDir, `${name}-${size}.png`) : '';
  return new Promise((done, fail) => {
    const child = spawn('swift', [swift, base + path, probeFile, shot, size]);
    let stdout = '', stderr = '';
    child.stdout.on('data', d => { stdout += d; });
    child.stderr.on('data', d => { stderr += d; });
    const timer = setTimeout(() => child.kill(), 90000);
    child.on('close', () => {
      clearTimeout(timer);
      const line = stdout.split('\n').find(l => l.startsWith('{'));
      if (!line) fail(new Error(`結果が返らない: ${path} ${size}\n${stderr.slice(0, 800)}`));
      else done(JSON.parse(line));
    });
  });
}

const failures = [];
const expect = (ok, message) => { if (!ok) failures.push(message); };
const report = { base, pages: [] };
try {
  for (const size of sizes) {
    const top = await open('/', size, 'top');
    report.pages.push({ size, ...top, text: undefined });
    expect(!top.timeout, `トップ ${size}: 検査が時間切れ`);
    expect(top.model === '/models/residence14.glb', `トップ ${size}: モデルの場所が ${top.model}`);
    expect(top.modelStatus === 200, `トップ ${size}: モデルの応答が ${top.modelStatus}`);
    expect(top.hintVisible, `トップ ${size}: 読み込み失敗の扱い（hint が消えている）`);
    expect(top.drawn > 0.003, `トップ ${size}: 3D モデルが描かれていない（描かれた画素の割合 ${top.drawn}）`);
    // 線画であること。面を塗ると画面の大半が埋まり、上に載る文字が読めなくなる（塗りのときは 0.5 を超えていた）
    expect(top.drawn < 0.2, `トップ ${size}: 3D モデルの面が塗られている（描かれた画素の割合 ${top.drawn}）`);
    expect(top.drawnZoomedOut > 0.001, `トップ ${size}: 引くと 3D モデルの線が見えなくなる（見える画素の割合 ${top.drawnZoomedOut}）`);
    expect((top.errors ?? []).length === 0, `トップ ${size}: script error ${JSON.stringify(top.errors)}`);
    expect(!(top.hosts ?? []).some(h => /gfp\.works$/.test(h) && h !== new URL(base).host), `トップ ${size}: 別の gfp.works の host を読んでいる ${top.hosts}`);
    report.topText ??= top.text;
  }
  const docs = await open('/docs/', '1280x900', 'docs');
  report.pages.push({ size: '1280x900', ...docs, text: undefined });
  report.docsText = docs.text;
  expect(!docs.timeout, '使い方: 検査が時間切れ');
  for (const [href, status] of Object.entries(docs.links ?? {})) expect(status === 200, `使い方: リンク ${href} が ${status}`);
  for (const [href, status] of Object.entries(docs.assets ?? {})) expect(status === 200, `使い方: ${href} が ${status}`);
  expect((docs.errors ?? []).length === 0, `使い方: script error ${JSON.stringify(docs.errors)}`);
} finally {
  rmSync(directory, { recursive: true, force: true });
  server?.close();
}
report.ok = failures.length === 0;
report.failures = failures;
console.log(JSON.stringify(report, null, 1));
if (!report.ok) process.exit(1);
