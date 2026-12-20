// Read-only calculations shared by the result dialog and History.
import test from 'node:test';
import assert from 'node:assert/strict';
import { backupWindow, historyMatches, checkedSelection } from '../../ui/recovery.js';

const day = 86400000;
const origin = 1800000000000;
const op = { id: 'op-37', appName: 'Alpha', hasBackup: true, retentionFromMs: origin };
const own = { effective: { days: 30, autoDelete: true } };
const other = { effective: { days: 90, autoDelete: true } };

test('only the effective policy of the operation store sets the expiry', () => {
  const bk = { own, other };
  const time = (t, elevated = false) => backupWindow(op, bk, elevated, t);
  const boundary = origin + 30 * day;
  assert.equal(time(boundary).due, false);
  assert.equal(time(boundary + 1).due, true);
  assert.equal(time(boundary - 7 * day).soon, true);
  assert.equal(time(boundary - 7 * day - 1).soon, false);
  assert.equal(time(boundary, true).at, origin + 90 * day);
  assert.equal(backupWindow({ ...op, protected: true }, bk, false, origin).days, 90);
  assert.equal(backupWindow({ ...op, protected: true }, bk, true, origin).days, 30);
});

test('missing metadata, an interrupted operation, invalid dates and disabled retention never predict a sweep', () => {
  const off = { ...own, effective: { days: 30, autoDelete: false } };
  assert.equal(backupWindow(op, { own: off }, false, origin).off, true);
  assert.equal(backupWindow(op, null, false, origin).unknown, true);
  for (const retentionFromMs of [null, undefined, Number.MAX_SAFE_INTEGER]) {
    const w = backupWindow({ ...op, retentionFromMs }, { own }, false, origin);
    assert.ok(!w?.at && !w?.due && !w?.soon);
  }
  for (const record of [{ ...op, backupDeleted: 5 }, { ...op, hasBackup: false }]) assert.equal(backupWindow(record, { own }, false, origin), null);
});

test('search, store and warning filters intersect and include incomplete stores', () => {
  const h = { type: 'ok', op: { ...op, recovery: { permanent: 1, missing: 2 } } };
  assert.equal(historyMatches(h, 'alpha', 'user', 'permanent'), true);
  assert.equal(historyMatches(h, 'op-37', 'protected', 'permanent'), false);
  assert.equal(historyMatches(h, 'op-3', 'all', 'expiring', { soon: true }), true);
  assert.ok(!historyMatches(h, '', 'all', 'interrupted'));
  assert.ok(historyMatches({ type: 'unavailable', protected: true }, '', 'protected', 'unreadable'));
  assert.ok(historyMatches({ type: 'broken', id: 'op-5' }, '5', 'user', 'unreadable'));
  assert.ok(!historyMatches({ type: 'upgrade', up: { name: 'Alpha' } }, '', 'all', 'partial'));
});

const items = ['file', 'dir', 'task', 'exe'].map((candidateId, k) => ({ candidateId, atMs: k + 1, quarantine: 'q' }));
const snapshot = { ...op, items };
const row = (id, atMs, state = 'ready') => ({ id, atMs, state, reason: 'clear' });
const needs = [{ from: 'file', to: 'dir' }];
const uses = [{ from: 'task', to: 'exe' }];
const sample = { needs, uses, rows: [row('file', 1, 'conflict'), row('dir', 2), row('task', 3)] };

test('a ready parent is not an implicit request when its child conflicts', () => {
  const c = checkedSelection(snapshot, ['file', 'task'], sample);
  assert.deepEqual(c.ready, ['task']);
  assert.deepEqual(c.needs, needs);
  assert.deepEqual(c.uses, uses);
});

test('a missing, duplicate, superseded or unrequested record cannot authorize a restore', () => {
  const ready = sample.rows;
  for (const rows of [[], ready.slice(1), [...ready, ready[0]], [...ready, row('exe', 4)], [ready[0], row('dir', 22), ready[2]], [ready[0], ready[1], row('task', 3, 'maybe')]]) {
    assert.equal(checkedSelection(snapshot, ['file', 'task'], { ...sample, rows }), null);
  }
  for (const extra of [{ noCopy: {} }, { restore: 'restored' }, { atMs: 111 }]) {
    const operation = { ...snapshot, items: [{ ...items[0], ...extra }, ...items.slice(1)] };
    assert.equal(checkedSelection(operation, ['file', 'task'], sample), null);
  }
  assert.equal(checkedSelection(snapshot, ['file', 'task'], { ...sample, uses: [{ from: 'task', to: 'unknown' }] }), null);
  assert.equal(checkedSelection(snapshot, ['file', 'task'], null), null);
});

test('volume backups recheck without a client-supplied path, old D2 and stale stamps are rejected', () => {
  const item = { candidateId: 'disk', atMs: 21, volumeBackup: { slot: 'private' } };
  const operation = { ...op, items: [item] };
  const result = { needs: [], uses: [], rows: [{ id: 'disk', atMs: 21, state: 'unavailable', reason: 'volumeOffline' }] };
  assert.deepEqual(checkedSelection(operation, ['disk'], result).ready, []);
  result.rows[0] = row('disk', 21);
  assert.deepEqual(checkedSelection(operation, ['disk'], result).ready, ['disk']);
  for (const change of [{ atMs: 22 }, { volumeBackup: null }, { noCopy: {} }, { restore: 'restored' }]) {
    assert.equal(checkedSelection({ ...operation, items: [{ ...item, ...change }] }, ['disk'], result), null);
  }
});
