(function () {
  try {
    var saved = localStorage.getItem('gfp-theme');
    if (saved) {
      document.documentElement.dataset.theme = saved;
      if (/-light$/.test(saved)) document.documentElement.style.colorScheme = 'light';
      else if (/-dark$/.test(saved)) document.documentElement.style.colorScheme = 'dark';
    }
  } catch (e) {}
})();
