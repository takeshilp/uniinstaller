import test from 'node:test';
import assert from 'node:assert/strict';
import { startUpdateProgress, advanceUpdate, refuseUpdate, progressMarkup } from '../../ui/update-progress.js';

const start = () => startUpdateProgress({ page: 4, seq: 2 });
const event = (seq, phase, more) => ({ page: 4, attempt: 2, seq, phase, errorCode: null, ...more });
const chunk = (seq, received, total) => event(seq, 'download', { received, total });

test('an offered request is the only source of the attempt and page', () => {
  for (const bad of [0, -1, 0.5, '2', undefined, Infinity, 2 ** 53]) {
    assert.equal(startUpdateProgress({ page: 4, seq: bad }), null);
    assert.equal(startUpdateProgress({ page: bad, seq: 2 }), null);
    assert.equal(advanceUpdate(null, chunk(1, 1, 2)), null);
  }
  const current = Object.freeze(advanceUpdate(start(), chunk(2, 1, 2)));
  for (const late of [null, chunk(1, 2, 2), chunk(2, 2, 2), chunk('3', 2, 2), chunk(2 ** 53, 2, 2),
    event(4, 'installing', { page: 3 }), event(3, 'failed', { attempt: 1 }), event(3, 'checking'),
    event(3, 'ready'), event(3, 'success'), event(3, 'download', { errorCode: 'UPDATE_VERIFY' })]) {
    assert.equal(advanceUpdate(current, late), current);
  }
  const reload = startUpdateProgress({ page: 5, seq: 2 });
  assert.equal(advanceUpdate(reload, event(4, 'installing')), reload);
});

test('one thousand chunks can finish the download but never complete installation', () => {
  let state = start();
  const live = [];
  for (let i = 1; i <= 1000; i++) {
    const next = advanceUpdate(state, chunk(i, i, 1000));
    if (next.phase !== state.phase) live.push(next.phase);
    assert.equal(next.received, i);
    assert.ok(next.percent >= 0 && next.percent <= 100);
    assert.equal(next.retry, false);
    state = next;
  }
  assert.deepEqual(live, ['download']);
  assert.equal(state.percent, 100);
  assert.equal(state.phase, 'download');
  for (const phase of ['verifying', 'preparingInstall', 'installing']) {
    state = advanceUpdate(state, event(state.seq + 1, phase));
    assert.equal(state.phase, phase);
    assert.equal(state.percent, null);
    assert.equal(advanceUpdate(state, chunk(state.seq + 1, 1000, 1000)), state);
  }
  assert.equal(advanceUpdate(state, event(state.seq + 1, 'failed')).retry, false);
  assert.doesNotMatch(progressMarkup, /button|onclick|aria-valuenow/);
  assert.match(progressMarkup, /role="status"[^>]*><\/span>/);
  assert.match(progressMarkup, /progress [^>]+aria-labelledby="update-phase"/);
});

test('do not manufacture a percentage for an invalid, missing, or changing length', () => {
  const max = Number.MAX_SAFE_INTEGER;
  for (const total of [undefined, null, NaN, 0, '10', -2, 0.1, max + 1, 4]) {
    const first = advanceUpdate(start(), chunk(1, 5, total));
    assert.equal(first.percent, null);
    assert.equal(first.received, 5);
    assert.equal(advanceUpdate(first, chunk(2, 6, 10)).percent, null);
  }
  const known = advanceUpdate(start(), chunk(1, 5, 10));
  assert.equal(known.percent, 50);
  for (const received of [null, -1, 4, max + 1, Infinity, NaN, '6', 0.5]) {
    const bad = advanceUpdate(known, chunk(2, received, 10));
    assert.equal(bad.received, 5);
    assert.equal(bad.percent, null);
    assert.equal(advanceUpdate(bad, chunk(3, 10, 10)).percent, null);
  }
  for (const inconsistent of [chunk(2, 10, 20), chunk(2, 11, 10), chunk(2, 6, null)]) {
    const changed = advanceUpdate(known, inconsistent);
    assert.equal(changed.percent, null);
    assert.equal(changed.received, inconsistent.received);
  }
  assert.equal(advanceUpdate(start(), chunk(1, max - 1, max)).percent, 99);
  assert.equal(advanceUpdate(start(), chunk(1, 0, 10)).percent, 0);
});

test('percentage floors exactly at decimal boundaries without leaking BigInts into the UI', () => {
  const max = Number.MAX_SAFE_INTEGER;
  for (const [received, total, expected] of [
    [29_000_000, 100_000_000, 29], [57_000_000, 100_000_000, 57], [58_000_000, 100_000_000, 58],
    [900_719_925_474_099, max, 9], [900_719_925_474_100, max, 10],
    [8_917_127_262_193_581, max, 98], [max - 1, max, 99], [max, max, 100],
  ]) {
    const result = advanceUpdate(start(), chunk(1, received, total));
    assert.equal(result.percent, expected);
    assert.deepEqual(JSON.parse(JSON.stringify(result)), result);
  }
  for (const bad of [1n, Symbol(), {}, NaN, max + 1]) {
    assert.equal(advanceUpdate(start(), chunk(1, bad, max)).percent, null);
    assert.equal(advanceUpdate(start(), chunk(1, 0, bad)).percent, null);
  }
});

test('a rejected command cannot replace a terminal reason or allow a retry after hand-off', () => {
  const failed = advanceUpdate(start(), event(1, 'failed', { errorCode: 'UPDATE_VERIFY' }));
  assert.equal(refuseUpdate(failed, 'UPDATE_DOWNLOAD'), failed);
  const handed = advanceUpdate(start(), event(Number.MAX_SAFE_INTEGER, 'installing'));
  for (const code of ['UPDATE_INSTALL', 'UPDATE_DOWNLOAD', 'helper', 'private', null]) {
    assert.equal(refuseUpdate(handed, code).retry, false);
  }
  assert.equal(refuseUpdate(start(), { message: 'private' }).errorCode, 'unknown');
  assert.equal(refuseUpdate(start(), 'UPDATE_INSTALL').retry, false);
});

test('a late success after cancellation or failure cannot continue or re-arm the old attempt', () => {
  const full = advanceUpdate(start(), chunk(1, 99, 99));
  for (const [phase, errorCode] of [['blocked', 'batch'], ['failed', 'UPDATE_CANCELLED'],
    ['failed', 'UPDATE_VERIFY'], ['failed', 'UPDATE_DOWNLOAD'], ['failed', 'UPDATE_CHANGED']]) {
    const ended = advanceUpdate(full, event(2, phase, { errorCode }));
    assert.equal(ended.retry, true);
    assert.equal(ended.errorCode, errorCode);
    assert.equal(ended.percent, null);
    assert.equal(advanceUpdate(ended, event(3, 'installing')), ended);
    const fresh = startUpdateProgress({ page: 4, seq: 3 });
    assert.equal(advanceUpdate(fresh, event(3, 'installing')), fresh);
    assert.equal(fresh.received, 0);
    assert.equal(fresh.phase, 'checking');
  }
  const unsafe = advanceUpdate(full, event(2, 'failed', { errorCode: 'private value', text: 'private value' }));
  assert.equal(unsafe.errorCode, 'unknown');
  assert.ok(!JSON.stringify(unsafe).includes('private value'));
  for (const errorCode of ['UPDATE_INSTALL', 'portable']) {
    assert.equal(advanceUpdate(start(), event(1, 'failed', { errorCode })).retry, false);
  }
});
