// A view is a predicate over the current inventory, never a set of app ids or launch options.
export const programSources = ['all', 'programs', 'store', 'scoop', 'choco'];
export const defaultFilters = () => ({ query: '', source: 'all', age: 'any', size: 'any', multiple: false, missing: false });
const sizeLimits = { '100m': 100 * 1024 ** 2, '1g': 1024 ** 3, '10g': 10 * 1024 ** 3 };
const ages = ['any', '7', '30', '90', 'unknown'];
const viewKey = 'uni-views-v1';
// shortcut: 40 local views with 60-character names and 512-character queries. Revisit with a searchable library.
const maxViews = 40;
// Even if every character needs a six-character JSON escape, the full library still fits.
const maxViewText = 150000;
const plainText = (s, max) => typeof s === 'string' && s.length <= max && !/[\u0000-\u001f\u007f]/.test(s);
const folded = (s) => (s || '').trim().replace(/\s+/g, ' ').toLowerCase();

// Both loading and saving project onto this list. Extra keys must never reach live state or a subsequent save.
export function viewRecord(name, value) {
  if (!plainText(name, 60) || !name.trim() || !plainText(value?.query, 512)) return null;
  const { query, source, age, size, multiple, missing } = value;
  if (!programSources.includes(source) || !ages.includes(age)
    || !['any', 'unknown', ...Object.keys(sizeLimits)].includes(size)
    || typeof multiple !== 'boolean' || typeof missing !== 'boolean') return null;
  return { name: name.trim(), filters: { query, source, age, size, multiple, missing } };
}

export function parseViews(raw) {
  if (!raw || raw.length > maxViewText) return [];
  let rows;
  try { rows = JSON.parse(raw); } catch { return []; }
  if (!Array.isArray(rows)) return [];
  const views = [], seen = new Set();
  for (const row of rows) {
    const saved = viewRecord(row?.name, row?.filters);
    if (!saved || seen.has(folded(saved.name))) continue;
    seen.add(folded(saved.name));
    views.push(saved);
    if (views.length === maxViews) break;
  }
  return views;
}

// shortcut: recent means the date reported to Windows. Use snapshot pairs for updates that leave it unchanged.
// Compare local calendar days across DST, rejecting rollover (e.g. 31 February) and dates in the future.
const localDay = (now) => Date.UTC(now.getFullYear(), now.getMonth(), now.getDate());
export function installedDay(value, today = localDay(new Date())) {
  const match = /^([1-9]\d{3})(\d\d)(\d\d)$/.exec(value || '');
  if (!match) return null;
  const [, y, m, d] = match;
  const day = Date.UTC(+y, +m - 1, +d);
  const date = new Date(day);
  return day <= today && date.getUTCMonth() === +m - 1 && date.getUTCDate() === +d ? day : null;
}

const versionGroups = new WeakMap();
// shortcut: conservatively match published names, not product relationships. Use verified product families if available.
function versionKey(app, version) {
  if (app.package) return app.package.familyName && ['msix', folded(app.package.familyName)];
  if (app.manager && !app.sources?.length) return app.manager.id && [app.manager.kind, folded(app.manager.id)];
  const publisher = folded(app.publisher);
  let name = folded(app.displayName);
  if (!name || !publisher) return null;
  // Strip only a complete dotted version suffix agreeing with this row. Keep years, editions and architecture.
  if (/^\d+(?:\.\d+)+$/.test(version)) {
    for (const tail of [' ' + version, ' v' + version, ' (' + version + ')']) {
      if (name.endsWith(tail)) { name = name.slice(0, -tail.length); break; }
    }
  }
  return ['desktop', publisher, name];
}

function multipleVersions(apps) {
  if (versionGroups.has(apps)) return versionGroups.get(apps);
  const groups = new Map(), result = new Set();
  for (const a of apps) {
    const version = folded(a.package?.version || a.displayVersion || a.manager?.version);
    if (!version) continue;
    const key = versionKey(a, version);
    if (!key) continue;
    const id = JSON.stringify(key);
    const group = groups.get(id);
    if (!group) groups.set(id, { version, rows: [a], multiple: false });
    else {
      group.multiple ||= group.version !== version;
      group.rows.push(a);
    }
  }
  for (const { rows, multiple } of groups.values()) if (multiple) for (const a of rows) result.add(a);
  versionGroups.set(apps, result);
  return result;
}

