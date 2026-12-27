// Node measures pure calculations. --webview adds an isolated, read-only Tauri window.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { backupWindow, historyMatches } from '../../ui/recovery.js';

const root = resolve(import.meta.dirname, '../..');
const stats = values => {
  const sorted = [...values].sort((a, b) => a - b);
  const at = p => +sorted[Math.ceil(p * sorted.length) - 1].toFixed(3);
  return { n: values.length, median: at(.5), p90: at(.9), max: at(1) };
};

function calculations() {
  const now = 1800000000000;
  const policy = { effective: { days: 30, autoDelete: true } };
  const settings = { own: policy, other: policy };
  const groups = [100, 1000].map(n => ({
    rows: Array.from({ length: n }, (_, j) => ({ type: 'ok', op: {
      id: 'op-' + (n - j), protected: j % 2 === 0, appName: 'Fixture', hasBackup: true,
      retentionFromMs: now - (j % 4 ? 1 : 29) * 86400000,
    } })), samples: [],
  }));
  for (let i = -1; i < 10; i++) {
    for (const { rows, samples } of i % 2 ? [...groups].reverse() : groups) {
      const t = performance.now();
      const hits = rows.filter(h => historyMatches(h, 'fixture', 'protected', 'expiring',
        backupWindow(h.op, settings, false, now)));
      if (i >= 0) samples.push(performance.now() - t);
      assert.deepEqual(hits, rows.filter((_, n) => n % 4 === 0));
    }
  }
  for (const { rows, samples } of groups) console.log('Node filter only, ms', rows.length, stats(samples));
}

// This function runs inside the real UI module. Keep only the history bridge and stub unrelated window events.
function page() {
  const bridge = window.__TAURI__.core.invoke;
  let index, measured, hold = false, release;
  const invoke = async (command, args) => {
    if (command === 'backup_settings') return null;
    if (command !== 'history') throw Error('unexpected command ' + command);
    if (hold) return new Promise(resolve => { release = resolve; });
    const start = performance.now();
    const [rows, core] = await bridge('history', { index, read: args.read });
    measured = { core, transfer: performance.now() - start - core };
    return rows;
  };
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
  const check = (v, why) => { if (!v) throw Error(why); };
  const change = (selector, value, event) => {
    const field = $(selector);
    field.value = value;
    field.dispatchEvent(new Event(event, { bubbles: true }));
  };
  const query = value => change('#hq', value, 'input');
  async function measure(n) {
    measured = null;
    const start = performance.now();
    await loadHistory();
    check(measured && !state.historyError, 'load ' + state.historyError);
    const list = $('#hlist'), button = list.querySelector('[data-act="open-op"]');
    const initial = list.children.length;
    const rect = button.getBoundingClientRect();
    check(!button.disabled && rect.width && rect.height && rect.top < innerHeight && rect.bottom > 0, 'first action');
    check(initial === Math.min(n, n > 160 ? 96 : n), 'first batch');
    await frame();
    await frame();
    const first = performance.now() - start;
    for (let i = 0; i < 180 && list.hasAttribute('aria-busy'); i++) await frame();
    check(list.children.length === n && !list.hasAttribute('aria-busy'), 'incomplete render');
    void list.lastElementChild.offsetHeight;
    const full = performance.now() - start;
    if (index === 3) {
      check($('#hcount').textContent.includes(S.historyIncomplete), 'missing coverage');
      check(list.querySelectorAll('[data-act="folder"]').length === 2, 'missing broken rows');
      check(list.querySelector('[data-id="op-3"]').textContent.includes(S.noCopyPill[1]), 'missing D2');
      check(state.history[2].op.backupBytes === 8, 'missing secondary');
    } else {
      for (let j = 0; j < n; j++) {
        const { id, protected: other } = list.children[j].dataset;
        check(id === 'op-' + (n - j) && other === String(j % 2 === 0), 'identity or order');
      }
    }
    return { ...measured, first, full };
  }
  async function run() {
    try {
      Object.assign(state, { tab: 'history', info: { sandbox: true, protected: false, readPage: 1 } });
      const samples = [[], [], [], []];
      for (let i = -1; i < 10; i++) {
        for (index of i % 2 ? [3, 2, 1, 0] : [0, 1, 2, 3]) {
          samples[index].push(await measure([100, 1000, 100, 6][index]));
        }
      }
      // The alternating series may finish on an ordinary store.
      index = 3;
      await loadHistory();
      check(state.history?.[0]?.type === 'unavailable', 'missing unavailable store before search');
      query('no-match');
      check($('#hlist').textContent.includes(S.historyNoMatch), 'lost warning after search');
      change('#hstore', 'user', 'change');
      check(!$('#hcount').textContent.includes(S.historyIncomplete), 'wrong store');
      change('#hstore', 'all', 'change');
      query('');
      index = 1;
      hold = true;
      const stale = loadHistory();
      hold = false;
      await refreshListFromKeyboard();
      check($('#hlist').hasAttribute('aria-busy'), 'expected pending batches');
      query('op-1000');
      release([]);
      await stale;
      await frame();
      await frame();
      check(state.history.length === 1000 && $('#hlist').children.length === 1 &&
        $('#hlist [data-id="op-1000"]') && !$('#hlist').hasAttribute('aria-busy'), 'stale reply or append');
      await bridge('finish', { ok: true, report: JSON.stringify({ samples, viewport: [innerWidth, innerHeight, devicePixelRatio] }) });
    } catch (e) {
      await bridge('finish', { ok: false, report: String(e) + ' ' + e.stack });
    }
  }
  return { run, T: { core: { invoke }, window: { getCurrentWindow: () => ({}) }, event: { listen() {} } } };
}

