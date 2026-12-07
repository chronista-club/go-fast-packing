/*
 * GFP 共通 theme switcher runtime
 *
 * @chronista-club/creo-ui@0.25.0 tokens.css の [data-theme="{id}"] 切替を制御する。
 * localStorage で永続化、FOUC 回避は <head> で theme-init.js を同期読み込み推奨。
 *
 * API: window.__gfpTheme
 *   current(): string  — 現在の theme id
 *   set(id): void       — theme 切替 + 永続化 + event 発火
 *   subscribe(cb): ()   — unsubscribe 関数を返す
 *   list: Theme[]       — 8 テーマ (primary / experimental)
 *   mount(el): void     — el の中に UI (primary 2 択 + experimental 6 展開) を注入
 *
 * event: 'gfp-theme-change' を window に dispatch (detail: { id })
 */
(function () {
  var LS_KEY = 'gfp-theme';
  var THEMES = [
    { id: 'mint-dark',       label: 'Mint Dark',       group: 'primary',      mode: 'dark',  icon: '🌙' },
    { id: 'mint-light',      label: 'Mint Light',      group: 'primary',      mode: 'light', icon: '☀️' },
    { id: 'contrast-dark',   label: 'Contrast Dark',   group: 'experimental', mode: 'dark'  },
    { id: 'contrast-light',  label: 'Contrast Light',  group: 'experimental', mode: 'light' },
    { id: 'oldschool-dark',  label: 'Oldschool Dark',  group: 'experimental', mode: 'dark'  },
    { id: 'oldschool-light', label: 'Oldschool Light', group: 'experimental', mode: 'light' },
    { id: 'sora-dark',       label: 'Sora Dark',       group: 'experimental', mode: 'dark'  },
    { id: 'sora-light',      label: 'Sora Light',      group: 'experimental', mode: 'light' },
  ];
  var listeners = new Set();

  function current() {
    return document.documentElement.dataset.theme || 'mint-dark';
  }
  function themeOf(id) {
    for (var i = 0; i < THEMES.length; i++) if (THEMES[i].id === id) return THEMES[i];
    return null;
  }
  function set(id) {
    var t = themeOf(id);
    if (!t) return;
    document.documentElement.dataset.theme = id;
    document.documentElement.style.colorScheme = t.mode;
    try { localStorage.setItem(LS_KEY, id); } catch (e) {}
    listeners.forEach(function (cb) { try { cb(id); } catch (e) {} });
    window.dispatchEvent(new CustomEvent('gfp-theme-change', { detail: { id: id } }));
  }
  function subscribe(cb) {
    listeners.add(cb);
    return function () { listeners.delete(cb); };
  }

  // ─────────────── style (idempotent inject) ───────────────
  var STYLE_ID = 'gfp-theme-switcher-style';
  function injectStyleOnce() {
    if (document.getElementById(STYLE_ID)) return;
    var s = document.createElement('style');
    s.id = STYLE_ID;
    s.textContent = [
      '.gfp-theme-switcher{display:inline-flex;align-items:center;gap:4px;padding:4px;',
      'border-radius:999px;background:color-mix(in oklch,var(--color-surface-surface) 85%,transparent);',
      'border:1px solid var(--color-surface-border-subtle);font-family:inherit;font-size:12px;line-height:1;}',
      '.gfp-theme-switcher button{all:unset;cursor:pointer;display:inline-flex;align-items:center;justify-content:center;',
      'padding:6px 10px;border-radius:999px;color:var(--color-text-secondary);transition:background 120ms,color 120ms;}',
      '.gfp-theme-switcher button:hover{background:var(--color-surface-bg-emphasis);color:var(--color-text-primary);}',
      '.gfp-theme-switcher button[aria-pressed="true"]{background:var(--color-brand-primary-subtle);color:var(--color-brand-primary);}',
      '.gfp-theme-switcher button.expand{font-size:16px;opacity:0.65;}',
      '.gfp-theme-switcher .lab{position:absolute;margin-top:8px;padding:8px;border-radius:12px;',
      'background:var(--color-surface-surface);border:1px solid var(--color-surface-border);',
      'box-shadow:var(--shadow-m);display:grid;grid-template-columns:1fr 1fr;gap:4px;min-width:220px;z-index:1000;}',
      '.gfp-theme-switcher .lab[hidden]{display:none;}',
      '.gfp-theme-switcher .lab .lab-head{grid-column:1/-1;font-size:10px;text-transform:uppercase;',
      'letter-spacing:0.08em;color:var(--color-text-tertiary);padding:4px 6px 2px;}',
      '.gfp-theme-switcher .lab button{justify-content:flex-start;font-size:11px;padding:6px 10px;}',
      '.gfp-theme-switcher .lab .badge{margin-left:auto;font-size:9px;letter-spacing:0.05em;opacity:0.7;}',
      '.gfp-theme-switcher .wrap{position:relative;}',
    ].join('');
    document.head.appendChild(s);
  }

  function mount(el) {
    if (!el) return;
    injectStyleOnce();
    el.classList.add('gfp-theme-switcher');
    el.setAttribute('role', 'group');
    el.setAttribute('aria-label', 'Theme');
    el.innerHTML = '';

    var primary = THEMES.filter(function (t) { return t.group === 'primary'; });
    var labThemes = THEMES.filter(function (t) { return t.group === 'experimental'; });

    primary.forEach(function (t) {
      var b = document.createElement('button');
      b.type = 'button';
      b.textContent = t.icon || t.label.charAt(0);
      b.title = t.label;
      b.dataset.themeId = t.id;
      b.setAttribute('aria-label', t.label);
      b.addEventListener('click', function () { set(t.id); });
      el.appendChild(b);
    });

    // experimental expand
    var wrap = document.createElement('span');
    wrap.className = 'wrap';
    var exp = document.createElement('button');
    exp.type = 'button';
    exp.className = 'expand';
    exp.textContent = '⋯';
    exp.title = 'Experimental themes';
    exp.setAttribute('aria-label', 'Experimental themes');
    exp.setAttribute('aria-expanded', 'false');
    var lab = document.createElement('div');
    lab.className = 'lab';
    lab.hidden = true;
    var head = document.createElement('div');
    head.className = 'lab-head';
    head.textContent = 'Experimental · お道楽';
    lab.appendChild(head);
    labThemes.forEach(function (t) {
      var b = document.createElement('button');
      b.type = 'button';
      b.title = t.label;
      b.dataset.themeId = t.id;
      b.innerHTML = '<span>' + t.label + '</span><span class="badge">' + t.mode + '</span>';
      b.addEventListener('click', function () { set(t.id); });
      lab.appendChild(b);
    });
    exp.addEventListener('click', function () {
      var open = !lab.hidden ? false : true;
      lab.hidden = !open;
      exp.setAttribute('aria-expanded', String(open));
    });
    document.addEventListener('click', function (e) {
      if (!wrap.contains(e.target)) {
        lab.hidden = true;
        exp.setAttribute('aria-expanded', 'false');
      }
    });
    wrap.appendChild(exp);
    wrap.appendChild(lab);
    el.appendChild(wrap);

    function reflect(id) {
      el.querySelectorAll('button[data-theme-id]').forEach(function (b) {
        b.setAttribute('aria-pressed', b.dataset.themeId === id ? 'true' : 'false');
      });
    }
    reflect(current());
    subscribe(reflect);
  }

  window.__gfpTheme = { current: current, set: set, subscribe: subscribe, list: THEMES, mount: mount };
})();
