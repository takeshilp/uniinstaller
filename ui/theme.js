// Classic script in <head>. Set the palette before CSS can paint, even if app.js is still loading.
const themePreference = (() => {
  const key = 'uni-theme', choices = ['light', 'dark', 'glass'];
  const root = document.documentElement;
  function set(theme) {
    if (!choices.includes(theme)) return false;
    root.dataset.theme = theme;
    try { localStorage.setItem(key, theme); } catch { /* the choice lasts until the window closes */ }
    return true;
  }
  let saved;
  try { saved = localStorage.getItem(key); } catch { /* start with the Windows theme */ }
  if (choices.includes(saved)) root.dataset.theme = saved;
  else set(matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light');
  return { get: () => root.dataset.theme, set };
})();
