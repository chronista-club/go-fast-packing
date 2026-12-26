// mem_1CiNxa9J1oYXu6ZtziQfTb, mem_1CiQUw2y6UMfNL7BfuaQrR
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
  expect(model).toBe("/models/residence14.glb");
  const bytes = readFileSync(join(pub, model!));
  expect(bytes.subarray(0, 4).toString("latin1")).toBe("glTF");
  expect(bytes.length).toBeGreaterThan(1000);
});

const edgeRoutedToApp = ["api", "invite", "viewer", "auth", "app", "callback"];

test("他のコンテナが配る場所や、止めたサービスを参照しない", () => {
  const hits: string[] = [];
  const forbidden = [
    /\/\/(?:[\w-]+\.)*gfp\.works/,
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
  expect(existsSync(join(root, "../../Dockerfile.portal"))).toBe(false);
  const lines = readFileSync(join(root, "Dockerfile"), "utf8").split(/\r?\n/).filter(l => l.trim() && !l.trim().startsWith("#"));
  const instructions = lines.filter(l => /^[A-Z]+\s/.test(l)).map(l => l.split(/\s+/)[0]);
  expect(instructions.filter(i => i === "FROM")).toHaveLength(1);
  expect(instructions.filter(i => i === "RUN" || i === "ADD")).toEqual([]);
  expect(instructions.filter(i => i === "HEALTHCHECK")).toEqual([]);
  const copies = lines.filter(l => /^COPY\s/.test(l));
  expect(copies).toEqual(["COPY public /srv", "COPY Caddyfile /etc/caddy/Caddyfile"]);
});

test("tokens.css は bun.lock の版の creo-ui と同じ内容である", () => {
  const dist = join(root, "node_modules/@chronista-club/creo-ui/dist/tokens.css");
  expect(existsSync(dist), "先に apps/portal で `bun install --frozen-lockfile` を実行する").toBe(true);
  const normLf = (s: string) => s.replace(/\r\n/g, "\n");
  expect(normLf(readFileSync(join(pub, "assets/tokens.css"), "utf8")) === normLf(readFileSync(dist, "utf8"))).toBe(true);
});

function isWebpBinary(bytes: Buffer): boolean {
  return bytes.length > 16
    && bytes.subarray(0, 4).toString("latin1") === "RIFF"
    && bytes.subarray(8, 12).toString("latin1") === "WEBP";
}

test("山岳写真背景はすべて public/backgrounds/ に実在する WebP 実体であり、撮影者クレジットと権利注記がある", () => {
  const referenced = new Set<string>();
  for (const page of pages) {
    const html = readFileSync(page, "utf8");
    expect(html).toContain("Photo: noraneko (Takanori Sato)");
    for (const m of html.matchAll(/\/backgrounds\/([\w.-]+\.webp)/g)) referenced.add(m[1]);
    for (const m of html.matchAll(/['"](mountain-[\w.-]+\.webp)['"]/g)) referenced.add(m[1]);
  }
  expect(referenced.size).toBeGreaterThanOrEqual(10);
  for (const name of referenced) {
    const p = join(pub, "backgrounds", name);
    expect(existsSync(p), `missing background: ${name}`).toBe(true);
    expect(isWebpBinary(readFileSync(p)), `invalid webp: ${name}`).toBe(true);
  }
  const noticePath = join(root, "NOTICE.md");
  expect(existsSync(noticePath)).toBe(true);
  const notice = readFileSync(noticePath, "utf8");
  expect(notice).toContain("noraneko (Takanori Sato)");
  expect(notice).toContain("Apache-2.0");
});

test("使い方ページは日付・版を含まない固定スロット画面 /assets/screens/workspace.webp を参照する", () => {
  const docs = readFileSync(join(pub, "docs/index.html"), "utf8");
  expect(docs).toContain('src="/assets/screens/workspace.webp"');
  const screenPath = join(pub, "assets/screens/workspace.webp");
  expect(existsSync(screenPath)).toBe(true);
  expect(isWebpBinary(readFileSync(screenPath))).toBe(true);
});

test("トップと使い方ページは 5 つの道具・3 系統 Agent・GitHub Releases ダウンロード導線を揃えて案内する", () => {
  for (const relPath of ["index.html", "docs/index.html"]) {
    const html = readFileSync(join(pub, relPath), "utf8");
    for (const tool of ["資料を整える", "形をつくる", "数量を拾う", "見積もる", "法令を照らす"]) {
      expect(html, `${relPath} missing tool ${tool}`).toContain(tool);
    }
    for (const agent of ["Gemini", "Claude", "Codex"]) {
      expect(html, `${relPath} missing agent ${agent}`).toContain(agent);
    }
    expect(html, `${relPath} missing releases link`).toContain("https://github.com/chronista-club/go-fast-packing/releases");
  }
});

test("resolveLatestInstallers は OS 別に先行リリースがあっても各 OS の最新 .dmg / .exe 直リンクと版タグを返す", async () => {
  const modPath = join(pub, "assets/releases.js");
  expect(existsSync(modPath)).toBe(true);
  const { resolveLatestInstallers } = await import(modPath);
  const sample = [
    {
      tag_name: "v0.6.1",
      draft: false,
      prerelease: false,
      assets: [
        {
          name: "GFP-0.6.1-x86_64-pc-windows-msvc.exe.sha256",
          browser_download_url: "https://github.com/chronista-club/go-fast-packing/releases/download/v0.6.1/GFP-0.6.1-x86_64-pc-windows-msvc.exe.sha256",
        },
        {
          name: "GFP-0.6.1-x86_64-pc-windows-msvc.exe",
          browser_download_url: "https://github.com/chronista-club/go-fast-packing/releases/download/v0.6.1/GFP-0.6.1-x86_64-pc-windows-msvc.exe",
        },
        {
          name: "GFP-0.6.1-x86_64-pc-windows-msvc.json",
          browser_download_url: "https://github.com/chronista-club/go-fast-packing/releases/download/v0.6.1/GFP-0.6.1-x86_64-pc-windows-msvc.json",
        },
      ],
    },
    {
      tag_name: "v0.6.0",
      draft: false,
      prerelease: false,
      assets: [
        {
          name: "GFP-0.6.0-aarch64-apple-darwin.dmg",
          browser_download_url: "https://github.com/chronista-club/go-fast-packing/releases/download/v0.6.0/GFP-0.6.0-aarch64-apple-darwin.dmg",
        },
        {
          name: "GFP-0.6.0-aarch64-apple-darwin.dmg.sha256",
          browser_download_url: "https://github.com/chronista-club/go-fast-packing/releases/download/v0.6.0/GFP-0.6.0-aarch64-apple-darwin.dmg.sha256",
        },
        {
          name: "GFP-0.6.0-x86_64-pc-windows-msvc.exe",
          browser_download_url: "https://github.com/chronista-club/go-fast-packing/releases/download/v0.6.0/GFP-0.6.0-x86_64-pc-windows-msvc.exe",
        },
      ],
    },
  ];
  expect(resolveLatestInstallers(sample)).toEqual({
    mac: {
      tag: "v0.6.0",
      name: "GFP-0.6.0-aarch64-apple-darwin.dmg",
      url: "https://github.com/chronista-club/go-fast-packing/releases/download/v0.6.0/GFP-0.6.0-aarch64-apple-darwin.dmg",
    },
    win: {
      tag: "v0.6.1",
      name: "GFP-0.6.1-x86_64-pc-windows-msvc.exe",
      url: "https://github.com/chronista-club/go-fast-packing/releases/download/v0.6.1/GFP-0.6.1-x86_64-pc-windows-msvc.exe",
    },
  });
});

test("resolveLatestInstallers は draft・prerelease・公式リポ外 URL・不正入力を除外する", async () => {
  const modPath = join(pub, "assets/releases.js");
  expect(existsSync(modPath)).toBe(true);
  const { resolveLatestInstallers } = await import(modPath);
  const untrusted = [
    {
      tag_name: "v0.7.0",
      draft: true,
      prerelease: false,
      assets: [{
        name: "GFP-0.7.0-aarch64-apple-darwin.dmg",
        browser_download_url: "https://github.com/chronista-club/go-fast-packing/releases/download/v0.7.0/GFP-0.7.0-aarch64-apple-darwin.dmg",
      }],
    },
    {
      tag_name: "v0.7.0-rc.1",
      draft: false,
      prerelease: true,
      assets: [{
        name: "GFP-0.7.0-rc.1-x86_64-pc-windows-msvc.exe",
        browser_download_url: "https://github.com/chronista-club/go-fast-packing/releases/download/v0.7.0-rc.1/GFP-0.7.0-rc.1-x86_64-pc-windows-msvc.exe",
      }],
    },
    {
      tag_name: "v0.6.2",
      draft: false,
      prerelease: false,
      assets: [{
        name: "GFP-0.6.2-aarch64-apple-darwin.dmg",
        browser_download_url: "https://evil.example.com/chronista-club/go-fast-packing/releases/download/v0.6.2/GFP-0.6.2-aarch64-apple-darwin.dmg",
      }],
    },
  ];
  expect(resolveLatestInstallers(untrusted)).toEqual({ mac: null, win: null });
  expect(resolveLatestInstallers(null)).toEqual({ mac: null, win: null });
  expect(resolveLatestInstallers({ message: "API rate limit exceeded" })).toEqual({ mac: null, win: null });
});

test("トップと使い方ページは /assets/releases.js と macOS / Windows それぞれの直ダウンロード導線を持つ", () => {
  for (const relPath of ["index.html", "docs/index.html"]) {
    const html = readFileSync(join(pub, relPath), "utf8");
    expect(html, `${relPath} missing /assets/releases.js`).toContain("/assets/releases.js");
    expect(html, `${relPath} missing mac dl slot`).toContain('data-gfp-dl="mac"');
    expect(html, `${relPath} missing win dl slot`).toContain('data-gfp-dl="win"');
  }
});
