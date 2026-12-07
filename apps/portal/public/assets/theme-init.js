/*
 * FOUC 回避用の初期化スクリプト。<head> 内で inline 読み込みする。
 * localStorage を読んで data-theme attribute を同期的に設定する。
 * <html data-theme="..."> の既定値を surface ごとに設定しておけば、
 * localStorage 未設定時はその既定が使われる (mint-dark / mint-light の選択)。
 */
(function () {
  try {
    var saved = localStorage.getItem('gfp-theme');
    if (saved) {
      document.documentElement.dataset.theme = saved;
      // mode hint (dark/light) を style.colorScheme にも反映
      if (/-light$/.test(saved)) document.documentElement.style.colorScheme = 'light';
      else if (/-dark$/.test(saved)) document.documentElement.style.colorScheme = 'dark';
    }
  } catch (e) {}
})();
