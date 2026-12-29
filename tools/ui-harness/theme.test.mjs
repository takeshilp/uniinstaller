import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

const read = file => readFileSync(new URL('../../ui/' + file, import.meta.url), 'utf8');
// Only parser-blocking code that runs before the first stylesheet can choose the initial palette.
const head = read('index.html').split('<link rel="stylesheet"', 1)[0];
const scripts = [...head.matchAll(/<script src="([a-z0-9-]+\.js)"><\/script>/g)].map(([, file]) => read(file));

function firstTheme(saved, systemDark, blocked = false) {
  const documentElement = { dataset: {} }, writes = [];
  const localStorage = {
    getItem(key) { if (blocked) throw Error('unavailable'); return key === 'uni-theme' ? saved : null; },
    setItem(key, value) { if (blocked) throw Error('unavailable'); writes.push([key, value]); },
  };
  const page = { document: { documentElement }, localStorage, matchMedia: () => ({ matches: systemDark }) };
  for (const script of scripts) runInNewContext(script, page);
  return [documentElement.dataset.theme, writes];
}

test('the first stylesheet sees the saved theme before any module or IPC response', () => {
  for (const theme of ['dark', 'light', 'glass']) {
    assert.deepEqual(firstTheme(theme, theme !== 'dark'), [theme, []]);
  }
});

test('missing or invalid preferences use and remember the initial Windows theme', () => {
  assert.deepEqual(firstTheme(null, true), ['dark', [['uni-theme', 'dark']]]);
  assert.deepEqual(firstTheme('junk', false), ['light', [['uni-theme', 'light']]]);
  assert.deepEqual(firstTheme(null, true, true), ['dark', []]);
});