export function programPredicate(apps, filters, sizeBytes, deadEntries, now) {
  const { source, age, size, multiple, missing } = filters;
  const q = filters.query.trim().toLowerCase();
  const today = age !== 'any' && localDay(now || new Date());
  const siblings = multiple && multipleVersions(apps);
  return (a) => {
    if (source !== 'all' && !(source === 'scoop' ? a.manager?.kind === 'scoop' : source === 'choco'
      ? a.manager?.kind === 'chocolatey' : (source === 'store') === !!a.package)) return false;
    if (missing && !Object.hasOwn(deadEntries, a.id)) return false;
    if (siblings && !siblings.has(a)) return false;
    if (size !== 'any') {
      const bytes = sizeBytes(a), known = Number.isFinite(bytes) && bytes >= 0;
      if (size === 'unknown' ? known : !known || bytes < sizeLimits[size]) return false;
    }
    if (age !== 'any') {
      const day = installedDay(a.installDate, today);
      if (age === 'unknown' ? day != null : day == null || today - day >= +age * 86400000) return false;
    }
    return !q || a.displayName.toLowerCase().includes(q) || (a.publisher || '').toLowerCase().includes(q)
      || (a.package?.framework && [a.displayName, a.package.arch, a.package.version, a.package.fullName].filter(Boolean).join(' ').toLowerCase().includes(q));
  };
}