// Disposable host. It cannot select a real store or dispatch any production action.
function webview() {
  const parent = join(root, 'target', 'ui-harness');
  mkdirSync(parent, { recursive: true });
  const dir = mkdtempSync(join(parent, 'history-'));
  const out = join(parent, 'history-build');
  const write = (name, data) => writeFileSync(join(dir, name), data, { flag: 'wx' });
  const read = file => readFileSync(join(root, file), 'utf8');
  const path = file => JSON.stringify(join(root, file).replaceAll('\\', '/'));
  mkdirSync(join(dir, 'ui'));
  for (const file of readdirSync(join(root, 'ui'))) {
    if (file !== 'app.js' && /\.(js|html|css)$/.test(file)) copyFileSync(join(root, 'ui', file), join(dir, 'ui', file));
  }
  const [app, init] = read('ui/app.js').split('(async function init() {');
  const marker = 'const T = window.__TAURI__;';
  assert(init && app.includes(marker), 'check the UI entry point');
  write('ui/app.js', app.replace(marker, () => `const { T, run: startHistoryTrial } = (${page})();`) + '\nstartHistoryTrial();\n');
  const config = JSON.parse(read('src-tauri/tauri.conf.json'));
  write('tauri.conf.json', JSON.stringify({
    productName: 'History fixture', version: '0.0.0', identifier: 'local.uni.historyfixture',
    build: { frontendDist: 'ui' },
    app: { withGlobalTauri: true, security: { csp: config.app.security.csp },
      windows: [{ label: 'main', width: 1180, height: 800, decorations: false, visible: false, focus: false }] },
    bundle: { active: false, icon: ['icons/icon.ico'] },
  }));
  mkdirSync(join(dir, 'icons'));
  copyFileSync(join(root, 'src-tauri/icons/icon.ico'), join(dir, 'icons/icon.ico'));
  copyFileSync(join(root, 'Cargo.lock'), join(dir, 'Cargo.lock'));
  write('Cargo.toml', `[workspace]
[package]
name = "history-fixture"
edition = "2024"
version = "0.0.0"
[[bin]]
name = "history-fixture"
path = "main.rs"
[build-dependencies]
tauri-build = "2"
[dependencies]
tauri = { version = "2", features = ["custom-protocol"] }
uni-core = { path = ${path('crates/core')} }
tokio = { version = "1", features = ["sync"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tempfile = "3"
windows = "0.62"
`);
  write('build.rs', 'fn main() { tauri_build::build() }');
  write('main.rs', `use std::sync::Mutex;
use std::time::Instant;
use tauri::State;
use uni_core::{model::HistoryEntry, ops};
#[allow(dead_code)]
#[path = ${path('src-tauri/src/read_job.rs')}] mod read_job;
#[path = ${path('crates/core/tests/history_cost.rs')}] mod inputs;
type Res<T> = Result<T, String>;
type Stores = Mutex<Vec<inputs::Sample>>;
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn history(stores: State<'_, Stores>, index: usize, reads: State<'_, read_job::Reads>,
    read: read_job::Key) -> Res<(Vec<HistoryEntry>, f64)> {
    let (env, other) = {
        let data = stores.lock().unwrap();
        let sample = data.get(index).ok_or("unknown fixture")?;
        (sample.env.clone(), sample.other.clone())
    };
    let start = Instant::now();
    let rows = reads.history.begin(read)?.run(&reads.histories, move |stop|
        ops::combined_history_while_current(&env, &other, stop).map_err(|e| e.0)).await?;
    Ok((rows, start.elapsed().as_secs_f64()*1000.0))
}
#[tauri::command]
fn finish(app: tauri::AppHandle, stores: State<Stores>, ok: bool, report: String) {
    for s in stores.lock().unwrap().drain(..) { s.unchanged(); }
    println!("DATA {report}");
    app.exit(if ok { 0 } else { 1 });
}
fn main() {
    let reads = read_job::Reads::default();
    assert_eq!(reads.new_page(), 1);
    let stores: Stores = Mutex::new(["100","1000","large","edge"].map(|s| inputs::Sample::new(s,false)).into());
    tauri::Builder::default().manage(stores).manage(reads)
        .invoke_handler(tauri::generate_handler![history,finish])
        .run(tauri::generate_context!()).unwrap();
}
`);
  const build = spawnSync('cargo', ['build', '--offline', '--release', '--target-dir', out],
    { cwd: dir, stdio: 'inherit', windowsHide: true });
  assert.equal(build.status, 0, build.error?.message);
  const child = spawnSync(join(out, 'release/history-fixture.exe'), [], {
    cwd: dir, windowsHide: true, encoding: 'utf8', timeout: 180000,
    env: { ...process.env, WEBVIEW2_USER_DATA_FOLDER: join(dir, 'profile'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--disable-background-networking --disable-background-timer-throttling --disable-renderer-backgrounding' },
  });
  const data = child.stdout?.split(/\r?\n/).find(s => s.startsWith('DATA '));
  assert(child.status === 0 && data, [child.error, child.stderr, child.stdout].join('\n'));
  const { samples, viewport } = JSON.parse(data.slice(5));
  console.log('WebView2, ms', viewport);
  for (const [i, rows] of samples.entries()) {
    assert.equal(rows.length, 11);
    const warmup = rows.shift();
    const results = Object.fromEntries(Object.keys(warmup).map(k => [k, stats(rows.map(r => r[k]))]));
    console.log(JSON.stringify({ case: ['100', '1000', 'large', 'edge'][i], warmup, results }));
  }
  console.log('PASS read-only stores, order, coverage, filters, manual refresh and stale reply');
}

calculations();
if (process.argv.includes('--webview')) webview();
