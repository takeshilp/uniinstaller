// The journal stays local. Only the aggregate JSON returned alongside it can be saved.
export function createStartupHistory({ state, set, leave, invoke, readKey, $, esc, ic, strip, loadingBlock, S, loadStartup, fmtDate, dialogHtml, helperOn, grantBtn, visRaw, savePreview }) {
  const t = S.startupHistory, report = S.diagnostics;
  const active = (d) => state.view === 'startupHistory' && state.startupHistory === d;
  const needsHelper = (r) => r.protected && !state.info.protected && !helperOn();
  const wrongStore = (r) => !r.protected && state.info.protected;
  const available = (r) => r?.reason === 'ready' && r.undo && !needsHelper(r) && !wrongStore(r);
  const label = (v) => t.state[v] || t.state.unknown;
  const scope = (r) => t.scope[r.scope] || t.unknown;

  function discard() {
    const d = state.startupHistory;
    if (d && !d.saving) invoke('diagnostic_cancel', { read: d.read }).catch(() => {});
    return { startupHistory: null };
  }

  async function refresh(message = '') {
    if (state.busy || state.sbusy || state.modal) return;
    if (state.startupHistory) discard();
    const d = { read: readKey(), loading: true, rows: [], message };
    set({ view: 'startupHistory', startupHistory: d, toast: null, sdenied: null });
    try {
      const [history, text] = await invoke('startup_history', { read: d.read });
      if (!active(d)) return;
      const doc = JSON.parse(text);
      if (doc?.schema !== 1 || !Array.isArray(doc.startup) || doc.total !== history.rows.length) throw Error();
      Object.assign(d, { rows: history.rows, partial: history.partial, text });
    } catch {
      if (!active(d)) return;
      d.error = t.failed;
    }
    d.loading = false;
    set({});
  }

  function preview(show) {
    const d = state.startupHistory;
    if (!active(d) || state.busy || !d.text) return;
    if (show) d.top = $('#main').scrollTop;
    d.preview = show;
    set({});
    $('#main').scrollTop = show ? 0 : d.top || 0;
    $(show ? '#diag-json' : '[data-act="sh-preview"]')?.focus({ preventScroll: true });
  }

  function back() {
    if (state.busy || state.modal || state.view !== 'startupHistory') return;
    if (state.startupHistory.preview && state.startupHistory.text) return preview(false);
    set({ ...discard(), view: 'list', tab: 'startup' });
    loadStartup();
    $('[data-act="startup-history"]')?.focus();
  }

  function transition(r) {
    const cell = (title, value) => `<div><dt>${title}</dt><dd>${label(value)}</dd></div>`;
    return `<dl class="sh-states">${cell(t.before, r.before)}${cell(r.outcome === 'done' ? t.after : t.intended, r.after)}${cell(t.current, r.current)}</dl>`;
  }

  function row(r, i) {
    const reason = r.undo && needsHelper(r) ? t.rights : r.undo && wrongStore(r) ? t.other : t.reason[r.reason] || t.reason.incomplete;
    const action = available(r) ? `<button class="btn secondary" data-act="sh-ask" data-index="${i}" aria-label="${esc(t.undoName(visRaw(r.name)))}" ${state.busy ? 'disabled' : ''}>${ic('\uE7A7')} ${t.undo}</button>` : '';
    return `<li class="card sh-row"><div class="sh-source">
      <div class="sh-meta">${esc(fmtDate(r.atMs))} · ${scope(r)} · ${S.startupGroups[r.kind] || t.unknown}</div>
      <h2>${esc(visRaw(r.name))}</h2><p class="sh-program">${t.program} · <bdi>${esc(visRaw(r.program || t.unknown))}</bdi></p>
      </div>${transition(r)}
      <div class="sh-result"><span>${reason}</span>${action}</div></li>`;
  }

  function view() {
    const d = state.startupHistory, show = d.preview && d.text;
    const disabled = state.busy ? 'disabled' : '';
    const error = d.error || d.message;
    const heading = `<button class="link back" data-act="sh-back" ${disabled}>${ic('\uE76B')} ${show ? t.closePreview : S.startupTitle}</button>
      <div class="head startup-head"><div><h1 class="display">${show ? t.preview : t.title}</h1>
      <p class="subtitle">${show ? t.privacy : t.sub}</p></div>
      <button class="btn secondary" id="diag-refresh" data-act="sh-refresh" aria-keyshortcuts="F5" ${disabled}>${ic('\uE72C')} ${t.refresh}</button></div>
      ${error ? `<div role="alert">${strip('warn', error)}</div>` : ''}
      ${d.partial ? strip('warn', t.partial) : ''}`;
    let body = '', bar = '';
    if (d.loading) body = loadingBlock(t.loading);
    else if (show) {
      body = `<h2 class="sh-json-title">${report.exact}</h2><pre tabindex="0" aria-label="${report.exact}" id="diag-json">${esc(d.text)}</pre>`;
      bar = `<div class="diag-note" role="status">${d.saved ? esc(report.saved(d.saved)) : report.local}</div>
        <div class="acts">${d.saved ? `<button class="btn secondary" data-act="sh-back">${t.closePreview}</button>`
          : `<button class="btn primary" id="diag-save" data-act="sh-save" aria-busy="${!!d.saving}" aria-disabled="${!!d.saving}">${ic('\uE74E')} ${d.saving ? report.saving : report.save}</button>`}</div>`;
    } else if (d.rows.length) {
      const grant = d.rows.some((r) => r.undo && needsHelper(r)) ? strip('info', t.rights, grantBtn()) : '';
      body = `${grant}<div class="sh-tools"><span class="count" role="status">${t.count(d.rows.length)}</span>
        ${d.text ? `<button class="btn secondary" data-act="sh-preview" ${disabled}>${ic('\uE9D9')} ${t.preview}</button>` : ''}</div>
        <ol class="sh-journal">${d.rows.map(row).join('')}</ol>`;
    } else if (!d.error && !d.partial) body = `<div class="card"><h2 class="sh-json-title">${t.empty}</h2><div class="muted">${t.emptyHint}</div></div>`;
    return { html: `<div class="col startup-journal">${heading}${body}</div>`, bar, cls: show ? 'diag-page' : '' };
  }

  function confirm() {
    const r = state.startupHistory.ask;
    const manual = r.kind === 'service' && r.before === 'manual';
    const [title, note] = manual ? S.startupSvcConfirm(visRaw(r.name)) : [t.confirm(visRaw(r.name)), S.startupNotStopped];
    const body = `<strong>${scope(r)} · ${esc(visRaw(r.program || r.name))}</strong>${transition(r)}
      <p>${esc(note)}</p><p class="muted">${t.check}</p>`;
    return dialogHtml({ title: esc(title), body, goAct: 'sh-undo', goLabel: manual ? S.startupSvcOk : t.apply, goOff: !available(r) });
  }

  async function undo() {
    const d = state.startupHistory;
    if (state.busy || !active(d) || state.modal !== 'startup-history' || !available(d.ask)) return;
    const r = d.ask;
    d.ask = null;
    set({ modal: null, busy: true });
    let message = '';
    try {
      await invoke('startup_undo', { request: r.undo });
    } catch (e) {
      message = S.startupErrors[String(e).split(':')[0]] || t.refused;
    }
    if (!active(d)) return;
    set({ busy: false });
    await refresh(message);
    if (state.view === 'startupHistory') {
      if (!message) set({ toast: { text: t.done(visRaw(r.name)) } });
      $('#diag-refresh')?.focus();
    }
  }

  const actions = {
    'startup-history': () => { if (leave()) return refresh(); },
    'sh-refresh': () => refresh(),
    'sh-preview': () => preview(true),
    'sh-save': () => { const d = state.startupHistory; if (d?.preview) return savePreview(d, active); },
    'sh-ask': (el) => {
      const d = state.startupHistory, r = d?.rows[Number(el.dataset.index)];
      if (state.busy || !active(d) || d.preview || !available(r)) return;
      d.ask = r;
      set({ modal: 'startup-history' });
    },
    'sh-undo': undo,
    'sh-back': back,
  };
  return { actions, view, discard, refresh, confirm, back };
}