export function createProgramViews({ state, set, $, esc, ic, S, sizeBytes, apply }) {
  const t = S.programViews;
  const sourceLabels = { all: S.allSources, programs: S.filterPrograms, store: S.filterPackages, scoop: S.filterScoop, choco: S.filterChoco };
  const quick = { age: '30', size: '1g', multiple: true, missing: true };
  const conditions = (f) => [f.age !== 'any' && t.age[f.age], f.size !== 'any' && t.size[f.size],
    f.multiple && t.quick.multiple, f.missing && t.quick.missing].filter(Boolean);
  const feedback = (f) => [f.missing && t.dead[state.deadRead], f.size !== 'any' && state.sizing && t.sizing,
    f.multiple && t.caution].filter(Boolean).join(' ');
  let saved, draft, index, name, message, removing;

  function button() {
    const n = conditions(state.filters).length;
    return `<button class="btn secondary" id="viewfilters" data-act="views-open" aria-haspopup="dialog" ${state.busy ? 'disabled' : ''}>
      ${ic('\uE71C')} ${t.button}${n ? `<span class="cbadge">${n}</span>` : ''}</button>`;
  }
  function summary() {
    const active = conditions(state.filters);
    if (!active.length) return '';
    const note = feedback(state.filters);
    return `<div class="view-summary"><div><span>${esc(active.join(' · '))}</span>${note ? ` <span class="muted" role="status">${esc(note)}</span>` : ''}</div>
      <button class="link" data-act="reset-filters">${S.resetFilters}</button></div>`;
  }
  function select(i) {
    index = i;
    name = saved[i]?.name || '';
    if (saved[i]) draft = { ...saved[i].filters };
    message = '';
    removing = false;
  }
  function open() {
    if (state.busy || state.modal || !state.apps) return;
    try { saved = parseViews(localStorage.getItem(viewKey)); } catch { saved = []; }
    draft = { ...state.filters };
    select(saved.findIndex((v) => Object.keys(v.filters).every((key) => v.filters[key] === draft[key])));
    set({ modal: 'views', menu: false });
  }
  function showMessage(focus) {
    set({});
    $('#vmessage').scrollIntoView({ block: 'nearest' });
    if (focus) $(focus).focus();
  }
  function store(remove) {
    if (state.modal !== 'views' || (remove && (!removing || !saved[index]))) return;
    const next = saved.slice();
    if (remove) next.splice(index, 1);
    else {
      const record = viewRecord(name, draft);
      if (!record) message = t.invalid;
      else if (saved.some((v, i) => i !== index && folded(v.name) === folded(record.name))) message = t.duplicate;
      else if (index < 0 && saved.length === maxViews) message = t.limit(maxViews);
      else {
        message = '';
        next[index < 0 ? saved.length : index] = record;
      }
      if (message) { showMessage(plainText(draft.query, 512) ? '#vname' : '#vquery'); return; }
    }
    try { localStorage.setItem(viewKey, JSON.stringify(next)); }
    catch { message = t.unavailable; showMessage(); return; }
    saved = next;
    select(remove ? -1 : index < 0 ? next.length - 1 : index);
    message = remove ? t.removed : t.saved;
    showMessage(remove ? '#vsaved' : null);
  }
  function count() {
    const apps = state.apps || [];
    return S.found(apps.filter(programPredicate(apps, draft, sizeBytes, state.deadEntries)).length);
  }
  function modal() {
    const options = (entries, value) => entries.map(([k, label]) => `<option value="${k}" ${k === value ? 'selected' : ''}>${esc(label)}</option>`).join('');
    const field = (key, label, values, keys = Object.keys(values)) => `<label class="field"><span class="lbl">${label}</span>
      <select id="v${key}">${options(keys.map((k) => [k, values[k]]), draft[key])}</select></label>`;
    const buttons = Object.entries(quick).map(([key, value]) => `<button class="btn secondary" data-act="views-quick" data-key="${key}" aria-pressed="${draft[key] === value}">
      ${ic(draft[key] === value ? '\uE73E' : t.icons[key])} ${t.quick[key]}</button>`).join('');
    const names = [['-1', t.newView], ...saved.map((v, i) => [String(i), v.name])];
    const note = feedback(draft);
    return `<div class="overlay" data-act="modal-cancel-overlay"><div class="dialog view-editor" role="dialog" aria-modal="true" aria-labelledby="mt">
      <h2 id="mt">${t.title}</h2>
      <div class="view-body">
        <div class="view-conditions">
          <div class="view-pair">${buttons}</div>
          <div class="view-pair">${field('age', t.date, t.age, ages)}${field('size', S.kSize, t.size)}</div>
          <div class="view-pair"><label class="field"><span class="lbl">${S.searchPlaceholder}</span>
            <input id="vquery" type="text" autocomplete="off" value="${esc(draft.query)}"></label>${field('source', S.filterLabel, sourceLabels)}</div>
          <p class="muted">${draft.missing ? t.missingHint : t.dateHint}${note ? ` <span role="status">${esc(note)}</span>` : ''}</p>
        </div>
        <div class="view-library">
          <label class="field"><span class="lbl">${t.mine}</span><select id="vsaved">${options(names, String(index))}</select></label>
          <label class="field"><span class="lbl">${t.name}</span><input id="vname" type="text" autocomplete="off" maxlength="60" value="${esc(name)}"></label>
          <div class="view-manage">${removing ? `<span>${esc(t.removeAsk(saved[index].name))}</span>
            <button class="link" data-act="views-keep">${S.cancel}</button><button class="btn secondary" data-act="views-remove">${t.remove}</button>`
            : `<button class="btn secondary" data-act="views-save">${index < 0 ? t.save : t.update}</button>
              ${index >= 0 ? `<button class="link" data-act="views-ask">${t.remove}</button>` : ''}`}</div>
          <p class="muted">${t.private}${state.pick?.size ? ' ' + t.picking : ''}</p><div role="status" id="vmessage">${esc(message)}</div>
        </div>
      </div>
      <div class="acts"><button class="link" data-act="views-clear">${t.clear}</button><span id="vcount" role="status">${esc(count())}</span>
        <button class="btn secondary" id="mcancel" data-act="modal-cancel">${S.cancel}</button>
        <button class="btn primary" data-act="views-apply">${t.apply}</button></div>
    </div></div>`;
  }
  function change(el) {
    if (el.id === 'vsaved') select(+el.value);
    else if (['vage', 'vsize', 'vsource'].includes(el.id)) draft[el.id.slice(1)] = el.value;
    else return;
    message = '';
    set({});
  }
  function input(el) {
    if (el.id === 'vquery') { draft.query = el.value; $('#vcount').textContent = count(); }
    else if (el.id === 'vname') name = el.value;
    else return;
    message = '';
    $('#vmessage').textContent = '';
    // Typing changes the controls without replacing the modal. Even an identical reset must redraw them.
    $('#modal')._html = null;
  }
  const actions = {
    'views-open': open,
    'views-quick': (el) => {
      const k = el.dataset.key;
      draft[k] = draft[k] === quick[k] ? defaultFilters()[k] : quick[k];
      message = '';
      set({});
    },
    'views-clear': () => { draft = defaultFilters(); select(-1); set({}); },
    'views-apply': () => apply({ ...draft }),
    'views-save': () => store(false),
    'views-ask': () => { removing = true; message = ''; set({}); $('[data-act="views-keep"]').focus(); },
    'views-keep': () => { removing = false; set({}); $('[data-act="views-ask"]').focus(); },
    'views-remove': () => store(true),
  };
  return { button, summary, sourceLabels, modal, change, input, actions };
}
