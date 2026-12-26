// Appended to the offline page in place of init. Run in real time, never with the screenshot harness's virtual clock.
window.addEventListener('load', async () => {
  const reverse = new URL(location.href).searchParams.has('reverse');
  const tick = () => new Promise(requestAnimationFrame);
  const frames = async () => { await tick(); await tick(); };
  const time = () => performance.now(), elapsed = (start) => +(time() - start).toFixed(2);
  const must = (ok, why) => { if (!ok) throw Error(why); };
  const samples = { lists: {}, history: {}, viewport: [innerWidth, innerHeight, devicePixelRatio] };
  const output = (summary) => {
    window.timingSamples = samples;
    window.chrome?.webview?.postMessage(samples);
    const pre = document.createElement('pre');
    pre.style.cssText = 'position:fixed;inset:0;overflow:auto;background:white;color:black;padding:16px';
    pre.textContent = JSON.stringify(summary, null, 2);
    document.body.replaceChildren(pre);
  };
  const percentile = (rows, key, p) => rows.map((r) => r[key]).sort((a, b) => a - b)[Math.ceil(rows.length * p / 100) - 1];
  const summary = { viewport: samples.viewport, reverse };
  const stems = ['Маяк', 'Studio', 'Пакет', 'Альфа', 'Editor', 'Утилита', 'Módulo', 'Тест', 'Beta', 'Лаборатория'];
  const terms = ['', 'Vendor', 'e', 'Ven', 'Пакет', '1', 'Тест', '2', 'Studio 1', 'нет совпадений'];
  try {
    state.info = { protected: false, backdrop: false, sandbox: true };
    const policy = { effective: { days: 90, autoDelete: true } };
    state.bk = { own: policy, other: policy };
    applyTheme(false);
    const comparer = new Intl.Collator('ru', { numeric: true, sensitivity: 'base' });
    const runFilter = filtered;
    let filter;
    filtered = () => {
      const t = time(), result = runFilter();
      filter = elapsed(t);
      return result;
    };
    for (const n of reverse ? [2000, 500] : [500, 2000]) {
      const apps = Array.from({ length: n }, (_, i) => {
        const j = (i * 787 + 53) % n, id = 'mock' + j;
        icons.set(id, null);
        return { id, displayName: stems[j % 10] + ' ' + Math.floor(j / 10), publisher: 'Vendor ' + j % 7,
          estimatedSizeKb: j % 5 === 0 ? null : (j + 1) * 5, installDate: '2026030' + (1 + j % 9), perUser: true };
      });
      const expected = terms.map((q) => apps.filter((a) =>
        [a.displayName, a.publisher].some((v) => v.toLowerCase().includes(q.toLowerCase())))
        .sort((a, b) => comparer.compare(a.displayName, b.displayName)).map((a) => a.id).join('|'));
      Object.assign(state, { apps, filters: defaultFilters(), appId: null, sort: { key: 'name', dir: 'asc' }, tab: 'programs', view: 'list' });
      const start = time();
      render();
      const cold = elapsed(start);
      await frames();
      const data = samples.lists[n] = { cold, coldFrame: elapsed(start), samples: [], panel: [], extra: [] };
      const q = $('#q'), list = $('#list');
      q.focus();
      for (let j = -10; j < 100; j++) {
        const i = (j + 10) % 10;
        q.value = terms[i];
        await tick();
        const t = time();
        q.dispatchEvent(new Event('input', { bubbles: true }));
        const dispatch = elapsed(t), height = list.scrollHeight, sync = elapsed(t);
        await frames();
        const frame = elapsed(t);
        must(document.activeElement === q, 'lost focus at ' + j);
        const actual = [...list.querySelectorAll('[data-act=open]')].map((e) => e.dataset.id).join('|');
        must(actual === expected[i], 'wrong order at ' + j);
        if (j >= 0) data.samples.push({ i, dispatch, height, sync, frame, filter });
      }
      q.value = '';
      q.dispatchEvent(new Event('input', { bubbles: true }));
      await frames();
      for (let j = 0; j < 6; j++) {
        const t = time();
        state.appId = apps[j].id;
        render();
        void $('#list').offsetHeight;
        data.panel.push(elapsed(t));
        await frames();
        const change = time();
        set({ deadEntries: { [apps[j].id]: 'Synthetic' } });
        void $('#list').offsetHeight;
        data.extra.push(elapsed(change));
        await frames();
      }
      summary['programs_' + n] = Object.fromEntries(['filter', 'dispatch', 'sync', 'frame'].map((key) =>
        [key + '_p95_ms', percentile(data.samples, key, 95)]));
    }
    const now = Date.now();
    const make = (_, i) => ({ type: 'ok', op: {
      id: 'op-' + i, appName: 'Тестовая программа ' + i % 31, createdMs: now - i * 39150413,
      retentionFromMs: now - i * 15809083, hasBackup: true, backupBytes: 1024 * (11 + i), itemCount: 7, protected: i % 8 === 0,
      status: i % 2 ? 'partiallyCompleted' : 'completed',
      recovery: { quarantined: 4, captured: 1, locked: i % 2, last: 'cleanup', next: i % 2 ? 'checkLocks' : 'checkRestore' },
    } });
    for (const n of reverse ? [1000, 100] : [100, 1000]) {
      const history = Array.from({ length: n }, make);
      history[Math.floor(n / 2)] = { type: 'broken', protected: false, id: 'op-99999', path: 'mock' };
      Object.assign(state, { appId: null, history, tab: 'history' });
      const data = samples.history[n] = [];
      for (let i = -1; i < 10; i++) {
        const t = time();
        render();
        const list = $('#hlist');
        void list.offsetHeight;
        const initial = list.childElementCount, sync = elapsed(t);
        await frames();
        const first = elapsed(t);
        for (let k = 0; k < 120 && list.querySelectorAll('.row').length !== n; k++) await tick();
        const total = elapsed(t);
        must(list.querySelectorAll('.row').length === n && list.querySelector('[data-act=folder]'), 'missing history row');
        data.push({ i, sync, first, total, initial });
      }
      summary['history_' + n] = Object.fromEntries(['sync', 'first', 'total'].map((key) =>
        [key + '_p90_ms', percentile(data.slice(1), key, 90)]));
    }
    output(summary);
  } catch (e) {
    samples.error = String(e);
    output({ error: samples.error });
  }
});
