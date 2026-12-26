// GFP Portal — GitHub Releases 最新インストーラ直リンク解決 (Pure Core / Imperative Shell)
// mem_1CiQUw2y6UMfNL7BfuaQrR
//
// ファイル名に版番号 (例: GFP-0.6.1-x86_64-pc-windows-msvc.exe) を保ったまま、
// Portal 上の macOS (.dmg) / Windows (.exe) ボタンを最新バイナリの直リンクへ解決する。
// API 不達・レート制限・JS 無効時は HTML 既定の releases/latest ページへそのままフォールバックする。

export const ALLOWED_DOWNLOAD_PREFIX =
  "https://github.com/chronista-club/go-fast-packing/releases/download/";
export const RELEASES_API_URL =
  "https://api.github.com/repos/chronista-club/go-fast-packing/releases?per_page=10";

const CACHE_KEY = "gfp_portal_installers_v1";
const CACHE_TTL_MS = 15 * 60 * 1000;

/**
 * GitHub Releases API 応答配列から、macOS (.dmg) と Windows (.exe) それぞれの
 * 最新安定版アセットを純関数で抽出する。
 * 片方の OS だけパッチ版が先行している場合も、各 OS の最新バイナリを独立に解決する。
 */
export function resolveLatestInstallers(releases) {
  if (!Array.isArray(releases)) return { mac: null, win: null };

  let mac = null;
  let win = null;

  for (const rel of releases) {
    if (!rel || typeof rel !== "object") continue;
    if (rel.draft === true || rel.prerelease === true) continue;

    const tag = typeof rel.tag_name === "string" ? rel.tag_name.trim() : "";
    if (!tag || !Array.isArray(rel.assets)) continue;

    for (const asset of rel.assets) {
      if (!asset || typeof asset !== "object") continue;
      const name = typeof asset.name === "string" ? asset.name.trim() : "";
      const url = typeof asset.browser_download_url === "string" ? asset.browser_download_url.trim() : "";
      if (!name || !url.startsWith(ALLOWED_DOWNLOAD_PREFIX)) continue;

      if (!mac && /\.dmg$/i.test(name)) {
        mac = { tag, name, url };
      } else if (!win && /\.exe$/i.test(name)) {
        win = { tag, name, url };
      }

      if (mac && win) return { mac, win };
    }
  }

  return { mac, win };
}

/**
 * 利用環境の User-Agent / platform から優先ハイライトする OS ("mac" | "win") を判定する。
 */
export function detectPreferredOs(userAgent = "", platform = "") {
  if (/Win/i.test(platform) || /Windows/i.test(userAgent)) return "win";
  if ((/Mac/i.test(platform) || /Macintosh|Mac OS X/i.test(userAgent)) && !/iPhone|iPad|Android/i.test(userAgent)) {
    return "mac";
  }
  return null;
}

function readCachedInstallers() {
  try {
    const raw = sessionStorage.getItem(CACHE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed.savedAt !== "number") return null;
    if (Date.now() - parsed.savedAt > CACHE_TTL_MS) return null;
    const data = parsed.data;
    if (!data || typeof data !== "object") return null;
    const validEntry = (e) =>
      e === null ||
      (typeof e === "object" &&
        typeof e.url === "string" &&
        e.url.startsWith(ALLOWED_DOWNLOAD_PREFIX) &&
        typeof e.name === "string" &&
        typeof e.tag === "string");
    if (!validEntry(data.mac) || !validEntry(data.win)) return null;
    return { mac: data.mac, win: data.win };
  } catch {
    return null;
  }
}

function writeCachedInstallers(data) {
  try {
    sessionStorage.setItem(CACHE_KEY, JSON.stringify({ savedAt: Date.now(), data }));
  } catch {
    // プライベートブラウズ等で storage が使えない場合は無視する
  }
}

function applyPreferredOsHighlight(root) {
  const preferred = detectPreferredOs(
    typeof navigator !== "undefined" ? navigator.userAgent : "",
    typeof navigator !== "undefined" ? navigator.platform : "",
  );
  if (!preferred) return;

  for (const group of [root.querySelectorAll(".dl-cta[data-gfp-dl]"), root.querySelectorAll(".dl-btn[data-gfp-dl]")]) {
    if (group.length < 2) continue;
    for (const el of group) {
      el.classList.toggle("is-preferred", el.getAttribute("data-gfp-dl") === preferred);
    }
  }
}

function applyResolvedLinks(root, resolved) {
  if (!resolved) return;
  for (const osKey of ["mac", "win"]) {
    const item = resolved[osKey];
    if (!item) continue;
    for (const link of root.querySelectorAll(`a[data-gfp-dl="${osKey}"]`)) {
      link.setAttribute("href", item.url);
      // 直バイナリ URL の場合は新規空タブのフラッシュを避けるため target を外す
      link.removeAttribute("target");
      link.setAttribute("title", `${item.name} (${item.tag})`);
      link.dataset.resolvedTag = item.tag;
      const verEl = link.querySelector("[data-gfp-ver]");
      if (verEl) verEl.textContent = item.tag;
      const fileEl = link.querySelector("[data-gfp-filename]");
      if (fileEl) fileEl.textContent = item.name;
    }
  }
}

export async function hydrateReleaseDownloads(root = document) {
  applyPreferredOsHighlight(root);

  const cached = readCachedInstallers();
  if (cached && (cached.mac || cached.win)) {
    applyResolvedLinks(root, cached);
    return cached;
  }

  try {
    const controller = typeof AbortController !== "undefined" ? new AbortController() : null;
    const timer = controller ? setTimeout(() => controller.abort(), 5000) : null;
    let res;
    try {
      res = await fetch(RELEASES_API_URL, {
        headers: { Accept: "application/vnd.github+json" },
        signal: controller ? controller.signal : undefined,
      });
    } finally {
      if (timer) clearTimeout(timer);
    }
    if (!res || !res.ok) return null;
    const json = await res.json();
    const resolved = resolveLatestInstallers(json);
    if (resolved.mac || resolved.win) {
      writeCachedInstallers(resolved);
      applyResolvedLinks(root, resolved);
    }
    return resolved;
  } catch {
    // ネットワーク遮断・タイムアウト時は HTML 既定の releases/latest リンクを維持する
    return null;
  }
}

if (typeof document !== "undefined") {
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", () => {
      void hydrateReleaseDownloads(document);
    });
  } else {
    void hydrateReleaseDownloads(document);
  }
}
