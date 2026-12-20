// Manual inventories have no operation, selection ticket, helper or startup hook. Even F5 only reads saved files.
export function createSnapshotTool({ state, set, leave, $, invoke, esc, ic, errText, strip, dialogHtml, S }) {
  const t = S.snapshots;
  const pageSize = 40;
  const date = new Intl.DateTimeFormat('ru-RU', { dateStyle: 'short', timeStyle: 'medium' });
  const count = (row) => !row.count && row.gaps ? t.noCount : t.count(row.count);
  const title = (row) => `${row.stamp} · ${count(row)}${row.gaps && row.count ? ` · ${t.partial}` : ''}`;

  // Fast captures may have the same visible timestamp. Use the same disambiguator in the
  // selectors and the confirmation. The command always uses the immutable ID.
  function labels(list) {
    const seen = new Map();
    return list.map((row) => {
      const time = date.format(row.createdMs);
      const n = (seen.get(time) || 0) + 1;
      seen.set(time, n);
      return { ...row, stamp: n > 1 ? t.duplicate(time, n) : time };
    });
  }
  const valid = (s, n) => state.view === 'snapshots' && state.snapshots === s && s.generation === n;
  const selected = (s, side) => s.list.find((row) => row.id === s[side]);
  const reset = (s) => Object.assign(s, { query: '', kind: '', page: 0 });

  // Keep the source labels, program rows and error tied to the pair that requested them.
  async function inspect(s) {
    const n = ++s.generation;
    s.error = '';
    s.report = null;
    s.loading = !!s.before;
    set({});
    if (!s.before) return;
    try {
      const report = await invoke('snapshot_inspect', { before: s.before, after: s.after || null });
      if (!valid(s, n)) return;
      s.report = report;
    } catch (e) {
      if (!valid(s, n)) return;
      s.error = errText(e);
    }
    s.loading = false;
    set({});
  }

  async function refresh(created = null) {
    const s = state.snapshots;
    if (!s || s.writing || state.modal) return;
    const n = ++s.generation;
    Object.assign(s, { report: null, error: '', listing: true });
    set({});
    try {
      const summaries = await invoke('snapshot_list');
      if (!valid(s, n)) return;
      const list = labels(summaries);
      s.list = list;
      s.listing = false;
      if (created || !selected(s, 'before') || (s.after && !selected(s, 'after'))) {
        const latest = list.find((row) => row.id === created?.id) || list[0];
        const previous = list.find((row) => row !== latest);
        s.before = (previous || latest)?.id || '';
        s.after = previous ? latest.id : '';
        reset(s);
      }
      await inspect(s);
    } catch (e) {
      if (!valid(s, n)) return;
      Object.assign(s, { listing: false, loading: false, list: [], error: errText(e) });
      set({});
    }
  }

  async function write(remove) {
    const s = state.snapshots;
    if (!s || s.listing || state.busy || (remove ? state.modal !== 'snapshots-remove' || !s.pending : state.modal)) return;
    const id = s.pending?.id;
    ++s.generation;
    Object.assign(s, { writing: remove ? t.removing : t.capturing, error: '', report: null, pending: null, loading: false });
    set({ busy: true, modal: null });
    let created;
    try {
      if (remove) await invoke('snapshot_remove', { id });
      else created = await invoke('snapshot_create');
    } catch (e) {
      s.writing = '';
      s.error = errText(e);
      set({ busy: false });
      return;
    }
    s.writing = '';
    state.busy = false;
    state.toast = { text: remove ? t.removed : t.created };
    await refresh(created);
  }

  function change(el) {
    const s = state.snapshots;
    if (!s || s.writing || s.listing || state.modal) return;
    if (el.id === 'snapkind') {
      s.kind = el.value;
      s.page = 0;
      set({});
      return;
    }
    if (el.id === 'snapbefore') {
      if (el.value === s.after) s.after = s.before;
      s.before = el.value;
    } else if (el.id === 'snapafter') s.after = el.value;
    else return;
    reset(s);
    inspect(s);
  }

  function search(query) {
    const s = state.snapshots;
    if (!s?.report) return;
    s.query = query;
    s.page = 0;
    set({});
  }

  function go(delta) {
    const s = state.snapshots;
    s.page += delta;
    set({});
    $('#snaprows')?.focus();
  }

  const actions = {
    'snapshots-open': () => {
      if (!leave()) return;
      state.view = 'snapshots';
      state.snapshots = reset({ list: [], generation: 0, before: '', after: '' });
      refresh();
    },
    'snapshots-refresh': () => refresh(),
    'snapshots-create': () => write(false),
    'snapshots-remove': (el) => {
      const s = state.snapshots;
      s.pending = selected(s, el.dataset.side);
      if (s.pending && !state.busy && !s.listing) set({ modal: 'snapshots-remove' });
    },
    'snapshots-remove-go': () => write(true),
    'snapshots-swap': () => {
      const s = state.snapshots;
      if (!s?.after || state.busy || s.listing) return;
      [s.before, s.after] = [s.after, s.before];
      reset(s);
      inspect(s);
    },
    'snapshots-reset': () => { reset(state.snapshots); set({}); $('#snapq')?.focus(); },
    'snapshots-next': () => go(1),
    'snapshots-prev': () => go(-1),
  };
  function modal() {
    const row = state.snapshots.pending;
    return dialogHtml({
      title: t.confirm,
      body: `<div class="muted">${esc(t.confirmText(row.stamp, count(row)))}</div>`,
      goAct: 'snapshots-remove-go', goLabel: t.remove, danger: true,
    });
  }

  function icon(action, glyph, label, off, extra = '') {
    return `<button class="iconbtn edge" data-act="snapshots-${action}" title="${esc(label)}" aria-label="${esc(label)}" ${off ? 'disabled' : ''} ${extra}>${ic(glyph)}</button>`;
  }

  function pick(s, side) {
    const row = selected(s, side);
    const off = s.listing || !!s.writing;
    const options = s.list.map((x) => `<option value="${esc(x.id)}" ${row === x ? 'selected' : ''} ${side === 'after' && x.id === s.before ? 'disabled' : ''}>${esc(title(x))}</option>`);
    if (side === 'after') options.unshift(`<option value="">${t.single}</option>`);
    return `<div class="snap-pick"><label for="snap${side}">${t[side]}</label>
      <select id="snap${side}" ${off || (side === 'after' && s.list.length === 1) ? 'disabled' : ''} title="${row ? esc(title(row)) : t.single}">${options.join('')}</select>
      ${icon('remove', '\uE74D', row ? t.removeLabel(row.stamp) : t.remove, off || !row, `data-side="${side}"`)}</div>`;
  }

  function coverage(s) {
    const rows = s.report.sources;
    const unknown = rows.filter((x) => x.unknown).map((x) => t.sources[x.source]);
    const cell = (x) => `<td>${t.status[x.status]}${['complete', 'partial'].includes(x.status) ? ` · ${x.count}` : ''}</td>`;
    const warning = unknown.length ? strip('warn', (s.after ? t.unavailable : t.incomplete)(unknown.join('», «'))) : '';
    return `<div role="status" id="snapwarning">${warning}</div>
      <details id="snapcoverage" ${s.coverage ? 'open' : ''}><summary>${t.coverage} · ${rows.length}</summary>
        <table><thead><tr><th>${t.source}</th><th>${s.after ? t.was : t.records}</th>${s.after ? `<th>${t.now}</th>` : ''}</tr></thead>
        <tbody>${rows.map((x) => `<tr class="${x.unknown ? 'snap-gap' : ''}"><th scope="row">${t.sources[x.source]}</th>${cell(x.before)}${x.after ? cell(x.after) : ''}</tr>`).join('')}</tbody></table>
      </details>`;
  }

  function values(items, separator) {
    const first = items.slice(0, 3).map((text) => `<bdi>${esc(text)}</bdi>`).join(separator);
    if (items.length <= 3) return first;
    // Keep very large groups in one text node after the first three labels.
    return `${first}<details class="snap-extra"><summary>${t.more(items.length - 3)}</summary><bdi>${esc(items.slice(3).join(separator))}</bdi></details>`;
  }

  function rowHtml(row, pair) {
    const names = [...new Set([...row.before, ...row.after].map((x) => x.name))];
    const group = row.before.length > 1 || row.after.length > 1;
    const versions = (a) => a.length ? values(a.map((x) => {
      const version = x.version || t.versionUnknown;
      return group && names.length > 1 ? `${x.name} · ${version}` : version;
    }), ', ') : `<span class="muted">${t.absent}</span>`;
    const label = row.kind === 'updated' && row.moved ? t.both : t.badge[row.kind];
    const tone = { added: 'accent', ambiguous: 'warn', missing: 'muted' }[row.kind] || 'info';
    const reason = row.reason ? `<div class="fine">${t.reason[row.reason]}</div>` : '';
    return `<tr data-kind="${row.kind}"><th scope="row">${values(names, group ? ', ' : ' → ')}<div class="snap-source">${t.sources[row.source]}</div></th>
      <td>${versions(row.before)}</td>${pair ? `<td>${versions(row.after)}</td><td><span class="pill ${tone}">${label}</span>${reason}</td>` : ''}</tr>`;
  }

  function results(s) {
    const report = s.report, pair = !!s.after;
    const q = s.query.trim().toLowerCase();
    const matches = (x) => x.name.toLowerCase().includes(q) || x.version?.toLowerCase().includes(q);
    const rows = report.changes.filter((row) =>
      (!s.kind || s.kind === row.kind || (s.kind === 'moved' && row.moved)) &&
      (!q || t.sources[row.source].toLowerCase().includes(q) || row.before.some(matches) || row.after.some(matches)));
    const all = Math.ceil(rows.length / pageSize);
    const page = Math.max(0, Math.min(s.page, all - 1));
    const filters = !report.changes.length ? '' : `<div class="toolbar">
      <div class="search">${ic('\uE721')}<input type="search" id="snapq" placeholder="${t.find}" aria-label="${t.find}" value="${esc(s.query)}" spellcheck="false" autocomplete="off"></div>
      ${pair ? `<select id="snapkind" aria-label="${t.filter}"><option value="">${t.all}</option>${Object.entries(t.kind).map(([k, v]) =>
        `<option value="${k}" ${s.kind === k ? 'selected' : ''}>${v}</option>`).join('')}</select>` : ''}
      ${s.kind || s.query ? `<button class="link" data-act="snapshots-reset">${t.reset}</button>` : ''}</div>`;
    const available = report.sources.some((x) => !x.unknown && x.before.status === 'complete');
    const hasGap = report.sources.some((x) => x.unknown);
    const unknown = !available && (pair || hasGap) && !report.changes.length;
    const heading = unknown && pair ? t.unknownChanges : `${pair ? t.changes : t.records}${unknown ? '' : ` · ${rows.length}`}`;
    const empty = report.changes.length ? t.emptyFilter : !pair ? (hasGap ? t.unreadable : t.noPrograms) : available ? t.noChanges : t.noSources;
    const pager = all <= 1 ? '' : `<div class="snap-pages">
      <button class="btn secondary" data-act="snapshots-prev" ${page ? '' : 'disabled'}>${t.previous}</button>
      <span role="status">${t.page(page + 1, all)}</span>
      <button class="btn secondary" data-act="snapshots-next" ${page + 1 >= all ? 'disabled' : ''}>${t.next}</button></div>`;
    const table = !rows.length ? `<div class="card muted" role="status">${empty}</div>` :
      `<div class="snap-table"><table aria-labelledby="snaprows"><thead><tr><th>${t.name}</th>
      ${pair ? `<th>${t.was}</th><th>${t.now}</th><th>${t.result}</th>` : `<th>${t.version}</th>`}</tr></thead>
      <tbody>${rows.slice(page * pageSize, (page + 1) * pageSize).map((row) => rowHtml(row, pair)).join('')}</tbody></table></div>`;
    return `${coverage(s)}
      <div class="snap-line"><h2 id="snaprows" tabindex="-1" aria-live="polite">${heading}</h2>
      ${pair && available ? `<span class="muted">${t.same(report.unchanged)}</span>` : ''}</div>
      ${filters}${table}${pager}${pair && available ? `<p class="fine">${t.caution}</p>` : ''}`;
  }

  function view() {
    const s = state.snapshots;
    const off = !!s.writing || s.listing;
    const controls = !s.list.length ? '' : `<div class="snap-pair">
      ${pick(s, 'before')}${icon('swap', '\uE8AB', t.swap, off || !s.after)}${pick(s, 'after')}</div>
      ${s.list.length === 1 ? `<p class="muted">${t.oneHint}</p>` : ''}`;
    const error = s.error ? `<div role="alert">${strip('danger', s.error, `<button class="btn secondary" data-act="snapshots-refresh">${S.refresh}</button>`)}</div>` : '';
    const content = s.report ? results(s) : s.error ? error : off || s.loading
      ? `<div class="snap-progress" role="status"><div class="spinner"></div>${s.writing || t.loading}</div>`
      : `<div class="card snap-empty">${ic('\uE722')}<div><h2>${t.emptyTitle}</h2><p>${t.emptyText}</p></div></div>`;
    return { html: `<div class="col snapshots">
      <button class="link back" data-act="home" ${s.writing ? 'disabled' : ''}>${ic('\uE76B')} ${S.allPrograms}</button>
      <div class="head"><div><h1 class="display">${t.title}</h1><p class="subtitle">${t.caption}</p></div>
        <div class="acts">${icon('refresh', '\uE72C', S.refreshTip, off, 'aria-keyshortcuts="F5"')}
          <button class="btn primary" data-act="snapshots-create" ${off ? 'disabled' : ''}>${ic('\uE710')}${t.create}</button></div></div>
      ${controls}${content}
      <details id="snapprivacy" ${s.privacy || (!s.list.length && !s.error && !off) ? 'open' : ''}><summary>${t.privacyTitle} · ${S.storeName(state.info.protected)}</summary>
        <p>${t.privacy}</p><p>${t.scope}</p></details></div>`, bar: '' };
  }

  function toggle(el) {
    if (!state.snapshots || !el.isConnected) return;
    if (el.id === 'snapcoverage') state.snapshots.coverage = el.open;
    if (el.id === 'snapprivacy') state.snapshots.privacy = el.open;
  }
  return { view, modal, actions, refresh, change, search, toggle };
}
