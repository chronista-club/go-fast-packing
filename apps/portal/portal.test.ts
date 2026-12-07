// 公開サイト（gfp.works）は、このディレクトリだけで成り立つ。
// 2026-11-11 に gfp-api / gfp-web を止めたとき、トップの 3D モデルと使い方のリンクが gfp-web の /viewer/* を
// 指していて 502 になった。同じ形の依存と、止めた提供形態の案内が戻らないように固定する。
import { expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const root = import.meta.dir;
const pub = join(root, "public");

function walk(dir: string): string[] {
  return readdirSync(dir).flatMap(name => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}
const files = walk(pub);
const pages = files.filter(f => f.endsWith(".html"));
const sources = files.filter(f => /\.(html|js|css)$/.test(f) && !f.endsWith("tokens.css"));
const rel = (f: string) => relative(pub, f);

/** HTML と、その中の script が読みに行くサイト内の絶対パス（`/…`）。外部 URL・mailto・ページ内リンクは対象外。 */
function localRefs(html: string): string[] {
  const attrs = [...html.matchAll(/\b(?:href|src)="(\/[^"#?]*)/g)].map(m => m[1]);
  const loads = [...html.matchAll(/\b(?:load|fetch|import)\(\s*['"](\/[^'"#?]*)/g)].map(m => m[1]);
  return [...attrs, ...loads];
}

test("ページが参照するサイト内のパスは、すべて public/ の中にある", () => {
  expect(pages.map(rel).sort()).toContain("index.html");
  const missing: string[] = [];
  for (const page of pages) {
    for (const ref of localRefs(readFileSync(page, "utf8"))) {
      const target = join(pub, ref);
      const ok = existsSync(target) && (statSync(target).isFile() || existsSync(join(target, "index.html")));
      if (!ok) missing.push(`${rel(page)} → ${ref}`);
    }
  }
  expect(missing).toEqual([]);
});

test("トップの 3D モデルは public/ にあり、glTF バイナリの実体である（LFS のポインタではない）", () => {
  const top = readFileSync(join(pub, "index.html"), "utf8");
  const model = top.match(/\.load\(\s*['"]([^'"]+\.glb)['"]/)?.[1];
  // この path は 外形監視も見ている（200 でなければ警報）。変えるときは先に配信設定と合わせる
  expect(model).toBe("/models/residence14.glb");
  const bytes = readFileSync(join(pub, model!));
  expect(bytes.subarray(0, 4).toString("latin1")).toBe("glTF");
  expect(bytes.length).toBeGreaterThan(1000);
});

// edge（リバースプロキシの Caddy）は gfp.works のこれらのパスを Portal ではなくアプリ側のコンテナへ回す。
// public/ に同じ名前を置いても届かず、ページから参照すれば、アプリ側を止めたときに欠ける。
const edgeRoutedToApp = ["api", "invite", "viewer", "auth", "app", "callback"];

test("他のコンテナが配る場所や、止めたサービスを参照しない", () => {
  const hits: string[] = [];
  const forbidden = [
    // gfp.works を host 付きで書かない（自分自身も含め、サイト内は `/` から始まるパスだけで足りる）
    /\/\/(?:[\w-]+\.)*gfp\.works/,
    // edge がアプリ側へ回すパス。引用符の種類や `=`・空白の後でも拾う
    /(?:^|["'`(\s=])\/(?:api|invite|viewer|auth|app)\//m,
    /(?:^|["'`(\s=])\/callback/m,
  ];
  for (const file of sources) {
    const text = readFileSync(file, "utf8");
    for (const pattern of forbidden) {
      const m = text.match(pattern);
      if (m) hits.push(`${rel(file)}: ${m[0].trim()}`);
    }
  }
  expect(hits).toEqual([]);
  // public/ の直下に、edge がアプリ側へ回す名前を置かない（置いても Portal からは配られない）
  const top = readdirSync(pub);
  expect(top.filter(name => edgeRoutedToApp.some(r => name === r || name.startsWith("callback")))).toEqual([]);
});

test("止めた提供形態（招待・Web ログイン・課金）を案内しない", () => {
  const hits: string[] = [];
  for (const page of pages) {
    const body = readFileSync(page, "utf8").replace(/<!--[\s\S]*?-->/g, "").replace(/<(script|style)[\s\S]*?<\/\1>/g, "");
    const text = body.replace(/<[^>]+>/g, " ");
    for (const word of ["招待", "Stripe", "課金", "料金", "API キー"]) {
      if (text.includes(word)) hits.push(`${rel(page)}: ${word}`);
    }
  }
  expect(hits).toEqual([]);
});

test("image は apps/portal だけを context にして組み、build で何も取りに行かない", () => {
  // Dockerfile は apps/portal の中に置く（context の外は COPY できない = アプリ側のファイルに依存できない）。
  expect(existsSync(join(root, "../../Dockerfile.portal"))).toBe(false);
  const lines = readFileSync(join(root, "Dockerfile"), "utf8").split("\n").filter(l => l.trim() && !l.trim().startsWith("#"));
  const instructions = lines.filter(l => /^[A-Z]+\s/.test(l)).map(l => l.split(/\s+/)[0]);
  expect(instructions.filter(i => i === "FROM")).toHaveLength(1);
  expect(instructions.filter(i => i === "RUN" || i === "ADD")).toEqual([]);
  // podman の既定（OCI 形式）の build は HEALTHCHECK を捨てる。効かない定義を置かない（死活は 外形監視）。
  expect(instructions.filter(i => i === "HEALTHCHECK")).toEqual([]);
  const copies = lines.filter(l => /^COPY\s/.test(l));
  expect(copies).toEqual(["COPY public /srv", "COPY Caddyfile /etc/caddy/Caddyfile"]);
});

test("tokens.css は bun.lock の版の creo-ui と同じ内容である", () => {
  // image の build では何も取りに行かない（Dockerfile）。代わりに、置いてある写しのずれをここで止める。
  const dist = join(root, "node_modules/@chronista-club/creo-ui/dist/tokens.css");
  expect(existsSync(dist), "先に apps/portal で `bun install --frozen-lockfile` を実行する").toBe(true);
  expect(readFileSync(join(pub, "assets/tokens.css"), "utf8") === readFileSync(dist, "utf8")).toBe(true);
});
