// Structural checks for the session-local list ordering. Edge tests exercise the actual row controls.
import test from 'node:test';
import assert from 'node:assert/strict';
import { programOrder, sizeBatches } from '../../ui/programs.js';

test('one pass for size order and at most two passes including aliases for all other orders', () => {
  const p = { fullName: 'Example_1', installedPath: 'C:\\Example' };
  const pending = new Map([
    ['new', { ...p, fullName: 'Example_2' }], ['visible', p], ['moved', { ...p, installedPath: 'D:\\Example' }], ['alias', { ...p }],
  ]);
  assert.deepEqual(sizeBatches(pending, ['visible', 'visible'], false), [['visible', 'alias'], ['new', 'moved']]);
  assert.deepEqual(sizeBatches(pending, ['visible'], true), [[...pending.keys()]]);
  assert.deepEqual(sizeBatches(pending, ['missing'], false), [[...pending.keys()]]);
  assert.deepEqual(sizeBatches(new Map(), [], false), []);
});

test('ordering belongs to one reply and sort, lazy sizes only change the size order', () => {
  const list = [{ id: 'a' }, { id: 'b' }];
  const sort = { key: 'name', dir: 'asc' }, first = {}, later = { a: 10 };
  let reads = 0;
  const get = (sizes, apps = list) => programOrder(apps, sort, sizes, (source) => {
    reads++;
    return [...source];
  });
  const a = get(first);
  assert.equal(get(later), a);
  assert.equal(reads, 1);
  sort.dir = 'desc';
  assert.notEqual(get(later), a);
  sort.key = 'size';
  const b = get(first);
  assert.equal(get(first), b);
  assert.notEqual(get(later), b);
  assert.equal(reads, 4);
  const updated = [{ id: 'a', displayName: 'New' }, list[1]];
  assert.equal(get(later, updated)[0], updated[0]);
  assert.equal(reads, 5);
});

test('filtering a stable order preserves ties when a search narrows and widens again', () => {
  const order = new Intl.Collator('ru', { numeric: true, sensitivity: 'base' });
  const list = ['Ёж 2', 'Еж 02', 'Æ 1', 'A 10', 'А 1', 'Еж 2', 'a 2', 'A 02'].map((displayName, id) => ({ displayName, id }));
  for (const dir of ['asc', 'desc']) {
    const sort = (items) => [...items].sort((a, b) => (dir === 'asc' ? 1 : -1) * order.compare(a.displayName, b.displayName));
    const sorted = programOrder(list, { key: 'name', dir }, {}, sort);
    for (const query of ['2', 'е', 'a', '1', '0', '']) {
      const match = (row) => row.displayName.toLowerCase().includes(query);
      assert.deepEqual(sorted.filter(match), sort(list.filter(match)));
    }
  }
});
