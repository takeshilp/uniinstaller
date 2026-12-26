// Local named views must have no authority over the inventory, selections, or confirmation dialogs.
import test from 'node:test';
import assert from 'node:assert/strict';
import { defaultFilters, parseViews, programPredicate, viewRecord } from '../../ui/filters.js';

const row = (id, fields = {}) => ({ id, displayName: 'Bridge', publisher: 'Books', ...fields });
const today = new Date(2024, 2, 11, 23, 59);
function ids(apps, options, gone = {}, date = today) {
  const predicate = programPredicate(apps, { ...defaultFilters(), ...options }, (a) => a.bytes, gone, date);
  return apps.filter(predicate).map((a) => a.id);
}

test('relative age is inclusive of today, calendar based, and recalculated on a later run', () => {
  const apps = ['20240311', '20240305', '20240304', '20240229', '20240230', '20240312', null, '', '2024-03-10', '20231301', '20240300']
    .map((installDate, i) => row(i, { installDate }));
  assert.deepEqual(ids(apps, { age: '7' }), [0, 1]);
  assert.deepEqual(ids(apps, { age: '30' }), [0, 1, 2, 3]);
  assert.deepEqual(ids(apps, { age: 'unknown' }), [4, 5, 6, 7, 8, 9, 10]);
  assert.deepEqual(ids(apps, { age: '7' }, {}, new Date(2024, 2, 12)), [0, 5]);
});

test('a size threshold never includes missing sizes, zero is known, pending measurements can change the answer', () => {
  const apps = [null, undefined, -1, NaN, 0, 100 * 1024 ** 2, 1024 ** 3 - 1, 1024 ** 3, 10 * 1024 ** 3].map((bytes, i) => row(i, { bytes }));
  assert.deepEqual(ids(apps, { size: 'unknown' }), [0, 1, 2, 3]);
  assert.deepEqual(ids(apps, { size: '100m' }), [5, 6, 7, 8]);
  assert.deepEqual(ids(apps, { size: '1g' }), [7, 8]);
  assert.deepEqual(ids(apps, { size: '10g' }), [8]);
  apps[0].bytes = 1024 ** 3;
  assert.deepEqual(ids(apps, { size: '1g' }), [0, 7, 8]);
});

test('version matches need different versions and a shared publisher or package identity', () => {
  const apps = [
    row(0, { displayVersion: '1.0' }), row(1, { displayVersion: '1.0' }), row(2, { displayVersion: '2.0', publisher: 'Other' }),
    row(3), row(4, { displayVersion: '2.0', publisher: null }), row(5, { displayVersion: '3.0', publisher: null }),
    row(6, { displayVersion: '3.0', displayName: 'Bridge 2026' }),
  ];
  assert.deepEqual(ids(apps, { multiple: true }), []);
  const next = [...apps, row(7, { displayName: ' BRIDGE   v2.0 ', displayVersion: '2.0', publisher: ' BOOKS ' }),
    row(8, { package: { familyName: 'First', version: '1.2' } }),
    row(9, { displayName: 'Another display name', package: { familyName: 'first', version: '1.3' } }),
    row(10, { package: { familyName: 'second', version: '1.4' } }),
    row(11, { manager: { kind: 'scoop', id: 'tool', version: '1' } }),
    row(12, { manager: { kind: 'chocolatey', id: 'tool', version: '2' } }),
  ];
  assert.deepEqual(ids(next, { multiple: true }), [0, 1, 7, 8, 9]);
  assert.deepEqual(ids(next, { multiple: true, source: 'store' }), [8, 9]);
  assert.deepEqual(ids(next, { multiple: true, query: 'V2.0' }), [7]);
  assert.deepEqual(ids(apps, { multiple: true }), []);
});

test('compose existing source, framework, and search rules with positive evidence of a missing executable', () => {
  const apps = [row('constructor'), row('x', { package: { framework: true, version: '2.1', arch: 'x64' } }),
    row('y', { bytes: 1024 ** 3, manager: { kind: 'scoop' }, installDate: '20240309' }), row('z', { uninstallString: null })];
  assert.deepEqual(ids(apps, { query: 'X64 2.1', source: 'store' }), ['x']);
  assert.deepEqual(ids(apps, { source: 'programs' }), ['constructor', 'y', 'z']);
  assert.deepEqual(ids(apps, { missing: true }), []);
  const f = { query: ' books ', source: 'scoop', missing: true, age: '7', size: '1g' };
  assert.deepEqual(ids(apps, f, { y: 'gone' }), ['y']);
  assert.deepEqual(ids(apps, { ...f, size: 'unknown' }, { y: 'gone' }), []);
});

test('read and write both project onto search criteria, never ids, hidden access, ticks, or confirmations', () => {
  const filters = { ...defaultFilters(), query: '📓', missing: true, multiple: true, size: 'unknown' };
  const injected = { ...filters, appId: 'target', selected: [12], pick: [1], hiddenOk: true, showHidden: true, keepAck: true,
    modal: 'uninstall', command: 'apply', plan: { id: 'unexpected' }, constructor: 'bad' };
  const record = { name: '<img>', filters };
  assert.deepEqual(viewRecord(' <img> ', injected), record);
  assert.deepEqual(parseViews(JSON.stringify([{ ...record, filters: injected, opId: 'bad' }])), [record]);
  assert.equal(viewRecord('a', { ...filters, size: '__proto__' }), null);
  assert.equal(viewRecord('a', { ...filters, query: 'a'.repeat(513) }), null);
  assert.equal(viewRecord('a\nb', filters), null);
  assert.equal(viewRecord(' ', filters), null);
});

test('bad storage, duplicate names, invalid enums and oversized data cannot widen a saved query', () => {
  for (const raw of [null, '[]', '{}', '[[', 'null', '1', 'x'.repeat(150001)]) assert.deepEqual(parseViews(raw), []);
  const filters = defaultFilters();
  const valid = { name: 'Good', filters };
  const list = [null, 1, { name: 7 }, valid, { name: ' good  ', filters },
    ...[{ age: '1' }, { source: 'allX' }, { multiple: 1 }, { missing: 'true' }, { query: {} }]
      .map((parts, i) => ({ name: 'bad' + i, filters: { ...filters, ...parts } }))];
  assert.deepEqual(parseViews(JSON.stringify(list)), [valid]);
  assert.equal(parseViews(JSON.stringify(Array.from({ length: 60 }, (_, i) => ({ name: String(i), filters })))).length, 40);
});
