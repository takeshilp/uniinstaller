// Only an explicit visit asks for a preview. Neither a history entry nor a saved view is input to this tool.
export function createDiagnosticTool({ state, set, leave, invoke, readKey, $, esc, ic, strip, loadingBlock, S }) {
  const t = S.diagnostics;
  const current = (d) => state.view === 'diagnostics' && state.diagnostics === d;

  function discard() {
    const d = state.diagnostics;
    if (d && !d.saving) invoke('diagnostic_cancel', { read: d.read }).catch(() => {});
    return { diagnostics: null };
  }

  async function refresh() {
    if (state.busy || state.modal) return;
    if (state.diagnostics) discard();
    const d = { read: readKey(), loading: true };
    set({ view: 'diagnostics', diagnostics: d });
    try {
      const text = await invoke('diagnostic_preview', { read: d.read });
      if (!current(d)) return;
      const doc = JSON.parse(text);
      if (doc?.schema !== 1 || !doc.build || !doc.durationsMs || !doc.sources || !doc.history || !doc.errorCodes) throw Error();
      // Keep exactly what Rust will save. Never reserialize a document in the webview.
      Object.assign(d, { text, doc });
    } catch {
      if (!current(d)) return;
      d.error = t.failed;
    }
    d.loading = false;
    set({});
  }

  async function savePreview(d, active) {
    if (!d?.text || !active(d) || d.saving || d.saved || state.busy || state.modal) return;
    d.saving = true;
    d.error = '';
    set({ busy: true });
    try {
      const name = await invoke('diagnostic_save', { read: d.read, title: t.choose });
      if (!active(d)) return;
      d.saved = name || '';
    } catch (e) {
      if (!active(d)) return;
      const code = String(e);
      d.error = Object.hasOwn(t.errors, code) ? t.errors[code] : t.writeFailed;
      if (code === 'DIAGNOSTIC_CHANGED') { d.text = ''; d.doc = null; }
    }
    d.saving = false;
    set({ busy: false });
    $(d.saved || !d.text ? '#diag-refresh' : '#diag-save')?.focus({ preventScroll: true });
  }

  const row = (label, value, warn = false) => `<div><dt>${esc(label)}</dt><dd class="num${warn ? ' diag-gap' : ''}">${esc(value)}</dd></div>`;
  const status = (key) => Object.hasOwn(S.snapshots.status, key) ? S.snapshots.status[key] : S.unknown;
  const gap = (key) => key === 'unavailable' || key === 'partial';
  function preview(d) {
    const { build, durationsMs, sources, history, errorCodes } = d.doc;
    const coverage = Object.entries(S.snapshots.sources).map(([key, label]) => {
      const entry = sources[key];
      const hint = status(entry?.status);
      const value = entry?.count == null ? hint : entry.status === 'complete' ? entry.count : t.partialCount(entry.count);
      return row(label, value, gap(entry?.status));
    }).join('');
    return `<div class="diag-grid">
      <section class="diag-preview" aria-labelledby="diag-exact">
        <h2 id="diag-exact">${t.exact}</h2>
        <pre id="diag-json" tabindex="0" role="region" aria-labelledby="diag-exact">${esc(d.text)}</pre>
      </section>
      <section aria-labelledby="diag-summary"><h2 id="diag-summary">${t.summary}</h2>
        <dl>${row(t.version, build.version)}${row(t.windows, build.windows || S.unknown)}
          ${row(t.operations, history.operations)}${row(t.codes, Object.keys(errorCodes).length)}
          ${row(t.user, status(history.user), gap(history.user))}${row(t.protected, status(history.protected), gap(history.protected))}</dl>
        <h2>${t.sources}</h2><dl>${coverage}</dl>
        <p class="muted">${esc(t.duration(durationsMs.inventory, durationsMs.history))}</p>
      </section></div>`;
  }

  function view() {
    const d = state.diagnostics;
    const error = d.error ? `<div role="alert">${strip('danger', d.error)}</div>` : '';
    const html = `<div class="col diagnostics">
      <button class="link back" data-act="home" ${d.saving ? 'disabled' : ''}>${ic('\uE76B')} ${S.allPrograms}</button>
      <div class="head"><div><h1 class="display">${t.title}</h1>
        <p class="subtitle">${t.scope}</p></div>
        <button class="btn secondary" id="diag-refresh" data-act="diagnostic-refresh" aria-keyshortcuts="F5" ${d.saving ? 'disabled' : ''}>${ic('\uE72C')} ${t.refresh}</button></div>
      ${error}${d.loading ? loadingBlock(t.loading) : d.doc ? preview(d) : ''}
      </div>`;
    const bar = d.text ? `<div class="diag-note" role="status">${d.saved ? esc(t.saved(d.saved)) : t.local}</div>
      <div class="acts">${d.saved ? `<button class="btn secondary" data-act="home">${S.allPrograms}</button>`
        : `<button class="btn primary" id="diag-save" data-act="diagnostic-save" aria-disabled="${d.saving || false}" aria-busy="${d.saving || false}">${ic('\uE74E')} ${d.saving ? t.saving : t.save}</button>`}</div>` : '';
    return { html, bar, cls: 'diag-page' };
  }

  const actions = {
    'diagnostic-open': () => { if (leave()) return refresh(); },
    'diagnostic-refresh': refresh,
    'diagnostic-save': () => savePreview(state.diagnostics, current),
  };
  return { actions, view, discard, refresh, savePreview };
}
