import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { S, nativeStartup } from '../../ui/strings.js';

const read = path => readFileSync(new URL('../../' + path, import.meta.url), 'utf8');

test('the first paint, native startup and Explorer agree on the application name', () => {
  const config = JSON.parse(read('src-tauri/tauri.conf.json'));
  assert.equal(S.appName, 'Uninstaller');
  assert.equal(config.productName, S.appName);
  assert.equal(config.app.windows[0].title, S.appName);
  const html = read('ui/index.html');
  assert.ok(html.includes('<title>Uninstaller</title>'));
  assert.match(html, /class="appname"[^>]*>Uninstaller<\/span>/);
  assert.ok(nativeStartup.WEBVIEW_MISSING.startsWith(S.appName + ' '));
  assert.ok(S.menuOn.includes('Удалить через ' + S.appName));
});

test('legacy journal and helper messages still have the same localized explanation', () => {
  for (const [table, legacy] of [
    [S.errors, 'refusing to uninstall Uniinstaller itself'],
    [S.errors, 'another Uniinstaller window is working on this operation; try again when it finishes'],
    [S.errors, 'debug build: Uniinstaller never asks for administrator rights'],
    [S.statusDetail, 'the removal was interrupted; Uniinstaller checks it at the next start'],
  ]) {
    assert.match(table[legacy], /[а-я]/i);
    assert.doesNotMatch(table[legacy], /Uniinstaller/);
    assert.equal(table[legacy], table[legacy.replace('Uniinstaller', 'Uninstaller')]);
    assert.equal(table[legacy + ' '], undefined);
  }
});
