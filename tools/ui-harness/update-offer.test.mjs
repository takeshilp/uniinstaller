import test from 'node:test';
import assert from 'node:assert/strict';
import { prepareUpdateOffer, reviewUpdateOffer, updateOfferHtml } from '../../ui/update-offer.js';

const key = { page: 6, seq: 3 };
const data = { current: '0.15.0', offered: '0.15.1', notes: null, notesTruncated: false, restart: 'app', waitReason: null };
const codes = ['portable', 'helper', 'operation', 'trace', 'batch', 'restorePoint', 'otherInstance', 'unknown'];
const S = {
  later: 'Later', unknown: 'Unavailable',
  updateOffer: {
    title: 'Update', current: 'Current', offered: 'Offered', notes: 'Changes', shortNotes: 'Shortened', noNotes: 'No notes',
    restart: { app: 'App restart', system: 'System restart', unknown: 'Restart unknown' }, install: 'Install',
    wait: Object.fromEntries([...codes, 'changed', 'invalid', 'offline'].map(code => [code, 'Wait ' + code])),
  },
};
const esc = s => s.replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const render = view => updateOfferHtml(view, { S, esc });
const review = (offer, blocked) => reviewUpdateOffer(offer, offer, key, blocked);
const prepare = (extra, read = key) => prepareUpdateOffer({ ...data, ...extra }, read);

test('no offer has no controls, no notes still has a safe review and a separate confirmation', () => {
  assert.equal(prepareUpdateOffer(null, key), null);
  assert.equal(render(review(null)), '');
  const view = review(prepare());
  assert.equal(view.canInstall, true);
  const html = render(view);
  assert.match(html, /role="dialog" aria-modal="true" aria-labelledby="mt"/);
  assert.match(html, /0\.15\.0[\s\S]+0\.15\.1[\s\S]+No notes[\s\S]+App restart/);
  assert.match(html, /id="mcancel" data-act="modal-cancel">Later[\s\S]+data-act="update-confirm">Install/);
  assert.equal((html.match(/<button type="button"/g) || []).length, 2);
  assert.doesNotMatch(html, /<form|autofocus|\son\w+=|disabled/);
  assert.match(render(review(prepare({ restart: 'system' }))), /System restart/);
  assert.match(render(review(prepare({ restart: 'unknown' }))), /Restart unknown/);
});

test('markup is text, hidden direction controls are removed and long words stop at 2000 code points', () => {
  const notes = 'Текст\r\n<b>Пример</b>\r\u202eА\u202c\u200f\0\u007f\u2066Б\u2069\t�';
  const display = review(prepare({ notes, signature: 'private', downloadUrl: 'private', path: 'private' }));
  assert.equal(display.notes, 'Текст\n<b>Пример</b>\nАБ �');
  assert.match(render(display), /&lt;b&gt;Пример&lt;\/b&gt;/);
  assert.doesNotMatch(JSON.stringify(display), /private/);
  const attack = '<img src="bad" onerror="run()"><button>Go</button>&';
  const markup = render(review(prepare({ notes: attack })));
  assert.ok(markup.includes(esc(attack)));
  assert.doesNotMatch(markup, /<img|<button>|<script|<a /);
  const exact = 'я'.repeat(1999) + '🚀';
  assert.equal(prepare({ notes: exact + '\u061c' }).notesTruncated, false);
  const long = prepare({ notes: exact + 'ё'.repeat(10000) });
  assert.equal(long.notes, exact);
  assert.equal(long.notesTruncated, true);
  assert.match(render(review(long)), /Shortened/);
  assert.match(render(review(prepare({ notes: 'short', notesTruncated: true }))), /Shortened/);
});

test('each native or live blocker disables confirmation with a localized reason', () => {
  const ready = prepare();
  for (const code of [...codes, 'offline', 'constructor', '__proto__', 'private', false, 0, '']) {
    const expected = codes.includes(code) || code === 'offline' ? code : 'unknown';
    const views = [review(ready, code)];
    if (code !== 'offline') views.push(review(prepare({ waitReason: code })));
    for (const view of views) {
      assert.equal(view.canInstall, false);
      assert.equal(view.reason, expected);
      const html = render(view);
      assert.ok(html.includes('Wait ' + expected));
      assert.match(html, /data-act="update-confirm" disabled/);
      assert.doesNotMatch(html, /private|__proto__|constructor/);
    }
  }
});

test('incomplete information and invalid keys cannot arm the action', () => {
  for (const field of Object.keys(data)) {
    const view = review(prepare({ [field]: undefined }));
    assert.equal(view.canInstall, false, field);
    assert.match(render(view), /Wait (invalid|unknown)/);
  }
  for (const extra of [{ current: null }, { offered: '0.15.0' }, { offered: '<bad>' }, { notes: [] },
    { restart: 'unexpected' }, { notesTruncated: 1 }, { notesTruncated: true }, { offered: '1.2.3-..' }]) {
    assert.equal(review(prepare(extra)).canInstall, false);
  }
  assert.match(render(review(prepare({ offered: null }))), /Unavailable/);
  assert.equal(review(prepare({ offered: '1.2.3-beta.1+build.9' })).canInstall, true);
  for (const bad of [0, -1, 0.5, '2', null, undefined, Infinity, 2 ** 53]) {
    for (const read of [{ ...key, page: bad }, { ...key, seq: bad }]) {
      const shown = prepare({}, read);
      assert.equal(reviewUpdateOffer(shown, shown, read).canInstall, false);
    }
  }
});

test('recheck, withdrawal or reload invalidates a review even for an identical version', () => {
  const read = { ...key }, source = { ...data };
  const shown = prepareUpdateOffer(source, read);
  read.page++;
  source.offered = '9.0.0';
  assert.deepEqual(shown.read, key);
  assert.equal(shown.offered, data.offered);
  assert.ok(Object.isFrozen(shown) && Object.isFrozen(shown.read));
  for (const [current, active] of [[null, key], [prepare(), key], [prepare({ offered: '3.0.0' }), key],
    [prepare({ notes: 'new' }), key], [shown, read], [shown, { ...key, seq: 4 }], [shown, null]]) {
    const view = reviewUpdateOffer(shown, current, active);
    assert.equal(view.reason, 'changed');
    assert.equal(view.canInstall, false);
    assert.equal(view.offered, data.offered);
    assert.match(render(view), /data-act="update-confirm" disabled/);
  }
});
