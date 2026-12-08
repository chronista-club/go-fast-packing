import { context, build } from "esbuild";
import { solidPlugin } from "./solid-plugin.mjs";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dirname, "..");
const WATCH = process.argv.includes("--watch");

mkdirSync(resolve(ROOT, "dist"), { recursive: true });

const tokensCss = readFileSync(
    resolve(ROOT, "node_modules/@chronista-club/creo-ui/dist/tokens.css"),
    "utf8",
);
const componentsCss = readFileSync(
    resolve(ROOT, "node_modules/@chronista-club/creo-ui/dist/components.css"),
    "utf8",
);
const shellsCss = readFileSync(
    resolve(ROOT, "node_modules/@chronista-club/creo-ui/dist/shells/index.css"),
    "utf8",
);

const appCss = readFileSync(resolve(ROOT, "src/index.css"), "utf8");

function emitHtml(jsCode) {
    // CSP を一旦外す: with_html の HTML は data: 起点で load されるため、
    // 'self' を含む CSP では inline script / inline style 双方が rejected されて
    // Solid render が動かない。Phase D 以降で nonce ベース CSP に再導入する。
    const html = `<!DOCTYPE html>
<html lang="ja" data-theme="oldschool-dark">
<head>
  <meta charset="utf-8">
  <title>GFP</title>
  <style>${tokensCss}</style>
  <style>${componentsCss}</style>
  <style>${shellsCss}</style>
  <style>${appCss}</style>
</head>
<body>
  <div id="root"></div>
  <script>${jsCode}</script>
</body>
</html>
`;
    writeFileSync(resolve(ROOT, "dist/index.html"), html);
    console.log(
        `[gfp-web-bundle] dist/index.html written (html ${html.length} bytes, js ${jsCode.length} bytes)`,
    );
}

const esbuildOptions = {
    entryPoints: [resolve(ROOT, "src/main.tsx")],
    bundle: true,
    format: "iife",
    platform: "browser",
    target: ["es2022"],
    jsx: "preserve",
    loader: { ".svg": "text" },
    write: false,
    // 共有 package（@chronista-club/agent-chat）は file: 依存でファイル単位の symlink。
    // 置かれた場所（node_modules）から solid-js を解決し、Solid を 1 つに保つ。
    preserveSymlinks: true,
    plugins: [solidPlugin()],
    sourcemap: WATCH ? "inline" : false,
    minify: !WATCH,
    logLevel: "info",
};

if (WATCH) {
    const ctx = await context({
        ...esbuildOptions,
        plugins: [
            ...esbuildOptions.plugins,
            {
                name: "emit-html",
                setup(build) {
                    build.onEnd((result) => {
                        if (!result.outputFiles?.length) return;
                        emitHtml(result.outputFiles[0].text);
                    });
                },
            },
        ],
    });
    await ctx.watch();
    console.log("[gfp-web-bundle] watching for changes…");
} else {
    const result = await build(esbuildOptions);
    if (!result.outputFiles?.length) {
        throw new Error("esbuild produced no output");
    }
    emitHtml(result.outputFiles[0].text);
}
