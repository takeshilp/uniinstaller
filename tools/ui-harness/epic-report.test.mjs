import test from 'node:test';
import assert from 'node:assert/strict';
import { getEventListeners } from 'node:events';
import { checkEpicReport, createEpicReport } from '../../ui/epic-report.js';
import { S } from '../../ui/strings.js';

const row = { source: 1, title: 'Sample Game', version: 'v1.20', incomplete: false, group: 'clientOnly', reason: 'noIndependentLibrary' };
const complete = (extra = {}) => ({ status: 'complete', rows: [{ ...row, ...extra }], issues: [] });
const problem = (reason, source = null) => ({ status: 'partial', rows: [], issues: [{ source, reason }] });
const shape = data => checkEpicReport(data, S.epic);
const esc = s => String(s).replace(/[&<>"']/g, c => '&#' + c.charCodeAt(0) + ';');

function fixture(number = 1) {
  const calls = [], pending = [], page = new EventTarget();
  const state = { info: { readPage: number }, view: 'list', pick: new Set(['test']), apps: [{ name: 'placeholder' }] };
  const set = patch => Object.assign(state, patch);
  const invoke = async (name, args) => {
    calls.push({ name, args });
    if (name === 'epic_report') return new Promise((resolve, reject) => pending.push({ resolve, reject }));
    assert.equal(name, 'epic_report_cancel');
  };
  const tool = createEpicReport({
    state, set, leave: () => !state.busy, page, invoke, readKey: seq => ({ page: state.info.readPage, seq }),
    $: () => null, esc, ic: () => '', loadingBlock: esc, S,
  });
  const html = () => tool.view().html;
  const leave = () => set({ ...tool.discard(), view: 'list' });
  return { page, state, pending, calls, html, leave, open: tool.actions['epic-open'], refresh: tool.refresh };
}

test('the only input to a manual read is the page and its own generation', async () => {
  const f = fixture(7);
  const original = [f.state.pick, f.state.apps];
  f.refresh();
  for (const key of ['busy', 'modal', 'updating', 'popover']) {
    f.state[key] = true;
    f.open();
    f.state[key] = false;
  }
  assert.deepEqual(f.calls, []);
  const ready = f.open();
  assert.match(f.html(), /data-status="loading"/);
  assert.deepEqual(f.calls, [{ name: 'epic_report', args: { read: { page: 7, seq: 1 } } }]);
  f.pending[0].resolve(complete());
  await ready;
  assert.match(f.html(), /Sample Game/);
  assert.deepEqual([...f.html().matchAll(/data-act="([^"]+)"/g)].map(m => m[1]), ['home', 'epic-refresh']);
  assert.doesNotMatch(f.html(), /data-id|<input|<form|href=|\bon\w+=/);
  assert.equal(getEventListeners(f.page, 'pagehide').length, 0);
  f.leave();
  assert.equal(f.calls.length, 1);
  assert.deepEqual([f.state.pick, f.state.apps], original);
  assert.equal(f.state.epic, null);
});

test('superseding, leaving and reopening never publish a stale result or revive an action', async () => {
  const f = fixture();
  const stale = f.open(), active = f.refresh();
  assert.equal(getEventListeners(f.page, 'pagehide').length, 1);
  f.pending[1].resolve(complete({ title: 'New Game' }));
  await active;
  f.pending[0].resolve(complete({ title: 'Old Game' }));
  await stale;
  assert.match(f.html(), /New Game/);
  assert.doesNotMatch(f.html(), /Old Game/);
  const leaving = f.refresh();
  f.leave();
  const reopened = f.open();
  f.pending[2].reject(Error('private path'));
  await leaving;
  assert.match(f.html(), /data-status="loading"/);
  f.pending[3].resolve({ status: 'absent', rows: [], issues: [] });
  await reopened;
  assert.match(f.html(), /data-status="absent"/);
  assert.deepEqual(f.calls.map(c => [c.name, c.args.read.seq]), [
    ['epic_report', 1], ['epic_report_cancel', 1], ['epic_report', 2],
    ['epic_report', 3], ['epic_report_cancel', 3], ['epic_report', 4],
  ]);
  assert.equal(getEventListeners(f.page, 'pagehide').length, 0);
});

test('separate windows ignore page changes and pagehide cancels precisely one pending read', async () => {
  const a = fixture(3), b = fixture(4);
  const old = a.open(), live = b.open();
  a.state.info.readPage++;
  a.pending[0].resolve(complete({ title: 'Stale' }));
  await old;
  assert.doesNotMatch(a.html(), /Stale/);
  assert.equal(getEventListeners(a.page, 'pagehide').length, 0);
  const hidden = a.refresh();
  a.page.dispatchEvent(new Event('pagehide'));
  a.page.dispatchEvent(new Event('pagehide'));
  a.pending[1].resolve(complete({ title: 'Hidden' }));
  b.pending[0].resolve(complete({ title: 'Visible' }));
  await Promise.all([hidden, live]);
  assert.doesNotMatch(a.html(), /Hidden/);
  assert.match(b.html(), /Visible/);
  assert.deepEqual(a.calls.at(-1), { name: 'epic_report_cancel', args: { read: { page: 4, seq: 2 } } });
  assert.equal(a.calls.length, 3);
  assert.equal(b.calls.length, 1);
  assert.equal(getEventListeners(a.page, 'pagehide').length, 0);
});

test('all fixed issues and association limits remain visible without hidden fields', async () => {
  const f = fixture();
  for (const reason of Object.keys(S.epic.issues)) {
    const ready = f.state.epic ? f.refresh() : f.open();
    f.pending.at(-1).resolve(problem(reason));
    await ready;
    assert.ok(f.html().includes(S.epic.issues[reason]));
    assert.doesNotMatch(f.html(), /class="epic-row"|data-status="empty"/);
  }
  const game = { ...row, title: 'Я'.repeat(64), version: null, reason: 'conflictingManifests', group: 'ambiguous', incomplete: true };
  const ready = f.refresh();
  f.pending.at(-1).resolve({ status: 'partial', rows: [game], issues: [{ source: 2, reason: 'corrupt' }] });
  await ready;
  for (const text of [game.title, S.epic.noVersion, S.epic.incomplete, S.epic.reasons[game.reason], S.epic.issue(2, S.epic.issues.corrupt)]) assert.ok(f.html().includes(text));
  assert.equal(shape(complete({ version: '++Build-23' })).status, 'complete');
  assert.equal(shape({ status: 'empty', rows: [], issues: [] }).status, 'empty');
  const many = Array.from({ length: 512 }, (_, i) => ({ ...row, source: i + 1 }));
  assert.equal(shape({ status: 'complete', rows: many, issues: [] }).rows.length, 512);
});

test('malformed, hostile, contradictory and oversized replies cannot become a report', () => {
  for (const data of [
    null, 'raw', {}, { ...complete(), private: 'path' }, { ...complete(), status: 'unknown' },
    { ...complete(), status: 'empty' }, { ...complete(), status: 'partial' }, { ...complete(), rows: [] },
    { ...complete(), rows: [row, row] }, { ...complete(), issues: [{ source: 1, reason: 'changed' }] },
    complete({ source: 513 }), complete({ source: -1 }), complete({ title: 'Я'.repeat(65) }),
    complete({ title: '<img src=x>' }), complete({ title: 'zero\u202econtrol' }), complete({ version: 'https://private' }),
    complete({ identity: 'private' }), complete({ group: 'confirmed', reason: 'matched' }),
    complete({ reason: 'constructor' }), complete({ group: 'ambiguous' }), complete({ incomplete: 'yes' }),
    complete({ group: 'incomplete', reason: 'desktopUnavailable' }), problem('private'), problem('__proto__'),
    { ...problem('corrupt', 1), rows: [row] }, { ...problem('timeLimit'), issues: Array(516).fill({ source: null, reason: 'timeLimit' }) },
  ]) assert.throws(() => shape(data));
});

test('errors and rejected replies expose no details and only a fresh read can recover', async () => {
  const f = fixture();
  const first = f.open();
  f.pending[0].reject('C:\\private\\id.token');
  await first;
  assert.match(f.html(), /role="alert"/);
  assert.doesNotMatch(f.html(), /private|token|data-status="empty"/);
  const second = f.refresh();
  f.pending[1].resolve(complete({ title: '<img id=private>' }));
  await second;
  assert.match(f.html(), /data-status="error"/);
  assert.doesNotMatch(f.html(), /private|img/);
  const next = f.refresh();
  f.pending[2].resolve(complete());
  await next;
  assert.match(f.html(), /data-status="complete"/);
  assert.equal(f.calls.filter(c => c.name !== 'epic_report').length, 0);
});
