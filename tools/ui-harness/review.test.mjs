// Run with node --test tools/ui-harness/review.test.mjs. No browser, filesystem scan or native operations.
import test from 'node:test';
import assert from 'node:assert/strict';
import { reviewChoices, reviewSelection, reviewSize, recoveryMethod } from '../../ui/review.js';

const file = (id, extra = {}) => ({
  id, target: { type: 'path', path: id }, ident: { type: 'file' }, size: 12, selected: true, ...extra,
});
const sample = [
  file('documents', { data: true }),
  file('lib', { together: 'package' }),
  file('other-drive', { noCopy: true }),
  file('registration', { together: 'package' }),
  file('far-trace', { selected: false }),
  file('blocked-parent', { blocked: true, selected: false }),
];
const flags = {
  tickable: (c) => !c.disabled,
  data: (c) => c.data,
  rights: (c) => c.needsRights,
  lifted: (c) => c.blocked,
  system: (c) => ['service', 'task'].includes(c.target.type),
  revert: (c) => c.target.type === 'regRevert',
};
const selection = (rows, show = () => true) =>
  reviewSelection(reviewChoices(rows), new Set(rows.filter((c) => c.selected).map((c) => c.id)), flags, show);

test('one visible choice, two hidden, four submitted IDs in plan order', () => {
  const { chosen, ids, unblock, hidden, counts, size, visible } = selection(sample, (choice) => choice.some(flags.data));
  assert.equal(chosen.length, 3);
  assert.equal(hidden, 2);
  assert.deepEqual(visible.map(([c]) => c.id), ['documents']);
  assert.deepEqual(ids, ['documents', 'lib', 'other-drive', 'registration']);
  assert.deepEqual(unblock, []);
  assert.equal(counts.quarantine, 2);
  assert.equal(counts.backup, 0);
  assert.equal(counts.permanent, 1);
  assert.equal(counts.data, 1);
  assert.deepEqual(size, { bytes: 48, unknown: 0 });
});

test('a mixed record counts once, including when several warnings overlap', () => {
  const mix = [file('a', { together: 'c', data: true, needsRights: true }),
    file('b', { together: 'c', noCopy: true, blocked: true, data: true, needsRights: true })];
  const { counts, ids, unblock } = selection(mix);
  assert.deepEqual(mix.map(recoveryMethod), ['quarantine', 'permanent']);
  assert.deepEqual(ids, ['a', 'b']);
  assert.deepEqual(unblock, ['b']);
  assert.deepEqual(counts, { quarantine: 0, backup: 0, permanent: 1, data: 1, rights: 1, lifted: 1, system: 0, revert: 0 });
});

test('a disabled member or a partial selection never submits a split record', () => {
  const a = file('lib', { together: 'x' });
  for (const extra of [{ disabled: true }, { selected: false }]) {
    const b = file('meta', { together: 'x', ...extra });
    assert.deepEqual(selection([a, b]).ids, []);
    assert.deepEqual(selection([b, a]).ids, []);
  }
  assert.equal(selection(sample.map((c) => ({ ...c, selected: false }))).chosen.length, 0);
});

test('zero is known, unreadable and truncated paths have no reliable size, settings are not files', () => {
  const rows = [
    file('zero', { size: 0 }), file('miss', { size: null }), file('gone', { ident: { type: 'none' } }),
    file('partial', { blocks: [{ code: 'tooLarge' }] }),
    file('task', { target: { type: 'task' } }), file('setting', { target: { type: 'regRevert' } }),
  ];
  assert.deepEqual(reviewSize(rows), { bytes: 0, unknown: 3 });
  const { counts } = selection(rows);
  assert.equal(counts.backup, 2);
  assert.equal(counts.revert, 1);
  assert.equal(counts.system, 1);
});
