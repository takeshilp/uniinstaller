// A manual report has no application ID, selection, operation or detail view.
const epicGroups = {
  noIndependentLibrary: 'clientOnly', noRegistrationObserved: 'clientOnly',
  desktopUnavailable: 'incomplete', registrationUnverified: 'incomplete', installPending: 'incomplete', directoryUnavailable: 'incomplete',
  unsafeLocation: 'ambiguous', directoryChanged: 'ambiguous', conflictingManifests: 'ambiguous',
  conflictingLibraries: 'ambiguous', conflictingRegistrations: 'ambiguous',
};

// Project only the display fields supported by this reader. Limited desktop evidence cannot confirm a match.
export function checkEpicReport(data, t) {
  const shape = (o, keys) => o && typeof o === 'object' && !Array.isArray(o) &&
    Object.keys(o).length === keys.length && keys.every(k => Object.hasOwn(o, k));
  const require = ok => { if (!ok) throw Error('EPIC_REPORT_INVALID'); };
  require(shape(data, ['status', 'rows', 'issues']));
  const { status, rows, issues } = data;
  require(Array.isArray(rows) && rows.length <= 512 && Array.isArray(issues) && issues.length <= 515);
  require((['absent', 'empty'].includes(status) && !rows.length && !issues.length) ||
    (status === 'complete' && rows.length && !issues.length) ||
    (status === 'partial' && issues.length) || (status === 'error' && !rows.length && issues.length));
  const seen = new Set();
  const ordinal = n => {
    require(Number.isInteger(n) && n > 0 && n <= 512 && !seen.has(n));
    seen.add(n);
  };
  const encoder = new TextEncoder();
  const bounded = s => typeof s === 'string' && s.length <= 128 && encoder.encode(s).length <= 128;
  for (const row of rows) {
    require(shape(row, ['source', 'title', 'version', 'incomplete', 'group', 'reason']));
    ordinal(row.source);
    require(typeof row.incomplete === 'boolean' && typeof row.reason === 'string' &&
      Object.hasOwn(epicGroups, row.reason) && epicGroups[row.reason] === row.group);
    require(bounded(row.title) && row.title.trim() === row.title && /^[\p{Alphabetic}\p{Number} ]+$/u.test(row.title));
    require(row.version === null || (bounded(row.version) &&
      /^(?:v?\d+(?:\.\d+)*|\+\+(?=[a-zA-Z+-]*\d)[a-zA-Z\d+-]+)$/.test(row.version)));
  }
  for (const issue of issues) {
    require(shape(issue, ['source', 'reason']) && typeof issue.reason === 'string' && Object.hasOwn(t.issues, issue.reason));
    if (issue.source !== null) ordinal(issue.source);
  }
  require(!rows.some(r => r.reason === 'desktopUnavailable') ||
    issues.some(i => i.source === null && i.reason === 'desktopUnavailable'));
  return { status, rows, issues };
}

export function createEpicReport({ state, set, leave, invoke, readKey, $, esc, ic, loadingBlock, S, page = window }) {
  const t = S.epic;
  let sequence = 0, pending = null;

  function discard() {
    if (pending) {
      const read = pending.read;
      pending = null;
      page.removeEventListener('pagehide', discard);
      invoke('epic_report_cancel', { read }).catch(() => {});
    }
    return { epic: null };
  }

  async function start() {
    discard();
    const job = { read: readKey(++sequence), status: 'loading' };
    pending = job;
    page.addEventListener('pagehide', discard, { once: true });
    set({ view: 'epic', epic: job });
    let result;
    try {
      result = checkEpicReport(await invoke('epic_report', { read: job.read }), t);
    } catch {
      result = { status: 'error', issues: [], rows: [] };
    }
    if (pending !== job) return;
    pending = null;
    page.removeEventListener('pagehide', discard);
    if (state.view === 'epic' && state.epic === job && state.info.readPage === job.read.page) set({ epic: result });
  }

  const blocked = () => state.busy || state.updating || state.modal || state.popover;
  function refresh() {
    if (!blocked() && state.view === 'epic') return start();
  }
  function open() {
    if (blocked() || !leave()) return;
    const ready = start();
    $('#epic-report h1')?.focus({ preventScroll: true });
    return ready;
  }

  function game(row) {
    const version = row.version == null ? t.noVersion : t.version(row.version);
    return `<li class="epic-row">
      <div><h2 class="epic-title"><bdi>${esc(row.title)}</bdi></h2>
        <div class="epic-meta"><span>${t.source(row.source)}</span><span class="epic-version">${esc(version)}</span></div>
        ${row.incomplete ? `<strong class="epic-pending">${t.incomplete}</strong>` : ''}</div>
      <div class="epic-reason"><strong>${t.groups[row.group]}</strong><p>${t.reasons[row.reason]}</p></div>
    </li>`;
  }

  function content(report) {
    const { status, rows, issues } = report;
    if (status === 'loading') return `<div id="epic-status">${loadingBlock(t.loading)}</div>`;
    const heading = status === 'complete' ? t.count(rows.length) : t[status];
    const warning = status === 'partial' || status === 'error';
    const details = issues.length ? `<ul class="epic-issues">${issues.map(i =>
      `<li class="epic-issue">${t.issue(i.source, t.issues[i.reason])}</li>`).join('')}</ul>` : '';
    return `<div id="epic-status" role="${status === 'error' ? 'alert' : 'status'}" class="${warning ? 'epic-warning' : ''}">
      <strong>${heading}</strong>${status === 'partial' && rows.length ? ' ' + t.count(rows.length) : ''}
    </div>${details}
    ${rows.length ? `<ul class="epic-list" aria-label="${t.games}">${rows.map(game).join('')}</ul>` : ''}`;
  }

  function view() {
    const report = state.epic;
    const label = report.status === 'error' ? t.retry : t.refresh;
    return { html: `<section class="col" id="epic-report" data-status="${report.status}" aria-labelledby="epic-heading">
      <button class="link back" id="epic-back" data-act="home">${ic('\uE76B')} ${S.allPrograms}</button>
      <div class="head"><div><h1 class="display" id="epic-heading" tabindex="-1">${t.title}</h1>
        <p class="subtitle">${t.scope}</p></div>
        <button class="btn secondary" id="epic-refresh" data-act="epic-refresh" aria-keyshortcuts="F5">${ic('\uE72C')} ${label}</button></div>
      ${content(report)}
    </section>`, bar: '' };
  }

  return { actions: { 'epic-open': open, 'epic-refresh': refresh }, refresh, view, discard };
}
