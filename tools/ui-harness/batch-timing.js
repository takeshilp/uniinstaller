// Real renderer and event handlers with synthetic rows, no native calls or timers. Include layout
// in each sample. Browser launch, IPC, worker reads, painting and a real uninstall are out of scope.
window.addEventListener('load', async () => {
  const reverse = new URL(location.href).searchParams.has('reverse');
  const read = { page: 1, seq: 1 };
  const emit = (event, data) => window.timingEvents[event]({ payload: { read, ...data } });
  const result = { reverse, viewport: [innerWidth, innerHeight, devicePixelRatio], samples: {} };
  const summary = {};
  const frame = () => new Promise(requestAnimationFrame);
  const measure = (work) => {
    const start = performance.now();
    work();
    void $('#main').scrollHeight;
    return +(performance.now() - start).toFixed(3);
  };
  const must = (value) => { if (!value) throw Error('unexpected queue state'); };
  try {
    state.info = { protected: false, sandbox: true, bootMs: 0 };
    applyTheme(false);
    for (const n of reverse ? [2000, 500, 100] : [100, 500, 2000]) {
      const items = Array.from({ length: n }, (_, i) => ({ appId: 'mock-' + i, name: 'Пакет ' + i, launch: {} }));
      const started = performance.now();
      set({ view: 'batch', batch: { phase: 'running', read, helper: false, record: { items, quiet: false }, current: 0,
        wait: 'checking', started, itemStarted: started, stopAfter: false, stopRequested: false }, busy: true, procs: [], elapsed: 0 });
      await frame();
      const wait = [], next = [];
      const control = () => $('[data-act="batch-stop-after"]');
      control().focus();
      for (let i = 0; i < 55; i++) {
        const appId = items[i].appId, image = 'fixture-' + i + '.exe';
        const cost = measure(() => emit('batch-wait', { appId, phase: 'window', images: [image] }));
        must($('#procs').textContent.includes(image) && $('#batchwait').textContent.includes(S.batchPhase.window));
        const advance = measure(() => emit('batch-progress', { current: i + 1, previous: { ...items[i], status: 'awaitingReview' } }));
        must(state.batch.current === i + 1 && $('#main [aria-current=step] .t').textContent === items[i + 1].name);
        must($('#batchwait').textContent.includes(S.batchPhase.checking) && document.activeElement === control());
        if (i >= 5) { wait.push(cost); next.push(advance); }
        if (i % 5 === 0) await frame();
      }
      must(document.querySelectorAll('.batchlive .child').length === n && document.querySelectorAll('.batchlive .child .pill').length === 55);
      result.samples[n] = { wait, next };
      const stats = (arr) => [0.50, 0.95].map((p) => [...arr].sort((a, b) => a - b)[Math.ceil(arr.length * p) - 1]);
      summary[n] = { wait: stats(wait), next: stats(next) };
    }
  } catch (e) { result.error = String(e.stack || e); }
  window.timingSamples = result;
  const pre = document.createElement('pre');
  pre.textContent = JSON.stringify(result.error || summary, null, 2);
  document.body.replaceChildren(pre);
});
