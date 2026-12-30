import { S } from './strings.js';
import { programOrder, programRows, visiblePrograms, sameInstallation, sizeBatches } from './programs.js';
import { backupWindow, historyMatches, checkedSelection, hasBackup } from './recovery.js';
import { reviewChoices, reviewSelection, reviewSize, recoveryMethod } from './review.js';
import { createSnapshotTool } from './snapshots.js';
import { createProgramViews, defaultFilters, installedDay, programPredicate, programSources } from './filters.js';
import { createDiagnosticTool } from './diagnostics.js';
import { createEpicReport } from './epic-report.js';
import { createStartupHistory } from './startup-history.js';
import { prepareUpdateOffer, reviewUpdateOffer, updateOfferHtml } from './update-offer.js';
import { startUpdateProgress, advanceUpdate, refuseUpdate, progressMarkup } from './update-progress.js';

const T = window.__TAURI__;
// An operation that deletes broken startup entries has a synthetic English app name in the core: the page shows its own name for it.
const nameStartup = (r) => { if (r && r.app && Array.isArray(r.items)) { const id = String(r.app.id); if (id.startsWith('startup:')) r.app.displayName = S.startupOpName; else if (id.startsWith('browser:')) r.app.displayName = S.browserOpName; } return r; };
const invoke = async (cmd, args) => nameStartup(await T.core.invoke(cmd, args));
const appWindow = T.window.getCurrentWindow();
const $ = (s) => document.querySelector(s);

// ---------- theme ----------
// Three stored choices: 'light', 'dark' and 'glass' (Прозрачная), in localStorage `uni-theme`; the transparency of the glass layer is `uni-glass` (percent,
// 10..65 in steps of 5, default 45). A user who never chose gets the current Windows light or dark written on the first launch; from then on it is a
// normal stored choice and the app no longer follows Windows. data-theme on <html> holds the theme (the tokens are in styles.css).
// Прозрачная is transparent only where Windows draws a backdrop (`appInfo.backdrop`, class `backdrop`), never under a contrast theme or with reduced
// transparency; everywhere else its base is an opaque cream, so the window is never see-through.
const GLASS_KEY = 'uni-glass';
const forcedMq = matchMedia('(forced-colors: active)');
const transMq = matchMedia('(prefers-reduced-transparency: reduce)');
function glassPct() {
  try { const n = Number(localStorage.getItem(GLASS_KEY)); if (Number.isInteger(n) && n >= 10 && n <= 65 && n % 5 === 0) return n; } catch { /* the default */ }
  return 45;
}
let backdropOn = false;
function applyTheme(notify = true) {
  const t = themePreference.get(), root = document.documentElement;
  root.style.setProperty('--glass-a', String(Math.round((100 - glassPct())) / 100));
  root.classList.toggle('backdrop', t === 'glass' && backdropOn && !transMq.matches && !forcedMq.matches);
  // the native frame and the Mica material follow the theme, and a resize gap shows the theme's own colour (docs/ui.md)
  if (notify) invoke('window_theme', { theme: t }).catch(() => {});
}
function setThemePref(v) {
  if (themePreference.set(v)) applyTheme();
}
function setGlassPct(v, store) {
  const n = Math.min(65, Math.max(10, Math.round(Number(v) / 5) * 5));
  document.documentElement.style.setProperty('--glass-a', String(Math.round(100 - n) / 100));
  if (store) { try { localStorage.setItem(GLASS_KEY, String(n)); } catch { /* the value lasts until the window closes */ } }
}
forcedMq.addEventListener('change', () => applyTheme(false));
transMq.addEventListener('change', () => applyTheme(false));
applyTheme(false);

// Registry and file system strings are untrusted (the WebView may run elevated): every dynamic string goes through esc().
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const ic = (code) => `<span class="ic" aria-hidden="true">${code}</span>`;
const nf = new Intl.NumberFormat('ru-RU', { maximumFractionDigits: 1 });
const fmtSize = (b) => {
  if (b == null) return S.unknown;
  let i = 0, v = b;
  while (v >= 1024 && i < S.sizeUnits.length - 1) { v /= 1024; i++; }
  return `${nf.format(i === 0 ? v : Math.round(v * 10) / 10)} ${S.sizeUnits[i]}`;
};
const dayOptions = { day: 'numeric', month: 'long', year: 'numeric' };
const stampOptions = { ...dayOptions, hour: '2-digit', minute: '2-digit' };
const fmtDate = (ms, formatter) => {
  const d = new Date(ms);
  if (!Number.isFinite(d.getTime())) return S.unknown;
  return formatter ? formatter.format(d) : d.toLocaleString('ru-RU', stampOptions);
};
const longYmd = (v) => { const m = /^(\d{4})(\d{2})(\d{2})$/.exec(String(v ?? '')); return m ? new Date(+m[1], +m[2] - 1, +m[3]).toLocaleDateString('ru-RU', dayOptions) : String(v ?? ''); };
const fmtYmd = (v) => { const m = /^(\d{4})(\d{2})(\d{2})$/.exec(String(v ?? '')); return m ? `${m[3]}.${m[2]}.${m[1]}` : esc(v ?? ''); };
const letter = (name) => esc((name || '?').trim().charAt(0).toUpperCase());
// Program icons as PNG data URLs by app id (null: none, the letter tile stays). Selected and visible rows go first.
// History rows keep the letter: the program may be gone.
const icons = new Map();
const iconPending = new Set();
const iconTargets = new Map();
let iconQueue = [], iconOrderDirty = false;
const appTile = (a, size) => {
  const url = icons.get(a.id);
  return url ? `<span class="tile ${size}"><img class="appicon" src="${esc(url)}" alt=""></span>`
    : `<span class="tile letter ${size}" data-icon="${esc(a.id)}">${letter(a.displayName)}</span>`;
};
function loadIcons() {
  // Index only the current DOM. A new search can replace rows while their four reads are still in flight.
  iconTargets.clear();
  document.querySelectorAll('[data-icon]').forEach((el) => {
    const id = el.dataset.icon;
    if (icons.has(id)) {
      // A detached search result can reappear after its icon arrived.
      showIcon(el, id, icons.get(id));
      return;
    }
    if (!iconTargets.has(id)) iconTargets.set(id, []);
    iconTargets.get(id).push(el);
  });
  iconOrderDirty = true;
  pumpIcons();
}
function showIcon(el, id, url) {
  if (!url || !el.isConnected || el.dataset.icon !== id) return;
  el.classList.remove('letter');
  el.removeAttribute('data-icon');
  el.innerHTML = `<img class="appicon" src="${esc(url)}" alt="">`;
}
function queueIcons() {
  const priority = new Set([state.appId, ...visiblePrograms($('#list'))]);
  const ids = [...priority, ...[...iconTargets.keys()].filter((id) => !priority.has(id))];
  iconQueue = ids.filter((id) => iconTargets.has(id) && !iconPending.has(id)).reverse();
  iconOrderDirty = false;
}
function pumpIcons() {
  // During F5 an open panel can still contain the previous app. Its replacement list has no native ticket yet.
  if (!state.apps) return;
  // A fast scroll needs only one reorder when the next slot opens, even before the next animation frame.
  if (iconOrderDirty && iconPending.size < 4) queueIcons();
  while (iconPending.size < 4 && iconQueue.length) {
    const id = iconQueue.pop(), request = listRequest;
    iconPending.add(id);
    invoke('app_icon', { id, read: readKey(request) }).catch(() => null).then((url) => {
      iconPending.delete(id);
      if (request !== listRequest) {
        if (iconTargets.has(id)) iconOrderDirty = true;
      } else {
        icons.set(id, url);
        for (const el of iconTargets.get(id) || []) showIcon(el, id, url);
        iconTargets.delete(id);
      }
      pumpIcons();
    });
  }
}
const pill = ([kind, text]) => `<span class="pill ${kind}">${esc(text)}</span>`;
const GROUPS = ['programFiles', 'shortcuts', 'registry', 'services', 'handlers', 'firewall', 'browser', 'policies', 'data', 'lookalike', 'traces', 'revert', 'package'];
const lastPart = (p) => String(p).split(/[\\/]/).filter(Boolean).pop() || String(p);
// a long path breaks after a backslash first, so a folder name stays in one piece
const pathWbr = (p) => esc(p).replace(/\\/g, '\\<wbr>');
const regDisplay = (k) => `${k.hive.toUpperCase()}\\${k.path} (${k.view})`;

// The list order is kept between runs ({key: name | size | date, dir: asc | desc}).
const SORT_KEY = 'uni-sort';
// The restore point box (docs/restore-point.md): off by default, remembered when an uninstall is run with it available (a UI default, like the theme and the sort).
const RP_KEY = 'uni-restore-point';
const rpStored = () => { try { return localStorage.getItem(RP_KEY) === '1'; } catch { return false; } };
const rpSave = (v) => { try { if (v) localStorage.setItem(RP_KEY, '1'); else localStorage.removeItem(RP_KEY); } catch { /* the choice lasts until the window closes */ } };
function loadSort() {
  try { const v = JSON.parse(localStorage.getItem(SORT_KEY)); if (['name', 'size', 'date'].includes(v?.key) && ['asc', 'desc'].includes(v?.dir)) return v; } catch { /* no stored order */ }
  return { key: 'name', dir: 'asc' };
}
const state = {
  view: 'list', tab: 'programs',
  info: null, apps: null, appsError: null, filters: defaultFilters(), menuBusy: false, menuError: '',
  details: null, detailsError: null,
  history: null, historyError: null, hfilter: 'all', hstore: 'all', fromHistory: null,
  browser: null, browserError: null, bquery: '', bclosed: new Set(), bdel: null, bbusy: false, busage: [],
  startup: null, startupError: null, squery: '', sshowSystem: false, sclosed: new Set(), sbusy: null, sdenied: null, sdel: null, sask: null, sigs: new Map(), sigBusy: false, sigFail: false,
  sort: loadSort(), hquery: '',
  appId: null, plan: null, preview: false, previewJob: null, op: null,
  selected: new Set(), expanded: new Set(), review: null,
  busy: false, menu: false, techOpen: false, keysOpen: false, loading: null, working: null, runName: null, elapsed: 0, procs: [],
  outcome: null, modal: null, toast: null, popover: false, error: null,
  update: null, updateReview: null, updateMessage: '', updateNotice: '', updateLocked: '', updating: false,
  trace: null,
  showHidden: false, hiddenOk: false, quietOn: false, quietRun: null, runQuiet: false,
  pkgSizes: {}, deadEntries: {}, sizing: false, deadRead: '', packagesError: null, pkg: null,
  pkgop: null, runPkg: null, keepData: true, keepAck: false, keepFailed: null, prov: null,
  mentions: null, mopen: new Set(['g:program']),
  snapshots: null, diagnostics: null, epic: null, force: null, who: null, orph: null, finder: null, cardFinder: null, drop: false, iw: null,
  sh: null, shAsk: null, shx: null,
  helper: { state: 'off' },
  locks: null, closeList: null, closeInfo: null, continuations: [], contHidden: false,
  pick: null, batch: null, batchInterrupted: [],
  retention: null,
  bk: null, bkDraft: null, bkMsg: '', bkAsk: null, bkBusy: false,
  rsel: null, rlinks: null, checking: null,
  rpWant: false, rpStatus: null, runPhase: null, pointFail: null,
  viaMgr: false, runMgr: null, winget: null, wingetErr: null, wingetBusy: false, wingetAuto: false, upg: null,
};

// A reply can open a screen or a dialog only for the latest request in the same context.
// Checking the final screen alone would revive an old request after leaving and returning.
let transitionSeq = 0;
function beginTransition() {
  const seq = ++transitionSeq;
  return () => seq === transitionSeq && !state.modal && !state.busy && !state.updating;
}
window.addEventListener('pagehide', () => ++transitionSeq);

function set(patch) {
  if (state.modal === 'update-offer' && 'modal' in patch && patch.modal !== state.modal) state.updateReview = null;
  // A slow read must not start a restore after the user changed the selection, left the result or opened a different dialog.
  if (state.checking && ['op', 'view', 'rsel', 'modal', 'busy', 'helper', 'menu', 'popover'].some((k) => k in patch && patch[k] !== state[k])) state.checking = null;
  if (['view', 'tab', 'modal', 'busy', 'updating', 'menu', 'popover', 'pick'].some(k => k in patch && patch[k] !== state[k])) ++transitionSeq;
  if (state.epic && patch.view && patch.view !== 'epic') Object.assign(state, epicReport.discard());
  Object.assign(state, patch);
  render();
}
// core errors are English texts; the ones that have a Russian text in S.errors show it, unknown ones show as they are
// Errors reach the UI as English text of the core (or a localized Windows message). `humanError` gives the sentence the user sees; the raw text
// stays reachable behind "Подробнее" (`rawOf`). An OS error is told by its number (`(os error N)` of std::io::Error), which is language independent.
const osCode = (t) => { const m = /\(os error (\d+)\)/.exec(t); return m ? +m[1] : null; };
const hasLatin = (t) => /[A-Za-z]{3}/.test(t) && !/[А-Яа-яЁё]/.test(t);
const osText = (t) => { const c = osCode(t); return c == null ? '' : S.osErrors[c] || S.osErrorOther(c); };
const rawByText = new Map();
function humanError(t) {
  const known = S.errors[t] || S.statusDetail[t];
  if (known) return known;
  const os = osText(t);
  const human = os || (hasLatin(t) && !blockedText(t) ? S.errorGeneric : '');
  if (human) rawByText.set(human, t);
  return human || t;
}
const rawOf = (human) => rawByText.get(human) || '';
const errText0 = (e) => { const s = String(e); return S.errors[s] || pkgText(s) || (quietNames(s) != null ? S.quietRunningApps(quietNames(s)) : '') || (s.startsWith('helper connection lost') ? S.helperLost : s.startsWith('restore the folder or key that holds it too: ') ? S.restoreNeedsError : s.startsWith('cannot delete the backup: ') ? S.purgeFailed(s.slice('cannot delete the backup: '.length)) : s); };
const errText = (e) => { const t = errText0(e); return t === String(e) && !S.errors[t] ? humanError(t) : t; };
const fail = (e) => set({ error: errText(e), busy: false, loading: null });

// ---------- helpers on plans and operations ----------
const isSystem = (t) => t.type === 'service' || t.type === 'task';
// A value of a captured service key (an ident's `node`) by name, and a DWORD value as a number.
const regVal = (node, name) => (node?.values || []).find((v) => v.name.toLowerCase() === name.toLowerCase());
const dword = (v) => (v && v.kind === 4 && v.data.length === 4 ? (v.data[0] | (v.data[1] << 8) | (v.data[2] << 16) | (v.data[3] << 24)) >>> 0 : null);
// What a service or task row shows: its name, what it runs and its state. `ident` is the scan's identity or the item's backup (absent when blocked
// before one was taken). Untrusted text: callers pass the result through esc().
// shortcut: an indirect display name (`@file,-id`) shows the key name instead; resolve it in Rust (SHLoadIndirectString) if users see raw names.
const sysLines = (t, ident) => {
  if (t.type === 'service') {
    const n = ident?.node;
    const disp = n ? fmtVal(regVal(n, 'DisplayName')) : '';
    const name = disp && disp !== S.valEmpty && !disp.startsWith('@') ? disp : t.name;
    const image = n ? fmtVal(regVal(n, 'ImagePath')) : '';
    const start = n ? (S.startType[dword(regVal(n, 'Start'))] ?? '?') : '';
    return { name, where: S.svcWhere(t.name, image === S.valEmpty ? '' : image), state: n ? S.svcState(start, dword(regVal(n, 'DelayedAutostart')) === 1, ident.running) : '' };
  }
  const acts = ident?.actions || [];
  return { name: lastPart(t.path), where: S.taskWhere(t.path, acts[0] || ''), state: ident?.actions ? S.taskState(ident.enabled, acts.length) : '' };
};
// A usage trace (docs/usage-traces.md): the place of a value or key by its key, and the file path or application ID its name encodes (UserAssist names are
// ROT13; a tile key is `W~<id>` or, for a path, the path split into nested keys).
const rot13 = (s) => s.replace(/[a-z]/gi, (ch) => { const b = ch <= 'Z' ? 65 : 97; return String.fromCharCode(((ch.charCodeAt(0) - b + 13) % 26) + b); });
// Only a seeded sandbox supplies integrated registry rows. A plan with no matches still
// has an empty mentionIds array and must never start the separate report walk.
const integratedMentions = (plan) => Array.isArray(plan?.mentionIds);
const sandboxPath = (k) => state.info?.sandbox && k?.hive === 'hkcu' && String(k.view) === '64'
  ? /^Software\\uniinstaller-tests\\[a-z0-9_-]+\\(.+)$/i.exec(k.path)?.[1] || '' : '';
const traceOf = (t, ident) => {
  if (t.type === 'regKey') {
    const p = t.key.path, sub = sandboxPath(t.key);
    let m;
    if ((m = /^Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\[^\\]+\\NonPackaged\\([^\\]+)$/i.exec(sub))) {
      return { place: 'consent', path: m[1].replace(/#/g, '\\') };
    }
    if (/^Control Panel\\NotifyIconSettings\\[0-9]+$/i.test(sub)) return { place: 'tray', path: regText(regVal(ident?.node, 'ExecutablePath')).split('\0')[0] || lastPart(p) };
    if ((m = /\\start\\tileproperties\\w~(.+)$/i.exec(p))) return { place: 'tiles', path: m[1] };
    if ((m = /\\notifications\\settings\\(.+)$/i.exec(p))) return { place: 'notify', path: m[1] };
    if ((m = /\\classes\\appusermodelid\\([^\\]+)$/i.exec(p))) return { place: 'aumidClass', path: m[1] };
    return null;
  }
  if (t.type !== 'regValue') return null;
  const p = t.key.path, n = t.name, sub = sandboxPath(t.key).toLowerCase();
  if (sub === 'software\\microsoft\\directx\\usergpupreferences') return { place: 'gpu', path: n };
  if (sub === 'software\\microsoft\\windows\\currentversion\\search\\jumplistdata') return { place: 'jumpList', path: n };
  if (sub === 'software\\microsoft\\windows\\windows error reporting\\runtimeexceptionhelpermodules') return { place: 'errorModule', path: n };
  if (sub === 'software\\microsoft\\windows\\currentversion\\ufh\\shc') {
    const exe = regText(ident?.val).split('\0')[1] || n;
    return { place: 'shortcut', path: exe, subject: exe };
  }
  if (/\\muicache$/i.test(p)) return { place: 'muiCache', path: n.replace(/\.(friendlyappname|applicationcompany)$/i, '') };
  if (/\\userassist\\\{[^}]+\}\\count$/i.test(p)) return { place: 'userAssist', path: rot13(n) };
  if (/\\featureusage\\(appswitched|showjumpview|appbadgeupdated|applaunch)$/i.test(p)) return { place: 'featureUsage', path: n };
  if (/\\appcompatflags\\layers$/i.test(p)) return { place: 'layers', path: n };
  if (/\\compatibility assistant\\store$/i.test(p)) return { place: 'compatStore', path: n };
  return null;
};
// A firewall rule (docs/firewall.md) by the text the core judged: the program, the protocol and the direction, and the file it allows.
const fwLines = (c) => {
  const f = (k) => new RegExp(`\\|${k}=([^|]*)`, 'i').exec(c.ident?.text || '')?.[1];
  const app = f('App'), proto = f('Protocol'), dir = f('Dir');
  // the local ports, a range as "7200–17210": `LPort` and `LPort2_10` hold them in any order, so sort by the first number
  const ports = [...(c.ident?.text || '').matchAll(/\|LPort(?:2_10)?=([^|]*)/gi)].map((m) => m[1]).sort((a, b) => parseInt(a, 10) - parseInt(b, 10));
  return { name: [app ? lastPart(app) : c.target.id, proto ? (S.fwProto[proto] || proto) : S.fwAnyProto, dir ? S.fwDir[dir.toLowerCase()] || dir : '', ports.length ? S.fwPorts(ports.map((p) => p.replace('-', '\u2013'))) : ''].filter(Boolean).join(', '), where: app || c.target.id };
};
// Match the complete entries of the retained list in order, never a substring or the
// shortened display text. A trace revert must still ask for confirmation, even for Path.
// shortcut: mirrors mentions::list_entries for presentation. Share a core display model
// with the CLI if more kinds of list edits are added. The core re-derives the edit at apply.
const envList = (c) => {
  const t = c.target;
  if (t.type !== 'regRevert' || c.group !== 'registry' || c.evidence?.some((e) => e.code === 'traceModified')) return null;
  const scope = /^Env(User|Machine)$/i.exec(sandboxPath(t.key))?.[1];
  const before = c.ident?.val, after = t.previous;
  if (!scope || !Array.isArray(before?.data) || !Array.isArray(after?.data) || !t.name || t.name !== before.name || t.name !== after.name || ![1, 2].includes(before.kind) || before.kind !== after.kind) return null;
  const old = regText(before).split('\0', 1)[0], next = regText(after).split('\0', 1)[0];
  const a = before.data.slice(old.length * 2), b = after.data.slice(next.length * 2);
  if (a.length !== b.length || a.some((x, i) => x !== b[i]) || (!old.includes(';') && t.name.toLowerCase() !== 'path')) return null;
  const parts = old.split(';'), kept = !next && !parts.includes('') ? [] : next.split(';'), entries = [];
  let i = 0;
  for (const piece of parts) {
    if (piece === kept[i]) i++;
    else if (!piece.trim()) return null;
    else entries.push(piece);
  }
  return i === kept.length && entries.length ? { scope: scope.toLowerCase(), entries } : null;
};
const rawName = (c) => {
  const t = c.target, tr = traceOf(t, c.ident), edit = envList(c);
  if (edit) return S.listChange(t.name, edit.entries, c.result);
  if (tr) return lastPart(tr.path);
  if (t.type === 'firewallRule') return fwLines(c).name;
  if (isSystem(t)) return sysLines(t, c.ident).name;
  if (t.type === 'path') return lastPart(t.path);
  if (t.type === 'regKey') return t.key.path.match(/Classes\\(.+)\\shell$/i)?.[1] ?? lastPart(t.key.path);
  return t.name || (/\\Classes\\\.[^\\]+$/i.test(t.key.path) ? S.regDefaultOf(lastPart(t.key.path)) : S.regDefault);
};
const rawWhere = (c) => {
  const t = c.target, tr = traceOf(t, c.ident), edit = envList(c);
  if (edit) return S.listScope[edit.scope];
  if (tr) return S.usageWhere(S.usagePlace[tr.place], tr.subject || (t.type === 'regKey' ? tr.path : t.name));
  if (t.type === 'firewallRule') return fwLines(c).where;
  if (isSystem(t)) return sysLines(t, c.ident).where;
  if (t.type === 'path') return t.path;
  return t.type === 'regKey' ? regDisplay(t.key) : `${regDisplay(t.key)} → ${t.name || S.regDefault}`;
};
// The registry may supply invisible direction changes in a path or name. Mark them
// before the usual HTML escaping, including the accessible name and confirmation.
const candName = (c) => isRegistry(c) ? visRaw(rawName(c)) : rawName(c);
const candWhere = (c) => isRegistry(c) ? visRaw(rawWhere(c)) : rawWhere(c);
const regText = (v) => {
  const d = v?.data || [];
  let s = '';
  for (let i = 0; i + 1 < d.length; i += 2) s += String.fromCharCode(d[i] | (d[i + 1] << 8));
  return s;
};
// A registry value for people: text, list, number, else the first bytes in hex. Untrusted: callers pass the result through esc().
const fmtVal = (v) => {
  if (!v) return S.valEmpty;
  const d = v.data || [];
  let out;
  if (v.kind === 1 || v.kind === 2) out = regText(v).replace(/\0+$/, '');
  else if (v.kind === 7) out = regText(v).split('\0').filter(Boolean).join(' · ');
  else if (v.kind === 4 && d.length === 4) out = String((d[0] | (d[1] << 8) | (d[2] << 16) | (d[3] << 24)) >>> 0);
  else out = d.slice(0, 24).map((b) => b.toString(16).padStart(2, '0')).join(' ') + (d.length > 24 ? ' …' : '');
  if (!out) return S.valEmpty;
  return out.length > 80 ? `${out.slice(0, 80)}…` : out;
};
// Evidence for a forced target is the user's word (folder and name), not a registry entry: its own wording where it differs.
const evText = (code) => (state.op?.forced && S.evidenceForced[code]) || (state.op?.launch?.launcher && S.evidenceLauncher[code]) || S.evidence[code] || code;
const isRegistry = (c) => ['regKey', 'regValue', 'regRevert'].includes(c.target.type);
const isRevert = (c) => c.target.type === 'regRevert' && !(state.plan?.mentionIds?.includes(c.id) && envList(c));
// Rows only a process with administrator rights can change: services, tasks and registry records under HKLM (machine-wide). `t` is a target.
// A path row is marked by the scan itself (`Candidate.needsRights`: this process could not open it for deleting, docs/elevation.md), see `candNeedsRights`.
// shortcut: the rule for services, tasks and HKLM rows is mirrored here and in the CLI (`select.rs`); roadmap item 2 (interface overhaul) can move it into the core.
const needsRights = (t) => isSystem(t) || t.type === 'firewallRule' || (['regKey', 'regValue', 'regRevert'].includes(t.type) && (t.key?.hive === 'hklm' || /^software\\policies\\/i.test(t.key?.path || '')));
// This window cannot change them: no administrator rights. An operation lives in the store it was made in (docs/elevation.md): one of the user
// store never gains rights, even when the helper is on; a preview (`op` null) only looks at the helper.
const rightsMissing = (op) => !state.info.sandbox && !state.info.elevated && (op ? !op.protected : !helperOn());
// In an operation such a row cannot succeed: it is not ticked, not in the group tick, not retried.
const candNeedsRights = (c) => needsRights(c.target) || !!c.needsRights;
const noRightsRow = (c, op = state.op) => !!op && candNeedsRights(c) && rightsMissing(op);
// Blocked rows are ticked only by hand (docs/safety.md "Lifting a block by hand").
const isBlocked = (c) => c.group === 'policies' || c.blocks.length > 0 || c.tier === 'blocked';
// A scan supplies an allow-list for its own operation only. No list (including a preview) means no overrides.
const tickable = (c) => c.group !== 'policies' && !noRightsRow(c) && (!isBlocked(c) || state.review.liftable.has(c.id));
// Only an untied vendor value starts unchecked among the unblocked K5 rows.
const manualMention = (c) => c.target.type === 'regValue' && !c.selected && !isBlocked(c) && state.plan?.mentionIds?.includes(c.id);
// A group can clear a manual choice. Neither the group checkbox nor Ctrl+A can add one.
const manualTrace = (c) => !c.selected && !isBlocked(c) && c.evidence.some((e) => e.code === 'traceCreated');
const groupable = (choice) => choice.every((c) => !isBlocked(c) && !noRightsRow(c) && (!(manualMention(c) || manualTrace(c)) || state.selected.has(c.id)));
const reviewFlags = {
  tickable, lifted: isBlocked, rights: candNeedsRights, system: (c) => isSystem(c.target), revert: isRevert,
  data: (c) => c.group === 'data' || c.evidence.some((e) => e.code === 'userDataLikely'),
};
const choiceChecked = (choice) => choice.every((c) => state.selected.has(c.id) && tickable(c));
function matchesReview(choice, checked) {
  const { query, filter } = state.review;
  if (filter === 'selected' && !checked) return false;
  if (filter === 'lifted' && !(checked && choice.some(isBlocked))) return false;
  if (filter === 'blocked' && !choice.some(isBlocked)) return false;
  if (filter === 'permanent' && !choice.some((c) => c.noCopy)) return false;
  if (filter === 'rights' && !choice.some(candNeedsRights)) return false;
  if (filter === 'data' && !choice.some(reviewFlags.data)) return false;
  const q = query.trim().toLowerCase();
  return !q || choice.some((c) => {
    const t = c.target;
    // A trace or list edit may have a shorter display name than the actual registry key.
    const place = isRegistry(c) ? [t.key.hive, t.key.path, t.name].filter(Boolean).join('\\') : t.path || t.name || t.id;
    return [place, candWhere(c), candName(c)].some((s) => s?.toLowerCase().includes(q));
  });
}
const reviewNow = () => reviewSelection(state.review.index, state.selected, reviewFlags, matchesReview);
const selectedCands = () => reviewNow().rows;
const filteringReview = () => state.review.filter !== 'all' || !!state.review.query.trim();
function newReview(plan, op, previous = null, excluded = new Set()) {
  const index = reviewChoices(plan.candidates);
  const selected = new Set();
  if (op && !plan.packagesUnread && !plan.managersUnread) {
    for (const choice of index.choices) {
      if (choice.every((c) => c.selected && !excluded.has(c.id) && !isBlocked(c) && !noRightsRow(c, op))) {
        for (const c of choice) selected.add(c.id);
      }
    }
  }
  const changes = previous && op?.changes?.beforeMs === previous.createdMs ? op.changes : null;
  // Only exclusions and labels for disappeared targets survive. Never carry approvals or registry backups.
  const gone = new Set(changes?.gone);
  const removed = previous?.candidates.filter((c) => gone.has(c.id)).map(candWhere) || [];
  const review = {
    index, excluded, liftable: new Set(op?.liftable), query: '', filter: 'all', reasons: new Set(), collapsed: new Set(),
    compared: !!previous, changes, removed, changesOpen: false, summaryOpen: false,
  };
  return { review, selected, expanded: new Set(), busage: [] };
}
const restorable = (op) => (op.backupDeleted ? [] : op.items.filter((i) => !i.noCopy && hasBackup(i) && i.restore !== 'restored'));
// a folder deleted part-way (PARTLY_DELETED) is back under its own name: scan again, a retry would not help; a no-copy delete stopped under its tomb (inProgress) is finished by the retry
const retryable = (op) => (op.backupDeleted ? [] : op.items.filter((i) => ((['accessDenied', 'locked', 'failed', 'changed'].includes(i.status) && i.detail !== 'PARTLY_DELETED') || (i.status === 'inProgress' && (i.noCopy || (i.volumeBackup && i.restoreMs == null && !i.restore)))) && !((needsRights(i.target) || !!op.plan?.candidates.find((c) => c.id === i.candidateId)?.needsRights) && rightsMissing(op))));
// Keep the choice across a refusal only for records with the same store, ID and timestamp.
// `restoreDone` mirrors ops::restore_done (every item with a backup has an outcome); `interrupted` marks a restore that started and never saved its outcome.
const restoreDone = (op) => { const b = op.items.filter(hasBackup); return b.length > 0 && b.every((i) => i.restore); };
const interrupted = (op) => (op.backupDeleted ? [] : op.items.filter((i) => i.restoreMs && !i.restore && hasBackup(i)));
const restorableNow = (op) => restorable(op).filter((i) => !pkgWaits(op, i));
const rselOf = (op) => {
  const sel = state.rsel;
  if (!sel || sel.opId !== op.id || sel.protected !== !!op.protected) return new Set();
  const live = new Map(restorableNow(op).map((i) => [i.candidateId, i.atMs]));
  return new Set(sel.items.filter(({ id, atMs }) => live.has(id) && live.get(id) === atMs).map(({ id }) => id));
};
const seen = (ids) => {
  const stamps = new Map(state.op.items.map((i) => [i.candidateId, i.atMs]));
  return ids.map((id) => ({ id, atMs: stamps.get(id) }));
};
const purgeLeft = (op) => !!op.backupDeleted && op.items.some(hasBackup); // a purge that did not finish
// Locked files: `state.locks` is {opId, loading} | {opId, items} | {opId, error}; the holders come from the core, never from here.
const lockedPath = (i) => i.target.type === 'path' && ['locked', 'accessDenied'].includes(i.status);
const lockOf = (id) => (state.locks?.opId === state.op?.id ? (state.locks.items || []).find((l) => l.candidateId === id) : null);
const lockFound = (i) => { const l = lockOf(i.candidateId); return !!l && (l.files > 0 || l.folders > 0); };
const uniqueHolders = (items) => { const seen = new Set(); return items.flatMap((l) => l.holders).filter((h) => !seen.has(h.pid) && seen.add(h.pid)); };
const holderName = (h) => h.name || h.image;
// core stores these English texts in manifests, so the UI translates them by exact text (unknown texts show as they are)
// `Code: detail` and `blocked: Code: detail` (ops::first_block) show the block in Russian; the English detail stays in the report
const waitingDetail = 'AppStillInstalled: the referenced path still exists: ';
const blockedText = (d) => {
  if (d.startsWith(waitingDetail)) return S.blocked(S.mentionWaiting(visRaw(d.slice(waitingDetail.length))));
  const m = /^(?:blocked: )?([A-Z][A-Za-z]+): /.exec(d);
  const k = m && m[1][0].toLowerCase() + m[1].slice(1);
  return k && S.blockCode[k] ? S.blocked(S.blockCode[k]) : '';
};
const listConflict = 'environment list changed or missing: ';
const detailText = (d) => (d && (pkgText(d) || S.statusDetail[d] || (d.startsWith(listConflict) ? S.listConflict(visRaw(d.slice(listConflict.length))) : '') || (d.startsWith('the firewall stored the rule differently and could not be deleted again') ? S.fwUndoFailed : '') || blockedText(d) || (d.startsWith('launch: ') ? S.statusDetailLaunch + humanError(d.slice(8)) : humanError(d)))) || '';
// A package message is a code: `PKG_X`, `PKG_X:arg` or `PKG_X: arg` (docs/store-apps.md); '' when the text is not one.
const pkgText = (r) => {
  const m = /^((?:PKG|PROV)_[A-Z_0-9]+)(?::\s*([\s\S]*))?$/.exec(String(r));
  const t = m && S.pkgReasons[m[1]];
  // the reason inside a keep or a rollback refusal is a core text: translated like any detail
  const arg = ['PKG_KEEP_FAILED', 'PKG_ROLLBACK_CONFLICT'].includes(m?.[1]) ? detailText(m[2] || '') : m?.[2] || '';
  return t ? (typeof t === 'function' ? t(arg) : t) : '';
};
// Quiet uninstall (docs/quiet.md). `QUIET_RUNNING:a.exe, b.exe` is the core's refusal that names the programs of the folder that run.
// shortcut: the 10-minute hint is UI only (a hang on an invisible prompt waits for the 60-minute timeout, nothing is killed) and the box is not remembered
// between uninstalls; upgrade: a per-user setting, if users ask for it.
const QUIET_SLOW_S = 600;
const quietNames = (r) => { const m = /^QUIET_RUNNING:\s*([\s\S]*)$/.exec(String(r)); return m ? m[1] : null; };
const quietCmd = (l) => [l.exe, l.quiet.args].filter(Boolean).join(' ');
const kindLabel = (l) => (l?.kind && S.kindName[l.kind]) || '';
const quietWhy = (l) => (l.launcher ? S.quietWhy.launcher : l.kind === 'installShield' ? S.quietWhy.installShield : S.quietWhy.unknown);
const needsUac = (a) => !a.perUser && !state.info.elevated && !state.info.sandbox;
const mayRestart = (l) => l.kind === 'nsis' || l.quiet?.from === 'registered';
const dependsOn = (list) => list.filter((e) => e.launch?.kind === 'burn' || e.app.hidden);
// Package operations (ops/package.rs). The id says it is one; the kept data folder is the path item named like the family; the helpers below
// mirror ops::is_unsettled (purge refuses such an operation) and the wait of the data item until the family is registered again.
const isPkgOp = (op) => !!op && op.app.id.startsWith('msix:');
const pkgDataItem = (op, i) => isPkgOp(op) && !!i.quarantine && i.target.type === 'path' && i.target.path.split(/[\\/]/).pop().toLowerCase() === op.app.id.slice(5).toLowerCase();
// shortcut: the unsettled check is repeated here from ops::is_unsettled so the purge item can be disabled; the core still refuses, upgrade: the core sends the flag with the operation.
const pkgUnsettled = (op) => isPkgOp(op) && !op.backupDeleted && op.entryAfter !== 'gone' && op.items.some((i) => pkgDataItem(op, i) && ['removed', 'inProgress'].includes(i.status) && !i.restore);
// What Windows says now (`reinstall_options`, `package_left`), read when the result opens.
// Provisioned packages (docs/provisioned.md): Windows installs them for every new user; the card offers "do not install for new users".
const provOnly = (a) => a?.hidden === 'provisionedOnly';
const isProvOp = (op) => !!op && op.app.id.startsWith('provision:');
const provPill = (a) => (provOnly(a) ? `<span class="pill muted" title="${esc(S.provOnlyTitle)}">${S.provOnlyPill}</span>` : a.package?.provisioned ? `<span class="pill muted" title="${esc(S.provPillTitle)}">${S.provPill}</span>` : '');
const pkgLive = (op) => (state.pkgop?.opId === op.id ? state.pkgop : null);
const pkgWaits = (op, i) => { const l = pkgLive(op); return !!l?.options && !l.options.registered && pkgDataItem(op, i) && !i.restore; };
const lockLines = (i) => {
  if (i.target.type === 'service') return i.status === 'locked' ? [S.serviceLocked] : [];
  const l = lockOf(i.candidateId);
  if (!l) return [];
  const out = [];
  if (l.error) out.push(S.heldUnknown(l.error));
  l.holders.forEach((h) => out.push(S.heldBy(holderName(h), h.pid, S.holderKind[h.kind]) + (h.block ? ` — ${S.holderBlock[h.block]}` : '')));
  if (l.folders && !l.holders.length) out.push(S.heldFolder);
  if (!l.error && !l.holders.length && !l.folders && i.status === 'locked') out.push(S.heldNobody);
  if (l.reasons) out.push(S.rebootReasons(l.reasons));
  if (l.truncated) out.push(S.heldTruncated);
  return out;
};
// shown only when the wait is longer than 200 ms (CSS), so a quick answer does not flash a bar
const loadingBlock = (text) => `<div class="loading" role="status"><p class="count">${esc(text)}</p><div class="bar"></div></div>`;
// The explanatory notes of a report card: one closed disclosure, the summary and the rows stay visible.
const notesMore = (items) => (items.length ? `<div class="child"><details class="more cardnotes"><summary>${S.more}</summary>${items.map((t) => `<div class="s">${esc(t)}</div>`).join('')}</details></div>` : '');
const moreBlock = (raw, mono = true) => (raw ? `<details class="more"><summary>${S.more}</summary><div class="${mono ? 'mono ' : ''}muted pre">${esc(raw)}</div></details>` : '');
// A text is one sentence; a pair [sentence, detail] keeps the detail behind "Подробнее". `raw` is a technical text (monospace).
const strip = (kind, text, btn = '', raw = '') => {
  const [t, more] = Array.isArray(text) ? text : [text, ''];
  return `<div class="strip ${kind}"><span>${esc(t)}${more ? moreBlock(more, false) : moreBlock(raw)}</span>${btn}</div>`;
};
// A store that could not be opened: with administrator rights nothing is removed or restored (docs/elevation.md).
const storeStrip = () => (state.info.storeError ? strip('danger', S.storeError(state.info.storeError)) : '');
// Rights strips of the review and the result. `op` is null in a preview. The sandbox never elevates, so it shows none.
// An operation lives in the store it was made in: one made with rights only changes with rights, one made without only without.
const helperOn = () => state.helper.state === 'on';
const grantBtn = () => `<button class="btn secondary" data-act="grant" ${dis()}>${S.grantAdmin}</button>`;
// "Remove by path" from an operation made without rights: the core takes the install folder from the operation (`force_from_op`), the page sends only the id.
const forceOpBtn = (op) => `<button class="btn secondary" data-act="outcome-force" data-op="${esc(op.id)}" ${dis()}>${S.forceFromOp}</button>${helperOn() ? '' : grantBtn()}`;
// A restore point needs administrator rights (the helper or an elevated window; the sandbox has a fake) and no policy that forbids it. `rpOn` is what a run does.
const rpRights = () => state.info.sandbox || state.info.elevated || helperOn();
const rpAvail = () => rpRights() && !state.rpStatus?.policyOff;
const rpOn = (want) => !!want && rpAvail();
function rpBox(act, want, extra = '') {
  const st = state.rpStatus, rights = rpRights(), policy = !!st?.policyOff, off = !rights || policy;
  const why = policy ? S.rpPolicy : !rights ? `${S.rpNeedAdmin} ${grantBtn()}` : '';
  return `<div class="rpbox" style="margin-top:12px"><label class="check"><input type="checkbox" data-act="${act}" ${want && !off ? 'checked' : ''} ${off ? 'disabled' : ''}> ${S.rpLabel}</label>
    ${why ? `<div class="muted">${policy ? esc(why) : why}</div>` : ''}${st?.offHint ? strip('warn', S.rpOffHint) : ''}
    ${st && st.frequencyMin > 0 ? `<div class="muted">${S.rpInterval}</div>` : ''}<div class="muted">${S.rpCost}</div>${extra}</div>`;
}
// What became of a point, in words (the strip of the result and the reason of the failure dialog). `rp` is `op.restorePoint`.
function rpText(rp) {
  const n = rp.seq != null ? S.rpAt(rp.seq, rp.atMs ? fmtDate(rp.atMs) : '') : '';
  const T = S.rpText;
  switch (rp.outcome) {
    case 'created': return n ? T.created(n) : T.createdNoNumber;
    case 'skipped': return rp.reused && n ? T.reused(n) : n ? T.skipped(n) : T.skippedNoNumber;
    case 'failed': return T.failed(rp.code != null ? osText(`(os error ${rp.code})`) : S.errorGeneric.replace(/[.]$/, ''));
    case 'off': case 'unavailable': case 'needsRights': case 'timedOut': return T[rp.outcome];
    default: return T.unknown;
  }
}
const rpStrip = (op) => {
  const rp = op?.restorePoint;
  if (!rp) return '';
  const kind = rp.outcome === 'created' ? 'success' : ['off', 'unavailable', 'needsRights', 'failed', 'timedOut'].includes(rp.outcome) ? 'warn' : 'info'; // an outcome of a newer build is just information
  return `<div style="margin-bottom:12px">${strip(kind, rp.comCode != null ? [rpText(rp), S.rpMore(rp.comCode)] : rpText(rp))}</div>`;
};
// A grant of rights starts the helper: one elevated process that changes only what lives in the protected store (docs/helper.md, docs/elevation.md).
const rightsStrips = (op, hasAdminRows) => {
  const { elevated, sandbox } = state.info;
  if (op?.protected && !elevated && !helperOn()) return [strip('warn', S.helperNeeded, grantBtn())];
  if (sandbox || op?.protected) return [];
  if (elevated) return op ? [strip('info', S.userOpElevated)] : [];
  if (hasAdminRows) return op ? [strip('warn', S.adminUserOp, forceOpBtn(op))] : (helperOn() ? [] : [strip('warn', S.adminNeedAdmin, grantBtn())]);
  return [];
};
// What happened to the last request for rights (the state itself is in the popover).
const helperStrip = () => {
  const h = state.helper;
  const text = { refused: S.helperRefused, otherAccount: S.helperOtherAccount, lost: S.helperLost }[h.state];
  if (text) return strip('warn', text);
  if (h.state === 'unavailable' && h.why === 'location') return strip('warn', locationText());
  if (h.state === 'storeBad') return strip('danger', S.helperStoreBad(h.path));
  if (h.state === 'failed') return strip('danger', h.error === 'environment' ? S.helperEnv : S.helperFailed(h.error));
  return '';
};
// Why a grant of rights is refused from this place (a portable copy, docs/portable.md): the text for `appInfo.location`.
const locationText = () => {
  const l = state.info.location, T = S.helperLocation;
  if (!l) return S.helperState.unavailable;
  return l.kind === 'shared' ? T.shared(l.path) : l.kind === 'unknown' ? T.unknown(l.path) : T[l.kind] || S.helperState.unavailable;
};
// The popover row of the rights: hidden when this process is elevated already.
const helperRow = () => {
  const h = state.helper;
  if (state.info.elevated) return `<dt>${S.helperRow}</dt><dd><span>${S.rightsAdmin}</span></dd>`;
  const text = h.state === 'unavailable' && h.why === 'debug' ? S.helperDebug : h.state === 'unavailable' && h.why === 'location' ? locationText() : S.helperState[h.state] || h.state;
  const btn = h.state === 'on' ? `<button class="btn secondary" data-act="drop" ${dis()}>${S.dropAdmin}</button>`
    : ['off', 'refused', 'lost', 'failed', 'otherAccount'].includes(h.state) ? grantBtn() : '';
  return `<dt id="helper-label">${S.helperRow}</dt><dd id="helper-control" tabindex="-1" aria-labelledby="helper-label helper-state"><span id="helper-state">${esc(text)}</span>${btn}</dd>`;
};
// The uninstaller left files for Windows to delete at the next restart (`native.restartFinishes`, docs/locked.md); not shown when the exit code already asked for a restart.
const restartStrip = (op) => ((op.native?.restartFinishes || 0) > 0 && !op.native.rebootRequired && op.status !== 'pendingReboot' ? strip('info', S.rebootFinishes(op.native.restartFinishes)) : '');
const locksStrip = (op) => {
  const out = [];
  const L = state.locks?.opId === op.id ? state.locks : null;
  if (L?.loading) out.push(strip('info', S.locksLoading));
  else if (L?.error) out.push(strip('warn', S.locksError(L.error)));
  else if (L?.items && uniqueHolders(L.items).length) {
    const hs = uniqueHolders(L.items);
    const closable = L.items.every((l) => !l.reasons && l.holders.every((h) => !h.block));
    out.push(closable ? strip('warn', S.locksStrip(hs.map(holderName).join(', ')), `<button class="btn secondary" data-act="close-ask" ${dis()}>${S.closeRetry}</button>`) : strip('warn', S.locksBlocked));
  }
  const ci = state.closeInfo?.op.id === op.id ? state.closeInfo : null;
  if (ci) {
    if (ci.closed.length) out.push(strip('info', S.closedSummary(ci.closed.map(holderName).join(', '))));
    if (ci.stillRunning.length) out.push(strip('warn', S.notClosed(ci.stillRunning.map(holderName).join(', '))));
    if (ci.restartError) out.push(strip('warn', S.restartFailed));
  }
  if (op.continueAfterReboot) {
    out.push(strip('info', state.info.bootMs > op.continueAfterReboot ? S.afterRebootStrip : S.retryAfterRebootSet, `<button class="link" data-act="remind-off">${S.retryAfterRebootOff}</button>`));
  } else if (op.items.some((i) => ['locked', 'accessDenied'].includes(i.status)) && !restoreDone(op) && !op.backupDeleted) {
    out.push(strip('info', S.rebootHint, `<button class="btn secondary" data-act="remind-on" ${dis()}>${S.retryAfterReboot}</button>`));
  }
  return out.join('');
};
// The operation's folder when this window knows its store (an elevated window does not know where the user store is).
const opFolder = (op) => { const base = op.protected ? state.info.protectedDir : state.info.protected ? null : state.info.dataDir; return base ? `${base}\\operations\\${op.id}` : null; };
const purgeStrip = (op) => {
  if (!op.backupDeleted) return '';
  if (!purgeLeft(op)) return strip('info', S.purgedStrip(fmtDate(op.backupDeleted)));
  const dir = opFolder(op);
  return strip('warn', S.purgeUnfinished, dir ? `<button class="btn secondary" data-act="folder" data-path="${esc(dir)}">${S.openFolder}</button>` : '');
};
const itemGroup = (op, i) => {
  const c = op.plan?.candidates.find((x) => x.id === i.candidateId);
  if (c) return c.group;
  if (i.target.type === 'regRevert') return envList({ target: i.target, ident: i.regBackup, group: 'registry' }) ? 'registry' : 'revert';
  if (isSystem(i.target)) return 'services';
  if (i.target.type === 'firewallRule') return 'firewall';
  if (traceOf(i.target, i.regBackup)) return 'traces';
  // A rescan replaces the plan. Recognize Classes records the broad walk can own.
  if (/^Classes\\(?:[^\\]+\\DefaultIcon|(?:TypeLib|Applications)\\[^\\]+|.+\\shell\\[^\\]+)$/i.test(sandboxPath(i.target.key))) return 'registry';
  if (['regKey', 'regValue'].includes(i.target.type) && /\\classes\\(?!local settings)/i.test(i.target.key.path)) return 'handlers';
  return i.target.type === 'path' ? (/\.lnk$/i.test(i.target.path) ? 'shortcuts' : 'programFiles') : 'registry';
};

const resultCandidate = (op, i) => ({ target: i.target, ident: i.regBackup, group: itemGroup(op, i), result: true });

// ---------- views ----------
const views = {};
const dis = () => (state.busy ? 'disabled' : '');

views.list = () => (state.tab === 'history' ? viewHistory() : state.tab === 'startup' ? viewStartup() : state.tab === 'browser' ? viewBrowser() : viewPrograms());

// The programs workspace (docs/redesign.md): the heading with its count, the toolbar, the list and, when the window is wide enough, the detail panel
// beside it. A window below 800 px shows the panel as a focused view (view 'card') with "Назад".
function viewPrograms() {
  const focused = state.view === 'card';
  const side = wide() && !focused;
  const ready = state.apps && !state.appsError;
  if (focused) return { html: `<div class="pws"><div class="stripbox"><button class="link back" data-act="home">${ic('\uE76B')} ${S.back}</button></div><div class="pbody solo">${panelHtml()}</div></div>`, bar: '', cls: 'fixed' };
  const refresh = `<button class="iconbtn edge" data-act="reload" aria-label="${S.refresh}" title="${S.refreshTip}" aria-keyshortcuts="F5" ${dis()}>${ic('\uE72C')}</button>`;
  const head = `<div class="phead"><div class="ttl"><h1 class="display">${S.homeTitle}</h1><span class="cbadge num" id="cbadge" aria-hidden="true"></span></div><div class="acts">${ready ? programViews.button() : ''}${pickBtn()}${refresh}</div></div>
    <p class="subtitle hideshort">${S.homeSub}</p><p class="sr" id="count" role="status"></p>`;
  const hiddenToggle = `<label class="check"><input type="checkbox" data-act="show-hidden" ${state.showHidden ? 'checked' : ''} ${dis()}> ${S.showHidden}</label>`;
  const searchHtml = ready ? `<div class="search"><label class="sr" for="q">${S.searchPlaceholder}</label>${ic('\uE721')}<input id="q" type="search" autocomplete="off" placeholder="${S.searchPlaceholder}" title="${S.tipSearch}" value="${esc(state.filters.query)}"><span class="kbdhint" aria-hidden="true">${S.searchHint}</span></div>` : '';
  let body;
  if (state.appsError) {
    body = `<div class="strip danger"><span>${S.loadError}: ${esc(state.appsError)}</span><button class="btn secondary" data-act="reload">${S.retry}</button></div>`;
  } else if (!state.apps) {
    body = loadingBlock(S.loadingRegistry);
  } else {
    body = `<div id="list" data-rove="button[data-act=open], input[data-act=pick], [role=note][data-id]" data-before="#q" aria-label="${S.homeTitle}"></div>`;
  }
  return { html: `<div class="pws"><div class="stripbox">${storeStrip()}${helperStrip()}</div>${head}<div class="toolbar">${searchHtml}${sourceMenu()}${hiddenToggle}${sortMenu()}</div>
    <div class="stripbox">${ready ? programViews.summary() : ''}${packagesErrorLine()}${pickHint()}</div><div class="pbody ${side ? '' : 'solo'}"><div id="listcol">${body}</div>${side ? panelHtml() : ''}</div></div>`, bar: side ? '' : pickBar(), cls: 'fixed' };
}

// The source filter and the sort order are menus (role=menu, arrows, Escape returns to the button); the source one is shown when the list has packages.
const mgrKind = (a) => a.manager?.kind || null;
const menuBtn = (id, act, label, open, extra = '') => `<button class="btn secondary" id="${id}" data-act="${act}" aria-haspopup="menu" aria-expanded="${open}" ${extra} ${dis()}>${label} ${ic('\uE70D')}</button>`;
const menuItem = (act, attrs, label, checked) => `<button role="menuitemradio" class="menuitem" aria-checked="${checked}" data-act="${act}" ${attrs}>${esc(label)}${checked ? `<span class="tick ic" aria-hidden="true">\uE73E</span>` : ''}</button>`;
const sourceMenu = () => {
  if (!state.apps || state.appsError) return '';
  const has = { all: true, programs: true, store: state.apps.some((a) => a.package), scoop: state.apps.some((a) => mgrKind(a) === 'scoop'), choco: state.apps.some((a) => mgrKind(a) === 'chocolatey') };
  // A refresh can lose the last package or manager entry. Keep the current filter visible and reversible.
  const { source } = state.filters;
  const ids = programSources.filter((id) => has[id] || id === source);
  if (ids.length < 3 && source === 'all') return '';
  const label = programViews.sourceLabels;
  const open = state.menu === 'source';
  return `<div class="menuwrap">${menuBtn('srcmenu', 'source-menu', esc(label[source] || S.allSources), open, `aria-label="${esc(S.filterLabel)}: ${esc(label[source] || S.allSources)}"`)}${open
    ? `<div class="menu left" id="srcmenulist" role="menu" aria-label="${S.filterLabel}" data-rove="button[role=menuitemradio]">${ids.map((id) => menuItem('source', `data-source="${id}" data-id="${id}"`, label[id], source === id)).join('')}</div>` : ''}</div>`;
};
const sortLabels = () => ({ name: S.sortName, size: S.sortSize, date: S.sortDate });
const sortMenu = () => {
  if (!state.apps || state.appsError) return '';
  const open = state.menu === 'sort', L = sortLabels(), cur = L[state.sort.key];
  return `<div class="menuwrap">${menuBtn('sortmenu', 'sort-menu', `${S.sortChoose}: ${esc(cur)}`, open, `aria-label="${esc(S.sortMenuLabel(cur, state.sort.dir))}"`)}${open
    ? `<div class="menu left" id="sortmenulist" role="menu" aria-label="${S.sortLabel}" data-rove="button[role=menuitemradio]">${Object.entries(L).map(([k, t]) => menuItem('sort', `data-key="${k}" data-id="${k}"`, t, state.sort.key === k)).join('')}</div>` : ''}</div>`;
};
const packagesErrorLine = () => {
  const raw = state.packagesError;
  if (!raw) return wingetLine();
  const reason = osText(raw) || (/\b0x80070005\b/i.test(raw) ? S.osErrors[5] : '');
  return strip('info', S.packagesError(reason), `<button class="btn secondary" data-act="reload">${S.retry}</button>`, raw) + wingetLine();
};
// The winget read of the list (docs/package-managers.md): a note while it runs, the code of why it did not, what it found.
const wingetLine = () => (state.wingetBusy ? `<p class="muted" role="status">${S.wingetReading}</p>` : state.wingetErr ? strip('info', S.errors[state.wingetErr] || S.wingetFailed, `<button class="btn secondary" data-act="winget-load">${S.retry}</button>`) : '');

const backupNote = (s) => (s.backupDeleted ? (s.hasBackup ? S.purgeUnfinishedShort : S.backupDeletedShort) : s.backupBytes ? S.backupSize(fmtSize(s.backupBytes)) : '');
const historyFiltered = () => state.hfilter !== 'all' || state.hstore !== 'all' || !!state.hquery;
const historySelect = (id, label, options) => `<select id="${id}" aria-label="${esc(label)}">${Object.entries(options)
  .map(([k, v]) => `<option value="${k}" ${k === state[id] ? 'selected' : ''}>${esc(v)}</option>`).join('')}</select>`;
function viewHistory() {
  const head = `<div class="head"><div><h1 class="display">${S.historyTitle}</h1><p class="subtitle">${S.historySub}</p></div></div>`;
  let body;
  if (state.historyError) body = `${strip('danger', state.historyError)}`;
  else if (!state.history) body = loadingBlock(S.loadingHistory);
  else if (!state.history.length) body = `<div class="card muted">${S.historyEmpty}</div>`;
  else {
    body = `<div class="toolbar" id="history-tools"><div class="search"><label class="sr" for="hq">${S.historySearch}</label>${ic('')}<input id="hq" type="search" autocomplete="off" placeholder="${S.historySearch}" title="${S.tipSearch}" value="${esc(state.hquery)}"></div>
      ${historySelect('hfilter', S.historyFilter, S.historyFilters)}${historySelect('hstore', S.historyStore, S.historyStores)}</div>
      <div class="hmeta"><p class="count" id="hcount" role="status"></p><button class="link" data-act="history-reset" ${historyFiltered() ? '' : 'hidden'}>${S.historyReset}</button></div>
      <div id="hlist" data-rove="button.card.row, .card.row > .iconbtn" data-before="#hq"></div>`;
  }
  return { html: `<div class="col">${storeStrip()}${helperStrip()}${head}${body}</div>`, bar: '' };
}


// ---------- startup manager (docs/startup.md) ----------
const SGROUPS = ['run', 'folder', 'package', 'task', 'service'];
const sgroupOf = (e) => (['run', 'runOnce', 'policy'].includes(e.kind) ? 'run' : e.kind);
const sEntry = (id) => state.startup?.entries.find((e) => e.id === id);
// A machine row or a service is changed with administrator rights (the window's own or the helper's); the sandbox's helper counts like the real one.
const sLacksRights = (e) => e.scope === 'machine' && !state.info.elevated && !helperOn();
// What the row shows instead of a switch: why it is only shown (a report-only reason, or a block of the core).
const sNoSwitch = (e) => (e.reportOnly ? S.startupReadOnly[e.reportOnly] || S.startupPills.readonly : e.blocks.length ? S.startupBlock[e.blocks[0].code] || S.startupPills.protected : e.state === 'unknown' ? S.startupReadOnly.flags : '');
// Signatures (docs/signatures.md): display only, never a block or a permission. `SIG_OFFLINE_BUILD` is the Windows build of the lab run `sig-offline` that proved
// the no-network claim; the page never says "без сети" about the check before it passes.
// shortcut: the lab did not demonstrate the download of a missing Microsoft root (Windows never attempted it in the guest), so the line claims only revocation and issuer certificates, upgrade: a control that fires on a real machine or a newer build.
const SIG_OFFLINE_BUILD = '26100.10075'; // run 20261212-044355, docs/lab-scenarios-security.md
// `SIG_CONTAINER_BUILD` is the Windows build of the lab run `sig-container` that proved the isolation (docs/signatures.md); the page never says "изолированном" before it passes.
const SIG_CONTAINER_BUILD = '26100.10075'; // run 20261212-131032, docs/lab-scenarios-security.md
const looksMs = (g) => !g.microsoft && /microsoft/i.test(visRaw(g.name));
const sigLine = (g) => (g.state === 'valid' ? S.sigValid(visRaw(g.name)) : g.state === 'none' ? S.sigNone : g.state === 'bad' ? S.sigBad[g.why] || S.sigBad.malformed : g.state === 'untrusted' ? S.sigUntrusted[g.why] || S.sigUntrusted.other : S.sigSkip[g.why] || S.sigSkip.failed);
const sigKey = (p) => String(p).toLowerCase();
const sigOf = (e) => (e.file ? state.sigs.get(sigKey(e.file)) : undefined);
// A row of the Windows folder stays visible with system rows hidden when its file is unsigned, badly signed, untrusted or signed by a non-Microsoft
// certificate; `unchecked` never unhides a row. The check looks at the host of a service or a task, not at its DLL (docs/signatures.md).
const sysOdd = (e) => { const g = sigOf(e); return !!g && (['none', 'bad', 'untrusted'].includes(g.state) || (g.state === 'valid' && !g.microsoft)); };
const sVisible = (e) => state.sshowSystem || !e.system || sysOdd(e);
const sMatch = (e, q) => !q || [e.name, e.command, e.owner?.name || '', sigOf(e)?.name || ''].some((t) => t.toLowerCase().includes(q));
function sPills(e) {
  const P = S.startupPills, out = [];
  if (e.fileState === 'gone') out.push(['danger', P.broken]);
  if (e.fileState === 'unavailable') out.push(['warn', P.unavailable]);
  if (e.system) out.push(['muted', P.system]);
  const g = sigOf(e);
  if (g?.state === 'none') out.push(['warn', P.unsigned]);
  if (g?.state === 'bad') out.push(['danger', P.sigBad]);
  if (g?.state === 'untrusted' && g.why === 'distrusted') out.push(['danger', P.distrusted]);
  if (e.kind === 'runOnce') out.push(['muted', P.once]);
  if (e.kind === 'policy') out.push(['muted', P.policy]);
  if (e.kind === 'package') out.push(['muted', S.pkgState[e.pkgState] || S.pkgState.unknown]);
  if (e.start?.triggered) out.push(['muted', P.triggered]);
  if (e.scope === 'machine' && e.kind !== 'service' && e.kind !== 'task') out.push(['muted', P.machine]);
  if (e.scope === 'machine' && sLacksRights(e) && !e.reportOnly && !e.blocks.length) out.push(['warn', P.rights]);
  const why = sNoSwitch(e);
  if (why) out.push(['muted', e.reportOnly ? P.readonly : P.protected]);
  return out.map(pill).join('');
}
function sSecond(e) {
  const bits = [e.command];
  if (e.kind === 'task' && e.trigger) bits.push(S.startupTrigger[e.trigger]);
  if (e.kind === 'service' && e.start?.delayed) bits.push(S.startupServiceDelayed);
  if (e.lastRunMs) bits.push(S.startupLastRun(fmtDate(e.lastRunMs)));
  if (e.disabledMs && e.state === 'off') bits.push(S.startupDisabledAt(fmtDate(e.disabledMs)));
  const g = sigOf(e);
  if (g?.state === 'valid') bits.push(looksMs(g) ? S.sigLooksMs : S.startupSigner(visRaw(g.name)));
  if (g?.state === 'untrusted' && g.why !== 'distrusted') bits.push(S.startupSigUntrusted);
  if (e.system && sysOdd(e) && !state.sshowSystem) bits.push(S.startupSysShown);
  return bits.filter(Boolean).join(' · ');
}
function startupRow(e) {
  const why = sNoSwitch(e), g = sigOf(e), tip = [why || e.command, g && sigLine(g)].filter(Boolean).join('\n');
  const owner = e.owner ? `<span class="muted sowner" title="${esc(e.owner.name)}">${esc(e.owner.name)}</span>` : '<span class="sowner"></span>';
  const head = `<span class="grow"><div class="nameline"><span class="name">${esc(e.name)}</span>${sPills(e)}</div><div class="muted hideshort sline" title="${esc(tip)}">${esc(why && e.reportOnly ? `${why} · ${sSecond(e)}` : sSecond(e))}</div></span>${owner}`;
  if (why) return `<div class="card row srow ro" data-act="sro" data-id="${esc(e.id)}" tabindex="-1" aria-label="${esc(`${e.name}: ${why}`)}">${head}<span class="chkgap"></span></div>`;
  const on = e.state === 'on', lack = sLacksRights(e);
  return `<div class="card row srow" data-id="${esc(e.id)}">${head}<button role="switch" class="sw" aria-checked="${on}" ${lack ? 'aria-disabled="true"' : ''} data-act="stoggle" data-id="${esc(e.id)}" aria-label="${esc(S.startupSwitchLabel(e.name))}" ${state.sbusy === e.id ? 'aria-busy="true"' : ''}><span class="knob"></span></button></div>`;
}
function viewStartup() {
  const head = `<div class="head startup-head"><div><h1 class="display">${S.startupTitle}</h1><p class="subtitle hideshort">${S.startupSub}</p></div>
    <button class="btn secondary" data-act="startup-history" ${state.sbusy ? 'disabled' : ''}>${ic('\uE81C')} ${S.startupHistory.open}</button></div>`;
  const st = state.startup, nBroken = st ? st.entries.filter((e) => e.deletable && sVisible(e)).length : 0;
  const tool = st ? `<div class="toolbar"><div class="search"><label class="sr" for="sq">${S.startupSearch}</label>${ic('\uE721')}<input id="sq" type="search" autocomplete="off" placeholder="${S.startupSearch}" title="${S.tipSearch}" value="${esc(state.squery)}"></div>
    <label class="check"><input type="checkbox" data-act="show-system" ${state.sshowSystem ? 'checked' : ''}> ${S.startupShowSystem}</label>
    ${nBroken ? `<button class="btn secondary" data-act="startup-del-ask" ${dis()}>${S.startupDelBtn(nBroken)}</button>` : ''}</div>` : '';
  let body;
  if (state.startupError) body = `<div class="strip danger"><span>${S.startupLoadError}: ${esc(state.startupError)}</span><button class="btn secondary" data-act="startup-reload">${S.retry}</button></div>`;
  else if (!st) body = loadingBlock(S.startupLoading);
  else {
    const unread = st.unread.length ? strip('warn', [S.startupUnread(st.unread.length), st.unread.join('\n')]) : '';
    const rights = st.entries.some((e) => sLacksRights(e) && !e.reportOnly && sVisible(e)) ? strip('info', S.startupRights, grantBtn()) : '';
    const denied = state.sdenied ? strip('warn', S.startupDenied, `${grantBtn()}${helperOn() ? `<button class="btn secondary" data-act="startup-retry" ${dis()}>${S.startupRetry}</button>` : ''}`) : '';
    body = `${unread}${rights}${denied}<p class="count" id="scount" role="status"></p><div class="fine" id="ssig" role="status"></div><div id="slist" data-rove=".group-toggle, button[role=switch], .srow.ro" data-before="#sq"></div>`;
  }
  return { html: `<div class="col">${storeStrip()}${helperStrip()}${head}${tool}${body}</div>`, bar: '' };
}
function renderStartupList() {
  const list = $('#slist');
  if (!list || !state.startup) return;
  const q = state.squery.trim().toLowerCase(), all = state.startup.entries;
  const shown = all.filter((e) => sVisible(e) && sMatch(e, q)), hiddenSys = all.filter((e) => !sVisible(e)).length;
  $('#scount').textContent = S.startupCount(shown.length, state.sshowSystem ? 0 : hiddenSys);
  const files = [...new Set(all.filter((e) => e.fileState === 'present' && e.file).map((e) => sigKey(e.file)))];
  const unc = files.map((f) => state.sigs.get(f)).filter((g) => g?.state === 'unchecked');
  setHtml($('#ssig'), [state.sigBusy && S.startupSigChecking, state.sigFail && S.startupSigFailed, unc.length && S.startupSigUnchecked(unc.length), unc.some((g) => g.why === 'catalogUnavailable') && S.startupSigCatalog]
    .filter(Boolean).map((t) => `<div>${esc(t)}</div>`).join(''));
  const groups = SGROUPS.map((g) => [g, shown.filter((e) => sgroupOf(e) === g)]).filter(([, v]) => v.length);
  list.innerHTML = !all.length ? `<div class="card muted">${S.startupEmpty}</div>` : !groups.length ? `<div class="card muted">${S.nothingFound}</div>` : groups.map(([g, rows]) => {
    const open = !state.sclosed.has(g);
    return `<section class="sgroup"><h3><button class="group-toggle" data-act="sgroup" data-group="${g}" aria-expanded="${open}"><span class="chev">${ic(open ? '\uE70D' : '\uE76C')}</span><span class="grow"><span class="gname">${S.startupGroups[g]}</span></span><span class="muted">${S.startupGroupCount(rows.length)}</span></button></h3>${open ? rows.map(startupRow).join('') : ''}</section>`;
  }).join('');
  roveApply(list);
}
let startupSeq = 0;
async function loadStartup() {
  // Keep the exact rows (including seenDelete) being confirmed, even if the helper connects midway.
  if (state.sbusy || state.modal === 'startup-del') return;
  const seq = ++startupSeq;
  sigSeq++; // a check still running belongs to the old list: its answer is dropped and a new one follows
  set({ startup: null, startupError: null });
  try {
    const startup = await invoke('startup_list');
    if (seq !== startupSeq) return;
    set({ startup });
  } catch (e) { if (seq === startupSeq) set({ startupError: errText(e) }); return; }
  loadSigs();
}
// The signatures of the list's present files, one call at a time: a reload while a check runs waits for it (`sigAgain`); an answer of an older call is dropped.
// After a switch the rows keep the signer of their file (a switch does not change the file), so no new call.
let sigSeq = 0, sigAgain = false;
async function loadSigs() {
  if (state.sigBusy) { sigAgain = true; return; }
  const want = [...new Set((state.startup?.entries || []).filter((e) => e.fileState === 'present' && e.file).map((e) => e.file))];
  if (!want.length) return;
  const n = ++sigSeq;
  set({ sigBusy: true, sigFail: false });
  let got = null;
  try { got = await invoke('startup_sigs', { paths: want }); } catch { got = null; }
  if (n === sigSeq) {
    const m = new Map(state.sigs);
    for (const [p, g] of got || []) m.set(sigKey(p), g);
    set({ sigs: m, sigFail: !got, sigBusy: false });
  } else set({ sigBusy: false });
  if (sigAgain || n !== sigSeq) { sigAgain = false; loadSigs(); }
}
// What a failed switch means to the page: a stale binding reloads the list, "access denied" offers the rights, anything else is the usual error banner.
function startupFail(e, entry, on) {
  const code = /^(STARTUP_[A-Z]+)/.exec(String(e))?.[1];
  if (code === 'STARTUP_DENIED' && entry) { set({ sdenied: { id: entry.id, seen: entry.seen, on }, sbusy: null }); return; }
  if (String(e).startsWith('helper: administrator rights')) { set({ sbusy: null }); announce(S.startupNeedRights, true); return; }
  set({ sbusy: null, error: code ? S.startupErrors[code] || errText(e) : errText(e) });
  if (code === 'STARTUP_CHANGED') loadStartup();
}
async function startupApply(e, on, retry = false, request = null) {
  if (state.sbusy || state.busy) return;
  set({ sbusy: e.id, sdenied: null, toast: null });
  try {
    const r = request ? await invoke('startup_undo', { request }) : await invoke('startup_set', { id: e.id, seen: e.seen, on, retry });
    const entries = state.startup.entries.map((x) => (x.id === e.id && r.entry ? { ...r.entry, owner: x.owner } : x));
    const undo = r.entry && r.undo ? { id: e.id, seen: r.entry.seen, on: !on, request: r.undo } : null;
    set({ startup: { ...state.startup, entries }, sbusy: null, error: null, toast: { text: on ? S.startupToastOn(e.name) : S.startupToastOff(e.name), undo } });
    if (!r.entry) loadStartup();
    announce(S.startupNotStopped);
  } catch (err) { startupFail(err, request ? null : e, on); }
}
function startupBound(action, retry = false, confirmed = false) {
  if (!action || state.sbusy || state.busy || state.modal || state.view !== 'list' || state.tab !== 'startup') return;
  const e = sEntry(action.id);
  set({ toast: null, sdenied: null });
  if (!e || e.seen !== action.seen) return startupFail('STARTUP_CHANGED', null);
  if (!confirmed && e.kind === 'service' && !action.on) return set({ modal: 'startup-svc', sask: action });
  return startupApply(e, action.on, retry, action.request);
}
function startupToggle(id) {
  const e = sEntry(id);
  if (!e || state.sbusy) return;
  if (sLacksRights(e)) { announce(S.startupNeedRights, true); return; }
  const on = e.state !== 'on';
  if (e.kind === 'service' && !on) { set({ modal: 'startup-svc', sask: { id, seen: e.seen, on } }); return; }
  startupApply(e, on);
}
const sDeletable = () => (state.startup?.entries || []).filter((e) => e.deletable && sVisible(e));
// Run values and shortcuts are ticked, services and tasks are not (deleting those has effects beyond the entry).
function sDelOpen(only) {
  if (state.sbusy || state.busy || state.modal) return;
  set({ modal: 'startup-del', sdel: new Set(only ? [only] : sDeletable().filter((e) => ['run', 'runOnce', 'folder'].includes(e.kind)).map((e) => e.id)) });
}
async function startupDelete() {
  if (state.sbusy || state.busy || state.modal !== 'startup-del') return;
  const items = sDeletable().filter((e) => state.sdel.has(e.id)).map((e) => ({ id: e.id, seen: e.seenDelete }));
  if (!items.length || items.length !== state.sdel.size) return;
  set({ modal: null, busy: true, view: 'working', working: { title: S.workTitle.apply, sub: S.startupOpName } });
  try {
    const op = await invoke('startup_begin', { items });
    set({ op, plan: op.plan, busy: false });
    await runOp('apply', { opId: op.id, ids: op.plan.candidates.filter((c) => c.blocks.length === 0).map((c) => c.id), planMs: op.plan.createdMs }, 'apply');
  } catch (e) { set({ view: 'list', tab: 'startup', busy: false, working: null, error: errText(e) }); loadStartup(); }
}

// ---------- browser extension manager (docs/browser-extensions.md) ----------
const bEntry = (id) => state.browser?.entries.find((e) => e.id === id);
const bCanDelete = (e) => !!e?.deletable && e.kind !== 'force' && !e.blocks.length;
const bLacks = (e) => e.needsAdmin && !state.info.elevated && !helperOn();
const bMatch = (q, parts) => !q || parts.some((t) => String(t || '').toLowerCase().includes(q));
function bPills(e) {
  const P = S.browserPills, out = [['muted', S.browserKinds[e.kind] || e.kind]];
  if (e.state === 'broken') out.push(['danger', P.broken]);
  if (e.state === 'empty') out.push(['warn', P.empty]);
  if (e.scope === 'machine') out.push(['muted', P.machine]);
  if (bLacks(e) && bCanDelete(e)) out.push(['warn', P.rights]);
  if (e.blocks.length) out.push(['muted', P.blocked]);
  return out.map(pill).join('');
}
function browserEntryRow(e) {
  const why = e.blocks.length ? S.browserBlock[e.blocks[0].code] || S.browserPills.blocked : e.kind === 'force' ? S.browserBlock.browserPolicy : '';
  const second = [e.place, e.target, e.owner ? S.browserOwner(e.owner) : ''].filter(Boolean).join(' · ');
  const head = `<span class="grow"><div class="nameline"><span class="name">${esc(e.name)}</span>${bPills(e)}</div><div class="muted hideshort sline" title="${esc(second)}">${esc(why ? `${why} · ${second}` : second)}</div></span>`;
  if (!bCanDelete(e)) return `<div class="card row srow brow ro" data-act="bro" data-id="${esc(e.id)}" tabindex="-1" aria-label="${esc(`${e.name}: ${why}`)}">${head}<span class="chkgap"></span></div>`;
  return `<div class="card row srow brow" data-id="${esc(e.id)}">${head}<button class="btn secondary" data-act="browser-del-ask" data-id="${esc(e.id)}" aria-label="${esc(S.browserDelLabel(e.name))}" ${dis()}>${S.browserDel}</button></div>`;
}
const bReports = [];
function browserExtRow(b, p, x) {
  const i = bReports.push({ b, p, x }) - 1;
  const t = S.browserSources, s = x.sources || {};
  const policy = x.kind === 'policy' || s.policies?.length;
  const note = s.ambiguous ? t.ambiguous : policy ? t.policy : s.managed ? t.managed : '';
  const second = [x.id, x.version, S.browserExtKinds[x.kind], ...(s.owners || [])].filter(Boolean).join(' · ');
  const off = x.enabled === false ? pill(['muted', S.browserPills.disabled]) : '';
  const name = x.name || x.id;
  const open = b.exe && !note && !s.limited ? `<button class="btn secondary" data-act="browser-open" data-browser="${esc(b.key)}" data-profile="${esc(p.dir)}" data-id="${esc(x.id)}" data-name="${esc(b.name)}" title="${esc(S.browserOpenHint)}" aria-label="${esc(S.browserOpenLabel(name, b.name))}" ${dis()}>${S.browserOpen}</button>` : '';
  return `<div class="card row srow brow b-ext" data-id="x:${esc(b.key)}:${esc(p.dir)}:${esc(x.id)}"><span class="grow"><div class="nameline"><span class="name" title="${esc(name)}">${esc(name)}</span>${off}${note ? pill([s.ambiguous ? 'warn' : 'muted', note]) : ''}</div><div class="muted hideshort sline" title="${esc(second)}">${esc(second)}</div></span>
    <button class="link b-sources" data-act="browser-sources" data-index="${i}" data-id="${esc(x.id)}" aria-label="${esc(t.label(name, p.name))}">${t.open} ${ic('\uE76C')}</button>${open}</div>`;
}
function browserReport({ b, p, x }) {
  const s = x.sources || {}, t = S.browserSources;
  const line = (label, values, missing = t.none) => `<div><dt>${label}</dt><dd>${values?.length ? values.map((v) => `<bdi>${vis(v)}</bdi>`).join('') : missing}</dd></div>`;
  const notes = [s.ambiguous && t.ambiguousNote, (x.kind === 'policy' || s.policies?.length) && t.policyNote, s.managed && x.kind !== 'policy' && t.managedNote, s.limited && t.limited].filter(Boolean);
  const xpi = s.xpi ? line(t.xpi, [t.archive[s.xpi.state] || t.unknown, [s.xpi.name, s.xpi.version].filter(Boolean).join(' · ')].filter(Boolean)) : '';
  const body = `<div class="b-report" role="region" aria-label="${t.title}" tabindex="0"><p class="b-title">${vis(x.name || x.id)}</p>
    ${notes.map((n) => `<p class="b-note">${n}</p>`).join('')}
    <dl>${line(t.profile, [`${b.name} · ${p.name}`, p.name !== p.dir && p.dir].filter(Boolean))}
    ${line(t.id, [x.id])}${line(t.origin, [S.browserExtKinds[x.kind] || t.unknown])}${line(t.versions, x.version ? [x.version] : [], t.unknown)}
    ${line(t.policies, s.policies, x.kind === 'policy' ? t.policy : t.none)}${line(t.registrations, s.registrations)}
    ${line(t.hosts, s.hosts)}${line(s.owners?.length > 1 ? t.several : t.owners, s.owners, t.noOwner)}${xpi}</dl>
    ${s.owners?.length ? `<p class="muted">${t.ownerNote}</p>` : ''}<p class="muted">${t.readonly}</p></div>`;
  return dialogHtml({ title: t.title, body });
}
const bDeletable = () => (state.browser?.entries || []).filter(bCanDelete);
const bBroken = () => bDeletable().filter((e) => e.state !== 'ok');
// Nothing is ticked beforehand: only the row the user asked about.
const bDelOpen = (only) => set({ modal: 'browser-del', bdel: new Set(only ? [only] : []) });
const bMixed = () => new Set(bDeletable().filter((e) => state.bdel?.has(e.id)).map((e) => e.scope)).size > 1;
function viewBrowser() {
  const head = `<div class="head"><div><h1 class="display">${S.browserTitle}</h1><p class="subtitle hideshort">${S.browserSub}</p></div></div>`;
  const br = state.browser, nBroken = br ? bBroken().length : 0;
  const tool = br ? `<div class="toolbar"><div class="search"><label class="sr" for="bq">${S.browserSearch}</label>${ic('\uE721')}<input id="bq" type="search" autocomplete="off" placeholder="${S.browserSearch}" title="${S.tipSearch}" value="${esc(state.bquery)}"></div>
    ${nBroken ? `<button class="btn secondary" data-act="browser-del-ask" ${dis()}>${S.browserDelBtn(nBroken)}</button>` : ''}</div>` : '';
  let body;
  if (state.browserError) body = `<div class="strip danger"><span>${S.browserLoadError}: ${esc(state.browserError)}</span><button class="btn secondary" data-act="browser-reload">${S.retry}</button></div>`;
  else if (!br) body = loadingBlock(S.browserLoading);
  else {
    const unread = br.unread.length ? strip('warn', [S.browserUnread(br.unread.length), br.unread.join('\n')]) : '';
    const elev = br.elevated ? strip('info', S.browserElevated) : '';
    const run = br.browsers.filter((b) => b.running).map((b) => b.name);
    const running = run.length ? strip('warn', S.browserRunning(run.join(', '))) : '';
    const rights = br.entries.some((e) => bLacks(e) && bCanDelete(e)) ? strip('info', S.browserRights, grantBtn()) : '';
    body = `${unread}${elev}${running}${rights}<p class="count" id="bcount" role="status"></p><div id="blist" data-rove=".group-toggle, .brow button, .brow.ro" data-before="#bq"></div>`;
  }
  return { html: `<div class="col">${storeStrip()}${helperStrip()}${head}${tool}${body}</div>`, bar: '' };
}
function renderBrowserList() {
  const list = $('#blist');
  if (!list || !state.browser) return;
  const q = state.bquery.trim().toLowerCase(), br = state.browser;
  bReports.length = 0;
  const section = (g, title, rows, inner) => {
    const open = !state.bclosed.has(g);
    return `<section class="sgroup"><h3><button class="group-toggle" data-act="bgroup" data-group="${esc(g)}" aria-expanded="${open}"><span class="chev">${ic(open ? '\uE70D' : '\uE76C')}</span><span class="grow"><span class="gname">${esc(title)}</span></span><span class="muted">${S.browserGroupCount(rows)}</span></button></h3>${open ? inner : ''}</section>`;
  };
  const parts = [];
  for (const b of br.browsers) {
    const profs = b.profiles.map((p) => ({ p, xs: p.extensions.filter((x) => {
      const s = x.sources || {};
      return bMatch(q, [x.name, x.id, p.name, p.dir, b.name, s.xpi?.name, ...(s.owners || []), ...(s.hosts || []), ...(s.registrations || []), ...(s.policies || [])]);
    }) })).filter(({ p, xs }) => xs.length || (!q && (p.unread || !p.extensions.length)));
    const total = profs.reduce((n, { xs }) => n + xs.length, 0);
    if (q && !total) continue;
    const inner = [b.unread ? `<div class="card muted">${esc(S.browserProfileUnread[b.unread] || b.unread)}</div>` : '', !b.unread && !b.profiles.length ? `<div class="card muted">${S.browserNoProfile}</div>` : '']
      .concat(profs.map(({ p, xs }) => `<h4 class="subgroup">${esc(p.name)}</h4>${p.unread ? `<div class="card muted">${esc(S.browserProfileUnread[p.unread] || p.unread)}</div>` : xs.length ? xs.map((x) => browserExtRow(b, p, x)).join('') : `<div class="card muted">${S.browserProfileEmpty}</div>`}`)).join('');
    parts.push(section(`b:${b.key}`, b.name, total, inner));
  }
  const regs = br.entries.filter((e) => bMatch(q, [e.name, e.place, e.target, e.owner]));
  const plain = regs.filter((e) => !e.owner), linked = regs.filter((e) => e.owner);
  if (plain.length) parts.push(section('reg', S.browserGroupReg, plain.length, plain.map(browserEntryRow).join('')));
  if (linked.length) parts.push(section('link', S.browserGroupLink, linked.length, linked.map(browserEntryRow).join('')));
  $('#bcount').textContent = S.browserCount(br.entries.length);
  list.innerHTML = parts.length ? parts.join('') : `<div class="card muted">${q ? S.nothingFound : S.browserEmpty}</div>`;
  roveApply(list);
}
let browserSeq = 0;
async function loadBrowser() {
  if (state.modal === 'browser-del' || state.modal === 'browser-sources') return;
  const seq = ++browserSeq;
  set({ browser: null, browserError: null });
  try {
    const browser = await invoke('browser_list');
    if (seq === browserSeq) set({ browser });
  } catch (e) { if (seq === browserSeq) set({ browserError: errText(e) }); }
}
async function browserOpen(browser, profile, id, name) {
  try {
    await invoke('browser_open', { browser, profile, extId: id });
    set({ toast: { text: S.browserOpened(name) } });
  } catch (e) {
    const code = /(BROWSER_[A-Z]+)/.exec(String(e))?.[1];
    set({ error: code ? S.browserErrors[code] || errText(e) : errText(e) });
  }
}
async function browserDelete() {
  if (bMixed()) return;
  const items = bDeletable().filter((e) => state.bdel.has(e.id)).map((e) => ({ id: e.id, seen: e.seen }));
  if (!items.length) return;
  set({ modal: null, busy: true, view: 'working', working: { title: S.workTitle.apply, sub: S.browserOpName } });
  try {
    const op = await invoke('browser_begin', { items });
    set({ op, plan: op.plan, busy: false });
    await runOp('apply', { opId: op.id, ids: op.plan.candidates.filter((c) => !isBlocked(c)).map((c) => c.id), planMs: op.plan.createdMs }, 'apply');
  } catch (e) {
    const code = /(BROWSER_[A-Z]+)/.exec(String(e))?.[1];
    const needs = String(e).startsWith('helper: administrator rights');
    set({ view: 'list', tab: 'browser', busy: false, working: null, error: needs ? S.browserNeedRights : code ? S.browserErrors[code] || errText(e) : errText(e) });
    loadBrowser();
  }
}
// The review's usage line: where the extension ids of the offered Browser candidates are installed (read from the profile files, never written).
async function loadBrowserUsage(plan) {
  const ids = (plan?.candidates || []).filter((c) => c.group === 'browser').map((c) => (c.target.type === 'regValue' ? c.target.name : String(c.target.key?.path || '').split('\\').pop())).filter(Boolean);
  if (!ids.length) return;
  try { const busage = await invoke('browser_usage', { ids }); if (state.plan === plan) set({ busage }); } catch { /* the line is a hint only */ }
}

// When the sweep deletes a row's backup: past due, or within 7 days (the next start of the program that owns the row's store). The store's period is
// the one the core reports for it (`state.bk`); the row's age starts at `retentionFromMs`.
// shortcut: the mark is computed here from the time the core reported and may differ from the sweep (another instance running, the protected
// sweep only at the end of a helper session or in an elevated window); upgrade: let the core list what the next sweep would delete.
function policyNote(w, day) {
  if (!w) return '';
  if (w.unknown) return S.historyRuleUnknown;
  if (w.off) return S.historyManual;
  const date = w.at ? fmtDate(w.at, day ?? new Intl.DateTimeFormat('ru-RU', dayOptions)) : '';
  return [S.historyPolicy(w.days), !date ? S.historyNoDate : w.due ? S.historyExpired(date) : S.histDueAfter(date)].join(' · ');
}
function stepNote(r) {
  if (!r) return '';
  const last = S.historySteps[r.last];
  return [last && S.historyStep(last), S.recoveryNext[r.next]].filter(Boolean).join(' · ');
}
const historyRow = ({ h, due }, stamp, day) => {
  if (h.type === 'unavailable') {
    return `<div class="card row hrow"><span class="tile sm warn">${ic('\uE7BA')}</span>
      <span class="grow"><div class="name">${S.storeName(h.protected)}</div><div class="muted">${S.historyUnavailable}</div></span>
      <button class="iconbtn" data-act="history-refresh" title="${S.historyRefresh}" aria-label="${S.historyRefresh}">${ic('\uE72C')}</button></div>`;
  }
  if (h.type === 'broken' || h.duplicate) {
    return `<div class="card row hrow"><span class="tile sm warn">${ic('\uE7BA')}</span>
      <span class="grow"><div class="name">${esc(h.op?.id || h.id)} · ${S.storeName(h.op?.protected ?? h.protected)}</div>
      <div class="muted">${h.duplicate ? S.historyDuplicate : S.historyBroken}</div>${h.path ? `<div class="muted mono">${esc(h.path)}</div>` : ''}</span>
      ${pill(['danger', S.broken])}
      ${h.path ? `<button class="iconbtn" data-act="folder" data-path="${esc(h.path)}" title="${S.openFolder}" aria-label="${S.openFolder}">${ic('\uE8B7')}</button>` : ''}</div>`;
  }
  if (h.type === 'upgrade') {
    const u = h.up;
    return `<button class="card row" data-act="open-upgrade" data-id="${esc(u.id)}">
      <span class="tile letter sm">${letter(u.name)}</span>
      <span class="grow"><div class="name">${esc(u.name)}</div><div class="muted">${esc([fmtDate(u.startedMs, stamp), S.storeName(false), S.histUpgrade(u.fromVersion, u.toVersion)].join(' · '))}</div></span>
      ${pill(['muted', S.upgradePill])}${pill([u.status === 'done' ? 'accent' : u.status === 'failed' ? 'danger' : 'warn', S.upgradeStatus[u.status] || u.status])}${ic('\uE76C')}</button>`;
  }
  const op = h.op, r = op.recovery;
  const warning = due?.due ? (due.mine ? S.histDueOwn : op.protected ? S.histDueAdmin : S.histDueNormal) : '';
  const meta = [fmtDate(op.createdMs, stamp), S.storeName(op.protected), op.provision ? '' : S.objects(op.itemCount),
    op.backupDeleted ? backupNote(op) : op.backupBytes ? S.historyEstimate(fmtSize(op.backupBytes)) : r?.captured ? S.historySettings : ''];
  const badges = [
    r?.interrupted && ['warn', S.historyInterrupted], due?.soon && ['warn', S.histDuePill], op.package && ['muted', S.srcStore], op.provision && ['muted', S.provHistPill],
    op.forced && ['warn', S.forcedPill], op.uninstallerMissing && ['muted', S.noUninstallerOpPill], op.startup && ['muted', S.startupOpPill],
    op.browser && ['muted', S.browserOpPill], r?.permanent && ['warn', S.noCopyPill[1]], S.opStatusPill[op.status] || ['muted', op.status],
  ].filter(Boolean);
  return `<button class="card row hrow" data-act="open-op" data-id="${esc(op.id)}" title="${esc(op.id)}" data-protected="${!!op.protected}">
    <span class="tile letter sm">${letter(op.appName)}</span>
    <span class="grow"><span class="htop"><span class="name">${esc(op.startup ? S.startupOpName : op.browser ? S.browserOpName : op.appName)}</span>
      <span class="hbadges">${badges.map((b) => pill(b)).join('')}</span></span>
      <span class="muted">${esc(meta.filter(Boolean).join(' · '))}</span>
      ${due ? `<span class="muted${due.soon ? ' hwarn' : ''}">${esc([policyNote(due, day), warning].filter(Boolean).join(' · '))}</span>` : ''}
      ${r && (r.interrupted || r.next !== 'none') ? `<span class="hnext">${esc(stepNote(r))}</span>` : ''}</span>${ic('\uE76C')}</button>`;
};

// Keep failures visible as separate rows. A duplicate operation ID is never resolved by guessing a store.
// The count, duplicate IDs and coverage always come from the complete response. Only the DOM work is split.
let historyBatch = null;
function stopHistoryBatch() {
  if (historyBatch) clearTimeout(historyBatch.timer);
  historyBatch = null;
}
function appendHistory(batch, finish = false) {
  if (historyBatch !== batch || !batch.list.isConnected) return;
  const { list, rows, stamp, day } = batch;
  const end = finish ? rows.length : Math.min(rows.length, batch.at + 96);
  list.insertAdjacentHTML('beforeend', rows.slice(batch.at, end).map((row) => historyRow(row, stamp, day)).join(''));
  batch.at = end;
  roveApply(list);
  if (end < rows.length) {
    list.setAttribute('aria-busy', 'true');
    batch.timer = setTimeout(() => appendHistory(batch), 0);
  } else {
    list.removeAttribute('aria-busy');
    stopHistoryBatch();
  }
}
function renderHistoryList(restorePosition = false) {
  stopHistoryBatch();
  const list = $('#hlist');
  if (!list || !state.history) return;
  const q = state.hquery.trim().toLowerCase(), now = Date.now(), counts = new Map();
  for (const h of state.history) {
    const id = h.op?.id || h.id;
    if (id) counts.set(id, (counts.get(id) || 0) + 1);
  }
  const rows = [];
  let bytes = 0, count = 0, incomplete = false;
  for (const entry of state.history) {
    // A name or state filter cannot rule out matches in a store we could not read.
    if (entry.type === 'unavailable' && historyMatches(entry, '', state.hstore, 'all')) incomplete = true;
    const h = counts.get(entry.op?.id || entry.id) > 1 ? { ...entry, duplicate: true } : entry;
    const due = h.op && backupWindow(h.op, state.bk, state.info.protected, now);
    if (!historyMatches(h, q, state.hstore, state.hfilter, due)) continue;
    if (h.type !== 'unavailable') count++;
    if (h.op && !h.op.backupDeleted) bytes += h.op.backupBytes || 0;
    rows.push({ h, due });
  }
  $('#hcount').textContent = S.historyCount(count) + (bytes ? S.historyTotal(fmtSize(bytes)) : '') + (incomplete ? S.historyIncomplete : '');
  $('[data-act="history-reset"]').hidden = !historyFiltered();
  // One pair per render avoids two locale lookups per row and picks up time-zone changes on refresh.
  const stamp = new Intl.DateTimeFormat('ru-RU', stampOptions), day = new Intl.DateTimeFormat('ru-RU', dayOptions);
  list.removeAttribute('aria-busy');
  if (!rows.length) {
    list.innerHTML = `<div class="card muted">${incomplete ? S.historyNoMatch : S.nothingFound}</div>`;
    return;
  }
  list.replaceChildren();
  historyBatch = { list, rows, stamp, day, at: 0 };
  appendHistory(historyBatch, restorePosition || !!state.fromHistory || rows.length <= 160);
}

// Constructing the same locale comparison inside the sort loop dominates filtering long program lists.
const nameCollator = new Intl.Collator('ru', { numeric: true, sensitivity: 'base' });
// Missing values (no size, no date) go last in both directions; equal values fall back to the name.
const sortApps = (apps) => {
  const { key, dir } = state.sort, m = dir === 'asc' ? 1 : -1;
  // Validate a date once per row, not for each comparison.
  const days = key === 'date' && new Map(apps.map((a) => [a, installedDay(a.installDate)]));
  const val = { name: (a) => a.displayName, size: (a) => sizeBytes(a), date: (a) => days.get(a) }[key];
  const byName = (a, b) => nameCollator.compare(a.displayName, b.displayName);
  return [...apps].sort((a, b) => {
    const x = val(a), y = val(b);
    if (x == null || x === '') return y == null || y === '' ? byName(a, b) : 1;
    if (y == null || y === '') return -1;
    const c = key === 'name' ? byName(a, b) : x < y ? -1 : x > y ? 1 : 0;
    return m * c || (key === 'name' ? 0 : byName(a, b));
  });
};
// A program's size in bytes: the registry's estimate, or the installed size of a package once `package_sizes` answered.
// shortcut: lazy package sizes last for the session per family, full name and path. Invalidate sooner if installs change in place without updating.
function sizeBytes(a) {
  if (a.estimatedSizeKb != null) return a.estimatedSizeKb * 1024;
  // A package id survives updates and moves. A folder size belongs to this version at this location.
  const current = a.package, saved = state.pkgSizes[a.id];
  return current && saved && sameInstallation(current, saved) ? saved.bytes : null;
}
const frameworkFields = (a) => a.package?.framework ? [a.package.arch, a.package.version].filter(Boolean) : [];
const listPublisher = (a) => [...frameworkFields(a), state.filters.multiple && !a.package?.framework && (a.displayVersion || a.package?.version || a.manager?.version),
  state.filters.age !== 'any' && state.filters.age !== 'unknown' && longYmd(a.installDate), a.publisher || S.unknown].filter(Boolean).join(' · ');
const exactFramework = (a) => a?.package?.framework && a.id === 'msix:' + a.package.fullName;
function filtered() {
  if (!state.apps) return [];
  const ordered = programOrder(state.apps, state.sort, state.pkgSizes, sortApps);
  return ordered.filter(programPredicate(state.apps, state.filters, sizeBytes, state.deadEntries));
}
// The "hidden" pill sits beside the name, so the columns on the right keep their place.
// A game that Steam removes: told from the uninstall command alone (no describe per row), the card reads the launcher's own files.
const isSteamEntry = (a) => /steam:\/\/uninstall\/\d+/i.test(a.uninstallString || '');
// the marker sits in the publisher line: a pill beside the name would be wrapped out of sight in a narrow row (the name line clips)
const deadMark = (a) => (state.deadEntries[a.id] ? `<span class="deadmark" title="${esc(S.uninstallerGone(state.deadEntries[a.id]))}">${S.noUninstallerMark} · </span>` : '');
const hiddenPill = (a) => (isSteamEntry(a) ? `<span class="pill muted">${S.launcherPill}</span>` : '') + (a.hidden && !provOnly(a) ? `<span class="pill warn" title="${esc(S.hiddenReason[a.hidden] || a.hidden)}">${S.hiddenPill}</span>` : '') + sourcePill(a) + provPill(a) + mgrPills(a);
// Scoop and Chocolatey (a program of the list a Chocolatey package owns gets the pill too) and what winget knows: its id and an offered upgrade.
const mgrPills = (a) => {
  const m = a.manager, w = state.winget?.byApp?.[a.id];
  return (m ? `<span class="pill muted" title="${esc(S.mgrRow(S.mgrName[m.kind] || m.kind, m.id, m.version))}">${esc(S.mgrName[m.kind] || m.kind)}</span>` : '')
    + (w ? `<span class="pill muted" title="${esc(S.wingetId(w.id))}">winget</span>` : '')
    + (w?.upgrade ? `<span class="pill warn" title="${esc(S.wingetUpgrade(w.upgrade))}">${S.upgradePill}</span>` : '');
};
// Where a package comes from (the title is the source's name) and a warn pill when Windows says the package is damaged.
const sourcePill = (a) => {
  const p = a.package;
  if (!p) return '';
  const label = p.devMode ? S.srcDev : p.signature === 'store' ? S.srcStore : S.srcMsix;
  const broken = p.status && !p.status.split(',').every((f) => f === 'servicing' || f === 'deploymentInProgress');
  return `<span class="pill muted" title="${esc(S.srcName[p.signature] || S.srcName.unknown)}">${label}</span>${broken ? `<span class="pill warn" title="${esc(S.pkgStatusTitle(p.status))}">${S.pkgBroken}</span>` : ''}`;
};
const appLine = (a) => esc([a.publisher, a.displayVersion].filter(Boolean).join(' · ') || '—');

// The scroll offset of the list survives a redraw (a selection, an icon, a theme) and a visit to another screen; a new query starts at the top.
let listTop = 0;
// A reset of the offset also moves the shown list: render() reads the offset back from the element, because a scroll event is not seen between two redraws in every host.
const topList = () => { listTop = 0; const l = document.getElementById('list'); if (l) l.scrollTop = 0; };
const panelTops = {};
document.addEventListener('scroll', (e) => {
  if (e.target.id === 'list') { listTop = e.target.scrollTop; if (iconQueue.length) iconOrderDirty = true; }
  else if (e.target.classList?.contains('pscroll') && state.appId) panelTops[state.appId] = e.target.scrollTop;
}, true);
const progRow = (a) => `
    <button class="prow" data-act="open" data-id="${esc(a.id)}" ${a.id === state.appId ? 'aria-current="true"' : ''}>
      ${appTile(a, 'sm')}
      <span class="grow"><span class="nameline"><span class="name">${esc(a.displayName)}</span>${hiddenPill(a)}</span>
        <span class="pub">${deadMark(a)}${esc(listPublisher(a))}</span></span>
      <span class="colsize">${sizeBytes(a) != null ? fmtSize(sizeBytes(a)) : ''}</span>${ic('\uE76C')}
    </button>`;
function renderList(refreshIcons = true) {
  const list = $('#list');
  if (!list) return;
  const apps = filtered();
  const text = S.found(apps.length) + (state.showHidden ? S.hiddenCount(apps.filter((a) => a.hidden).length) : '') + (state.filters.source === 'all' && apps.some((a) => a.package) ? S.storeCount(apps.filter((a) => a.package).length) : '');
  $('#count').textContent = text;
  const badge = $('#cbadge');
  if (badge) { badge.textContent = nf.format(apps.length); badge.title = text; }
  programRows(list, apps, state, sizeBytes, state.pick ? pickRow : progRow);
  if (!apps.length) {
    const pending = state.filters.missing && state.deadRead || state.filters.size !== 'any' && state.sizing;
    const reset = (state.filters.query || state.filters.source !== 'all') && !$('.view-summary');
    list.innerHTML = pending ? '' : `<div class="empty">${S.noMatch}${reset ? `<br><button class="btn secondary" data-act="reset-filters">${S.resetFilters}</button>` : ''}</div>`;
  }
  roveApply(list);
  list.scrollTop = listTop;
  if (refreshIcons) loadIcons();
}
// A refreshed family can point to a different build or folder. Old details and actions must leave with the old row.
function staleSelection() {
  if (!state.appId || !['list', 'card'].includes(state.view) || state.modal) return false;
  if (!state.apps) return !!state.appsError;
  const row = filtered().find((a) => a.id === state.appId);
  if (!row) return true;
  const card = state.details?.app;
  return card?.id === row.id && (!sameInstallation(card.package, row.package)
    || (card.package && (card.hidden !== row.hidden || card.package.provisioned?.fullName !== row.package?.provisioned?.fullName)));
}
function dropStale() {
  if (!staleSelection()) return false;
  Object.assign(state, { appId: null, details: null, detailsError: null, pkg: null, cardFinder: null, view: 'list' });
  return true;
}
// Show a program that was opened from elsewhere (a window answer, a trace, a forced removal, history): filters that would hide it are cleared.
function revealInList() { state.filters = defaultFilters(); topList(); }
function applyFilters(filters) {
  state.filters = filters;
  state.modal = null;
  topList();
  dropStale();
  render();
}

// ---- the detail panel ----
const panelRegion = (inner, foot = '', cls = '') => `<aside id="panel" class="${cls}" role="region" aria-labelledby="ptitle"><div class="pscroll">${inner}</div>${foot}</aside>`;
function panelHtml() {
  if (state.pick && wide() && state.view !== 'card') return pickPanel();
  const id = state.appId, d = state.details?.app.id === id ? state.details : null;
  if (!id) return panelRegion(`<div class="pplace">${ic('\uE71D')}<p id="ptitle" tabindex="-1">${S.panelEmpty}</p></div>`);
  if (state.detailsError) return panelRegion(`<div class="phd"><span class="tile lg warn">${ic('\uE7BA')}</span><h2 id="ptitle" tabindex="-1">${S.panelErrorTitle}</h2></div>
    ${strip('danger', state.detailsError, `<button class="btn secondary" data-act="card-retry">${S.retry}</button>`, rawOf(state.detailsError))}`);
  if (!d) {
    const a = (state.apps || []).find((x) => x.id === id);
    return panelRegion(`<div class="phd">${a ? appTile(a, 'lg') : '<span class="tile lg"></span>'}<div><h2 id="ptitle" tabindex="-1">${esc(a?.displayName || S.panelLoadingTitle)}</h2></div></div>${loadingBlock(S.loadingCard)}`);
  }
  return cardPanel(d);
}
function cardPanel(d) {
  const a = d.app, pkg = !!a.package, po = provOnly(a);
  const protectedPkg = pkg && !po && ['PKG_FRAMEWORK', 'PKG_SYSTEM'].includes(d.launchError);
  const folder = (p) => p ? `<button class="iconbtn" data-act="folder" data-path="${esc(p)}" title="${S.showInFolder}">${ic('\uE838')}</button>` : '';
  const row = (k, v, mono, path) => `<dt>${k}</dt><dd><span class="${mono ? 'mono' : ''}">${v}</span>${folder(path)}</dd>`;
  const path = pkg ? a.package.installedPath : a.installLocation;
  const sourceName = pkg ? S.srcStoreFull + (a.package.provisioned && !po ? S.provSrcSuffix : '') : a.manager ? (S.mgrName[a.manager.kind] || a.manager.kind) : S.srcWindows;
  const kv = [[S.kVersion, a.displayVersion ? esc(a.displayVersion) : S.unknown], [S.kSize, sizeBytes(a) != null ? fmtSize(sizeBytes(a)) : S.unknown],
    [S.kDate, installedDay(a.installDate) == null ? S.unknown : esc(longYmd(a.installDate))], [S.kAccess, a.perUser ? S.onlyMe : S.forAll], [S.kSource, esc(sourceName)]];
  if (a.package?.framework) kv.splice(1, 0, [S.kArch, esc(a.package.arch)]);
  const warn = !a.perUser && !state.info.elevated && !state.info.sandbox && !helperOn() ? strip('warn', S.perMachineWarn, grantBtn()) : '';
  const gone = d.uninstallerGone && !pkg ? d.uninstallerGone : null;
  const err = protectedPkg ? '' : gone ? strip('danger', S.uninstallerGone(gone)) : d.launchError && !po ? `<div class="strip danger"><span><b>${S.launchErrorTitle}.</b> ${esc(mgrErr(d) || reasonText(d.launchError))}${moreBlock(rawOf(reasonText(d.launchError)))}</span></div>` : '';
  const tr = d.trace
    ? (d.trace.trusted ? strip('info', S.traceOnCard(fmtDate(d.trace.createdMs)))
      : strip('warn', S.traceUntrusted(fmtDate(d.trace.createdMs), S.distrust[d.trace.distrust] || d.trace.distrust))) : '';
  const hid = protectedPkg ? strip('info', pkgText(d.launchError)) : a.hidden && !po ? strip('warn', pkg ? S.hiddenReason[a.hidden] || a.hidden : S.hiddenCard(S.hiddenReason[a.hidden] || a.hidden)) : '';
  const off = (d.launchError && !gone) || (isMgrOnly(d.launch) && d.managerRefused) || (pkg && state.pkg?.id === a.id && state.pkg.running.length);
  const tech = !state.techOpen ? '' : `<div class="ptech" id="ptech"><dl class="kv">
      ${pkg ? pkgRows(a, row) : row(S.kDir, a.installLocation ? esc(a.installLocation) : S.unknown, !!a.installLocation, a.installLocation)}
      ${mgrRows(a, row)}
      ${!pkg && d.launch && !d.launch.launcher && !isMgrOnly(d.launch) ? row(S.kInstaller, esc(d.launch.kind ? kindLabel(d.launch) : d.launch.quiet ? S.installerOwnQuiet : S.installerUnknown)) : ''}
      ${row(S.kId, esc(a.id), true)}
      ${pkg ? pkgTech(a, row) : `${a.productCode ? row(S.kProduct, esc(a.productCode), true) : ''}
      ${row(S.kSources, a.sources.map((x) => esc(regDisplay(x))).join('<br>'), true)}
      ${row(S.kIcon, a.displayIcon ? esc(a.displayIcon) : S.unknown, !!a.displayIcon)}
      ${row(S.kUninstall, a.uninstallString ? esc(a.uninstallString) : S.unknown, !!a.uninstallString)}
      ${d.launch ? row(S.kWillRun, esc([d.launch.exe, d.launch.args].filter(Boolean).join(' ')), true) : ''}
      ${row(S.kQuiet, a.quietUninstallString ? `${esc(a.quietUninstallString)} <span class="faint">(${d.launch?.quiet?.from === 'registered' ? S.kQuietUsed : S.kQuietUnused})</span>` : S.kQuietUnused, !!a.quietUninstallString)}
      ${d.launch?.quiet ? row(S.kQuietRun, esc(quietCmd(d.launch)), true) : ''}`}</dl></div>`;
  const consq = po ? S.consqProv : gone ? S.consqLeftovers : d.launch?.launcher ? S.consqLauncher : pkg ? S.consqPackage : isMgrOnly(d.launch) ? S.consqManager : S.consqDesktop;
  const inner = `<div class="phd">${appTile(a, 'lg')}<div><h2 id="ptitle" tabindex="-1">${esc(a.displayName)}</h2><div class="pubn">${esc(a.publisher || S.unknown)}</div></div></div>
    <dl class="prows">${kv.map(([k, v]) => `<div><dt>${k}</dt><dd>${v}</dd></div>`).join('')}</dl>
    <div class="ptools">${path ? `<button class="link" data-act="folder" data-path="${esc(path)}">${ic('\uE838')} ${S.showInFolder}</button>` : '<span></span>'}
      <button class="link" data-act="tech-toggle" aria-expanded="${!!state.techOpen}" aria-controls="ptech">${S.techToggle} ${ic(state.techOpen ? '\uE70E' : '\uE70D')}</button></div>${tech}
    <div style="margin-top:16px">${finderCardStrips(a)}${mgrCardStrips(d, 'info')}${protectedPkg ? '' : pkgStrips(d, 'info')}${d.launch?.launcher ? strip('info', S.cardSteam) : ''}${tr}</div>`;
  const foot = `<div class="pstrips" style="padding-top:12px">${hid}${warn}${mgrCardStrips(d, 'act')}${protectedPkg ? '' : pkgStrips(d, 'act')}${err}</div>${protectedPkg ? '' : `<p class="consq">${consq}</p>`}
    ${po ? '' : `<div class="pfoot"><button class="btn primary" data-act="preview" ${dis()}>${S.previewLeftovers}</button>
    <button class="btn destructive" data-act="confirm" ${dis()} ${off ? 'disabled' : ''}>${pkg ? S.removePackage : gone ? S.removeLeftovers : S.removeDesktop}</button></div>`}`;
  return panelRegion(inner, foot);
}
function pickPanel() {
  const ids = [...state.pick], n = ids.length, byId = new Map((state.apps || []).map((x) => [x.id, x]));
  return `<aside id="panel" class="pickpanel" role="region" aria-labelledby="ptitle"><div class="pscroll"><h2 id="ptitle" tabindex="-1" style="margin:0;font:600 var(--fs-l) var(--font-display)">${S.pickPanelTitle(n)}</h2>
    ${n ? `<ol class="plist">${ids.map((id, i) => `<li><span class="ordbadge">${i + 1}</span><span class="nm">${esc(byId.get(id)?.displayName || id)}</span></li>`).join('')}</ol>` : `<p class="muted">${S.pickPanelHint}</p>`}</div>
    <div class="pfoot"><button class="btn secondary" data-act="pick-cancel" ${dis()}>${S.cancel}</button><button class="btn primary" data-act="batch-prepare" ${n && !state.busy ? '' : 'disabled'}>${S.batchNext(n)}</button></div></aside>`;
}
views.card = viewPrograms;

// ---------- package managers (docs/package-managers.md) ----------
const isMgrOnly = (l) => !!l?.manager?.only;
const altRun = (l) => (l?.manager && !l.manager.only ? l.manager : null); // a program with its own uninstaller that Chocolatey owns: the manager is a second way
const mgrRoute = (d = state.details) => !!d && (isMgrOnly(d.launch) || (!!state.viaMgr && !!altRun(d.launch)));
const mgrErr = (d) => (d.launchError === 'MANAGER_GLOBAL' && d.app.manager ? S.scoopGlobal(d.app.manager.id) : d.launchError === 'MANAGER_NO_CURRENT' && d.app.manager ? S.scoopNoCurrent(d.app.manager.id) : null);
const wingetOf = (a) => state.winget?.byApp?.[a.id] || null;
const upgradeCmd = (w) => `winget upgrade --id ${w.id} -e -s winget --version ${w.upgrade} --disable-interactivity`;
// Strips of a card: what the manager says about the program, why its command cannot run here, and the upgrade winget offers.
function mgrCardStrips(d, part) {
  const a = d.app, m = a.manager, w = wingetOf(a);
  let out = '', act = '';
  if (m) {
    if (m.noRoute === 'MANAGER_LABEL_ONLY') out += strip('info', S.chocoLabelOnly);
    if (m.userOverride) out += strip('info', S.chocoOverride);
    if (m.kind === 'chocolatey' && m.deps?.length) out += strip('info', S.chocoDeps(m.deps.join(', ')));
    if (isMgrOnly(d.launch) && d.managerRefused) act += strip('warn', S.errors[d.managerRefused] || d.managerRefused);
  }
  if (w?.upgrade) out += strip('info', `${S.wingetUpgrade(w.upgrade)}. ${S.upgradeFromTo(w.installed || a.displayVersion || '?', w.upgrade)}`, state.info.elevated && !state.info.sandbox ? '' : `<button class="btn secondary" data-act="upgrade-open" ${dis()}>${S.upgradeBtn}</button>`);
  return part === 'act' ? act : part === 'info' ? out : out + act;
}
function mgrRows(a, row) {
  const m = a.manager, w = wingetOf(a);
  let out = '';
  if (m) {
    out += row(S.kPackage, esc(S.mgrRow(S.mgrName[m.kind] || m.kind, m.id, m.version)), true);
    if (m.bucket) out += row(S.kBucket, esc(m.bucket));
    if (m.description) out += row(S.kDescription, esc(m.description));
    if (m.meta) out += row(S.kMeta, esc(S.chocoMeta(m.meta)));
    out += row(S.kManagerRoot, esc(m.root), true, m.root);
  }
  if (w) out += row('winget', esc(`${S.wingetBy}: ${w.id}`), true);
  return out;
}

// The package part of a card (docs/store-apps.md). Strips: what a package is, a launch error code, the programs that run it.
const pkgStrips = (d, part) => {
  if (!d.app.package) return '';
  const run = state.pkg && state.pkg.id === d.app.id ? state.pkg.running : [];
  const note = provOnly(d.app) ? '' : strip('info', S.pkgCardNote) + (d.pkgNonRemovable ? strip('warn', S.pkgNonRemovable) : ''), act = run.length ? strip('warn', S.pkgReasons.PKG_RUNNING(run.join(', ')), `<button class="btn secondary" data-act="pkg-recheck" ${dis()}>${S.recheck}</button>`) : '';
  return part === 'act' ? act : part === 'info' ? note + provStrips(d.app) : note + provStrips(d.app) + act;
};
// What the card says about a package Windows installs for new users, and the way to stop it (the reason is shown when the core blocks it).
const provStrips = (a) => {
  const p = a.package?.provisioned;
  if (!p) return '';
  const why = p.block ? pkgText(p.block) || detailText(p.block) : '';
  const btn = `<button class="btn ${provOnly(a) ? 'destructive' : 'secondary'}" data-act="prov-ask" data-id="${esc(a.id)}" ${why ? 'disabled' : dis()}>${S.provBtn}</button>`;
  return strip('info', provOnly(a) ? S.provOnlyCard : S.provCardNote) + (why ? strip('warn', why) : `<div style="margin:8px 0 0">${btn}</div>`);
};
const pkgRows = (a, row) => {
  const p = a.package;
  const data = state.pkg && state.pkg.id === a.id ? state.pkg.data : null;
  const others = p.otherUsers != null ? String(p.otherUsers) : S.unknownRights;
  return [row(S.kPackage, esc(p.fullName), true),
    p.provisioned ? row(S.kProvName, esc(p.provisioned.fullName), true) : '',
    p.provisioned?.manifest ? row(S.kProvManifest, esc(p.provisioned.manifest), true, p.provisioned.manifest.replace(/[\\/][^\\/]*$/, '')) : '',
    row(S.kSource, esc(S.srcName[p.signature] || S.srcName.unknown)),
    row(S.kAppFolder, p.installedPath ? esc(p.installedPath) : S.unknown, !!p.installedPath, p.installedPath),
    data ? row(S.kAppData, esc(data.path) + (data.size != null ? ` · ${esc(fmtSize(data.size))}` : ''), true, data.path) : '',
    row(S.kOtherUsers, esc(others))].join('\n      ');
};
const pkgTech = (a, row) => {
  const p = a.package;
  return [row(S.kFamily, esc(p.familyName), true), p.framework ? '' : row(S.kArch, esc(p.arch)), row(S.kSignature, esc(S.srcName[p.signature] || S.srcName.unknown)),
    p.appIds && p.appIds.length ? row(S.kAumid, p.appIds.map((x) => esc(`${p.familyName}!${x}`)).join('<br>'), true) : '',
    p.dependsOn && p.dependsOn.length ? row(S.kDepends, p.dependsOn.map(esc).join('<br>'), true) : '',
    p.installerUri ? `<dt>${S.kInstallerUri}</dt><dd><span class="mono">${esc(p.installerUri)}</span><button class="btn secondary" data-act="pkg-copy-uri">${S.copyText}</button></dd>` : ''].join('\n      ');
};

views.loading = () => ({ html: `<div class="center"><div class="spinner"></div><h1 class="display">${esc(state.loading)}</h1>
  ${state.previewJob ? `<button class="btn secondary" data-act="preview-cancel" aria-keyshortcuts="Escape">${S.previewCancel}</button>` : ''}</div>`, bar: '' });

// The wait for Windows to make the point (bounded at 10 minutes in the core): no Back and no "stop", like every wait that holds a step.
const pointRunningView = () => ({
  html: `<div class="center" role="status"><div class="spinner"></div>${state.runName ? `<p class="eyebrow">${esc(state.runName)}</p>` : ''}<h1 class="display">${esc(S.rpRunningTitle)}</h1>
    <p class="subtitle" style="max-width:560px">${esc(S.rpRunningSub)}</p><div class="mono muted" id="elapsed">${fmtElapsed(state.elapsed)}</div><div class="bar" style="width:min(420px,100%)"></div></div>`,
  bar: '',
});
views.running = () => (state.runPhase === 'point' ? pointRunningView() : state.runPkg ? pkgRunningView()
  : state.runLauncher ? runningView(esc(S.waitingSteamTitle(state.runName || '')), S.waitingSteamSub, S.stopWaiting, S.stopNote, '', true)
  : runningView(state.runName ? esc(S.waitingTitleFor(state.runName)) : S.waitingTitle, state.runQuiet ? quietSub() : S.waitingSub));
const quietSub = () => (state.runMgr ? S.mgrRunning(S.mgrName[state.runMgr] || state.runMgr) : state.elapsed >= QUIET_SLOW_S ? S.quietSlow : S.quietRunning);

// A step the core does by itself (apply, restore, retry): what is happening and to which program. The core reports no progress, so the bar is indeterminate.
views.working = () => {
  const w = state.working;
  return { html: `<div class="center" role="status"><h1 class="display">${esc(w.title)}</h1><p class="subtitle">${esc(w.sub)}</p><div class="bar" style="width:min(420px,100%)"></div></div>`, bar: '' };
};

// Windows removes the package: a determinate bar while it reports a percent (this process runs the removal), an indeterminate one otherwise (the
// helper runs it and answers at the end). Stopping only stops the wait: Windows goes on.
function pkgRunningView() {
  const r = state.runPkg, p = r.percent;
  const bar = p != null ? `<div class="bar det" id="pkgbar" role="progressbar" aria-label="${S.pkgRunning}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${p}" style="--p:${p}%"></div>`
    : `<div class="bar" id="pkgbar" role="progressbar" aria-label="${S.pkgRunning}"></div>`;
  return {
    html: `<div class="center"><div class="spinner"></div><h1 class="display">${esc(state.runName ? `${S.pkgRunning}: ${state.runName}` : S.pkgRunning)}</h1>
      <p class="subtitle" style="max-width:560px">${S.pkgRunningSub}</p>
      <div class="mono muted" id="elapsed">${fmtElapsed(state.elapsed)}</div>
      <div style="width:min(420px,100%)">${bar}<div class="mono muted" id="pkgpct">${p != null ? S.pkgPercent(p) : ''}</div></div>
      ${r.local ? `<button class="btn secondary" data-act="stop-wait">${S.stopWaiting}</button><div class="fine">${S.pkgStopNote}</div>` : ''}</div>`,
    bar: '',
  };
}

function runningView(title, subtitle, stopLabel = S.stopWaiting, stopNote = S.stopNote, extra = '', launcher = false) {
  const list = state.procs.map((p) => esc(p.image)).join('<br>') || '…';
  return {
    html: `<div class="center"><div class="spinner"></div>
      <h1 class="display">${title}</h1>
      <p class="subtitle" style="max-width:560px">${subtitle}</p>
      <div class="mono muted" id="elapsed">${fmtElapsed(state.elapsed)}</div>
      ${launcher ? '' : `<div class="card proc"><div class="muted" style="margin-bottom:6px">${S.waitingProcs}</div><div class="mono muted" id="procs">${list}</div></div>`}
      <button class="btn secondary" data-act="stop-wait">${stopLabel}</button>
      <div class="fine">${stopNote}</div>${extra}</div>`,
    bar: '',
  };
}
const fmtElapsed = (s) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;

// ---------- install tracing ----------
const TRACE_LIST_MAX = 20;
const listCard = (title, items, note) => {
  if (!items.length) return '';
  const shown = items.slice(0, TRACE_LIST_MAX).map((x) => `<div class="s mono">${esc(x)}</div>`).join('');
  const more = items.length > TRACE_LIST_MAX ? `<div class="s">${esc(S.andMore(items.length - TRACE_LIST_MAX))}</div>` : '';
  return `<div class="card"><h3 style="margin-bottom:8px">${esc(title)}</h3>${note ? `<div class="muted" style="margin-bottom:8px">${esc(note)}</div>` : ''}${shown}${more}</div>`;
};

views.trace = () => {
  const t = state.trace;
  if (t.phase === 'before' || t.phase === 'after') {
    return { html: `<div class="center"><div class="spinner"></div><h1 class="display">${esc(t.phase === 'before' ? S.traceBefore : S.traceAfter)}</h1>
      <p class="subtitle">${S.traceSnapshotSub}</p></div>`, bar: '' };
  }
  if (t.phase === 'running') return runningView(S.traceWaitingTitle, S.traceWaitingSub);
  if (t.phase === 'launch') {
    const n = t.run || {};
    const failed = !!n.launchError;
    const title = failed ? S.traceNotStarted : n.exitCode ? S.traceExit(n.exitCode) : S.traceInstalled;
    const detail = failed ? `<div class="card mono muted pre" style="margin-top:12px">${esc(reasonText(n.launchError))}</div>` : '';
    const warn = !failed && (n.stoppedByUser || n.timedOut) ? strip('warn', S.traceMayRun) : '';
    const bar = `<div></div><div class="acts"><button class="btn secondary" data-act="trace-cancel">${S.traceCancel}</button>
      ${failed ? '' : `<button class="btn primary" data-act="trace-done">${S.traceDone}</button>`}</div>`;
    return { html: `<div class="col"><div class="center" style="align-items:flex-start;text-align:left">${warn}
      <h1 class="display">${esc(title)}</h1>${failed ? '' : `<p class="subtitle">${S.traceLaunchOnce}</p>`}${detail}</div></div>`, bar };
  }
  if (t.phase === 'done') {
    const sm = t.summary;
    const link = sm.link;
    const linkStrip = link.type === 'linked' ? strip('info', S.traceLinked(link.app.displayName))
      : link.type === 'severalPrograms' ? strip('warn', S.traceSeveral(link.names.join(', ')))
      : strip('warn', S.traceNoProgram);
    const row = (k, v) => `<dt>${k}</dt><dd><span>${esc(v)}</span></dd>`;
    const secs = ((sm.beforeMs + sm.afterMs) / 1000).toFixed(1);
    const counts = `<div class="card"><h3 style="margin-bottom:16px">${S.traceCounts}</h3><dl class="kv">
      ${row(S.tCreated, nf.format(sm.created))}${row(S.tModifiedValues, nf.format(sm.modifiedValues.length))}${row(S.tModifiedFiles, nf.format(sm.modifiedFiles.length))}
      ${row(S.tDeleted, nf.format(sm.deleted.length))}${row(S.tNoise, nf.format(sm.noise))}${row(S.tUnreadable, nf.format(sm.unreadable))}${row(S.tSnapshot, S.snapshotStat(sm.objects, secs))}</dl></div>`;
    const lists = listCard(S.tModifiedValues, sm.modifiedValues, S.restorableNote(sm.restorableValues))
      + listCard(S.tModifiedFiles, sm.modifiedFiles) + listCard(S.tDeleted, sm.deleted);
    const bar = `<div></div><div class="acts"><button class="btn secondary" data-act="home">${S.toPrograms}</button>
      ${link.type === 'linked' ? `<button class="btn secondary" data-act="shared-export-open" data-id="${esc(sm.id)}">${S.sharedExport}</button><button class="btn primary" data-act="trace-open-app" data-id="${esc(link.app.id)}">${S.traceOpenApp}</button>` : ''}</div>`;
    return { html: `<div class="col"><button class="link back" data-act="home">${ic('\uE76B')} ${S.allPrograms}</button><div class="head"><div><h1 class="display">${S.traceSaved}</h1></div></div>
      ${linkStrip}${counts}${lists}${strip('warn', S.traceAttribution)}</div>`, bar };
  }
  // pick
  const file = t.picked ? `<span class="mono">${esc(t.picked)}</span>` : `<span class="muted">${S.traceNoFile}</span>`;
  const bar = `<div></div><div class="acts"><button class="btn secondary" data-act="trace-cancel">${S.cancel}</button>
    <button class="btn primary" data-act="trace-begin" ${t.picked && !state.busy ? '' : 'disabled'}>${S.traceBegin}</button></div>`;
  return { html: `<div class="col"><button class="link back" data-act="trace-cancel">${ic('\uE76B')} ${S.allPrograms}</button><div class="head"><div><h1 class="display">${S.traceTitle}</h1><p class="subtitle">${S.traceSub}</p></div></div>
    ${strip('warn', S.traceNoise)}
    <div class="card"><h3 style="margin-bottom:8px">${S.traceScopeTitle}</h3>${S.traceScope.map((l) => `<div class="muted">${esc(l)}</div>`).join('')}
      <div class="faint" style="margin-top:8px">${S.traceNotScope}</div></div>
    <div class="card row"><span class="grow"><div class="muted" style="margin-bottom:4px">${S.traceFile}</div>${file}</span>
      <button class="btn secondary" data-act="trace-pick" ${state.busy ? 'disabled' : ''}>${S.tracePick}</button></div></div>`, bar };
};

// ---------- forced removal ("remove by path") ----------
views.force = () => {
  const f = state.force;
  const back = `<button class="link back" data-act="force-cancel">${ic('')} ${S.allPrograms}</button>`;
  if (f.phase === 'checking') {
    return { html: `<div class="center"><div class="spinner"></div><h1 class="display">${S.forceChecking}</h1><p class="subtitle">${S.forceCheckingSub}</p></div>`, bar: '' };
  }
  if (f.phase === 'refused') {
    const c = f.check;
    const why = S.forceRefused[c.code];
    // a package's files: the app is removed from the program list, so the card of the package (found by its name) is one click away
    const pkgApp = c.code === 'package' ? (state.apps || []).find((a) => a.package && a.displayName === c.detail) : null;
    return { html: `<div class="col">${back}<div class="head"><div><h1 class="display">${S.forceRefusedTitle}</h1></div></div>
      ${strip('danger', typeof why === 'function' ? why(c.detail) : why || c.code)}
      <p class="count">${S.forceRefusedDetail}</p><div class="card mono muted pre">${esc(c.detail)}</div></div>`,
      bar: `<div></div><div class="acts"><button class="btn secondary" data-act="force-cancel">${S.toPrograms}</button>
        <button class="btn ${pkgApp ? 'secondary' : 'primary'}" data-act="force-other">${S.forceOther}</button>${pkgApp ? `<button class="btn primary" data-act="force-open-app" data-id="${esc(pkgApp.id)}">${S.openApp}</button>` : ''}</div>` };
  }
  if (f.phase === 'listed') {
    const c = f.check;
    const open = c.how !== 'inside' ? `<button class="btn primary" data-act="force-open-app" data-id="${esc(c.app.id)}">${S.forceOpenApp}</button>` : '';
    return { html: `<div class="col">${back}${strip('info', S.forceListed[c.how](c.app.displayName))}</div>`,
      bar: `<div></div><div class="acts"><button class="btn secondary" data-act="force-other">${S.forceOther}</button>${open}</div>` };
  }
  // shortcut: the forced removal confirmation has no restore-point box (only the single and batch confirmations do); upgrade: the same box here (docs/shortcuts.md, Restore point 7).
  if (f.phase === 'confirm') {
    const fd = f.check.found;
    const row = (k, v, mono) => `<dt>${k}</dt><dd><span class="${mono ? 'mono' : ''}">${v}</span></dd>`;
    const info = [fd.product, fd.publisher, fd.fileVersion].filter(Boolean).join(' · ');
    const where = fd.forced.folder
      ? `<dt>${S.kFolder}</dt><dd><span class="mono">${vis(fd.forced.folder)}</span><button class="iconbtn" data-act="folder" data-path="${esc(fd.forced.folder)}" title="${S.showInFolder}">${ic('')}</button></dd>`
      : row(S.kFileOnly, vis(fd.forced.picked), true);
    const via = f.via ? strip('info', S.finderUnlisted) + (f.via.pid ? strip('warn', S.finderRunning) : '') : '';
    // the path came from the operation's record, which a same-user process can rewrite: the user must see it (the folder row below) and say it is the right one
    const strips = via + (f.fromOp ? strip('warn', S.forceFromOpNote) : '') + (fd.otherVolume ? strip('warn', S.forceOtherVolume) : '')
      + (fd.outsideZones ? strip('warn', S.forceOutsideZones) : '');
    const noUn = !fd.uninstallers.length;
    const radios = noUn ? `<div class="muted">${S.forceUnMissing}</div>`
      : fd.uninstallers.map((u, i) => `<label class="opt"><input type="radio" name="fun" data-act="force-un" data-i="${i}" ${f.un === i ? 'checked' : ''}>
          <span><div class="t">${esc(lastPart(u))}</div><div class="mono muted" style="word-break:break-all">${esc(u)}</div><div class="fine">${S.forceUnFound}</div></span></label>`).join('')
        + `<label class="opt"><input type="radio" name="fun" data-act="force-un" data-i="-1" ${f.un === -1 ? 'checked' : ''}><span>${S.forceUnNone}</span></label>`;
    const label = f.un !== null && f.un >= 0 ? S.runUninstaller : (f.un === -1 || noUn) ? S.searchLeftovers : S.forceUnChoose;
    const links = fd.shortcuts.length ? listCard(S.forceLinksTitle, fd.shortcuts) : `<div class="card muted">${S.forceLinksNone}</div>`;
    const bar = `<div></div><div class="acts"><button class="btn secondary" data-act="force-cancel">${S.cancel}</button>${f.via ? `<button class="btn secondary" data-act="force-other" ${dis()}>${S.finderOtherPath}</button>` : ''}
      <button class="btn primary" id="frun"data-act="force-go" ${forceReady() && !state.busy ? '' : 'disabled'}>${label}</button></div>`;
    return { html: `<div class="col">${back}<div class="head"><div><h1 class="display">${S.forceTitle}</h1></div></div>
      ${strip('warn', S.forceNote)}${strips}
      <div class="card"><h3 style="margin-bottom:16px">${S.forcePicked}</h3><dl class="kv">${where}${info ? row(S.kProductInfo, esc(info)) : ''}</dl>
        ${fd.forced.folder ? '' : `<div class="muted" style="margin-top:10px">${S.kFileOnlyNote}</div>`}</div>
      <div class="card"><h3>${S.forceNameTitle}</h3>
        <label class="field"><span class="lbl">${S.forceName}</span><input type="text" id="fname" maxlength="200" autocomplete="off" value="${esc(f.name)}"></label>
        <label class="field"><span class="lbl">${S.forcePublisher}</span><input type="text" id="fpub" maxlength="200" autocomplete="off" value="${esc(f.publisher)}"></label>
        <div class="fine" style="margin-top:10px">${S.forceNameHint}</div></div>
      <div class="card"><h3 style="margin-bottom:8px">${S.forceUnTitle}</h3>${radios}</div>${links}</div>`, bar };
  }
  // pick
  return { html: `<div class="col">${back}<div class="head"><div><h1 class="display">${S.forceTitle}</h1><p class="subtitle">${S.forceSub}</p></div></div>
    ${strip('warn', S.forceNote)}
    ${f.gone ? strip('info', S.forceOpGone(visRaw(f.gone.hint))) : ''}
    <div class="card"><div style="display:flex;gap:12px;flex-wrap:wrap">
      <button class="btn secondary" data-act="force-pick-file" ${dis()}>${S.forcePickFile}</button>
      <button class="btn secondary" data-act="force-pick-folder" ${dis()}>${S.forcePickFolder}</button></div>
      <div class="muted" style="margin-top:14px">${S.forceListedHint}</div></div></div>`,
    bar: `<div></div><div class="acts"><button class="btn secondary" data-act="force-cancel">${S.cancel}</button></div>` };
};

// "Who references this file" (docs/who-references.md): a report only. No checkbox, no folder button, no action on a hit. Every string of a report
// goes through vis(): bidi and invisible characters become visible labels, then HTML is escaped. There is no file dialog: it resolves shortcuts itself
// and loads shell extensions into our process, and the folder may be the suspicious one.
// shortcut: the window keeps one report (a new search replaces it); compare two exports for a before/after.
const WHO_SOURCES = ['process', 'run', 'startup', 'service', 'task', 'wmi', 'ifeo', 'winlogon', 'appInit', 'appPaths', 'firewall', 'handler', 'com', 'eventSource', 'appCompat', 'package'];
// `visRaw` marks the characters without escaping, for text that `strip()` escapes itself.
const visRaw = (s) => String(s ?? '').replace(/[\u061C\u200B-\u200F\u202A-\u202E\u2066-\u2069\uFEFF]/g, (c) => `\u27E8U+${c.charCodeAt(0).toString(16).toUpperCase().padStart(4, '0')}\u27E9`);
const vis = (s) => esc(visRaw(s));

function whoHit(h) {
  const pills = [h.byName && ['warn', S.whoPill.byName], h.decoded && ['warn', S.whoPill.decoded], h.disabled && ['muted', S.whoPill.disabled]].filter(Boolean).map(pill).join(' ');
  return `<div class="child"><span class="grow"><div class="t">${vis(h.inside ? S.whoInside : h.name || lastPart(h.place))}</div><div class="s">${vis(h.place)}</div>`
    + `${h.text ? `<div class="s mono">${vis(h.text)}</div>` : ''}</span>${pills}</div>`;
}

// The signature row of "О файле" (docs/signatures.md): the state sentence, for a valid one how and when it was signed, the Windows code behind it and the two
// honest limits (no revocation check, a valid signature is not a safety verdict). The warning strip for a Microsoft-like name goes below the table.
function whoSig(g) {
  const lines = [`<span>${vis(sigLine(g))}</span>`];
  if (g.state === 'valid') lines.push(`<span class="fine">${esc([S.sigKind[g.kind], g.signedMs ? S.sigWhen(fmtDate(g.signedMs)) : S.sigNoTime, g.microsoft && S.sigMicrosoft].filter(Boolean).join(' · '))}</span>`);
  if (g.code) lines.push(`<span class="fine mono">${esc(S.sigCode(g.code))}</span>`);
  if (['valid', 'bad', 'untrusted'].includes(g.state)) lines.push(`<span class="fine">${esc(S.sigRevocation)}</span>`);
  if (['valid', 'bad', 'untrusted'].includes(g.state) && SIG_OFFLINE_BUILD) lines.push(`<span class="fine">${esc(S.sigOffline(SIG_OFFLINE_BUILD))}</span>`);
  if (g.isolated === true && SIG_CONTAINER_BUILD) lines.push(`<span class="fine">${esc(S.sigIsolated(SIG_CONTAINER_BUILD))}</span>`);
  if (g.isolated === false) lines.push(`<span class="fine">${esc(S.sigNotIsolated)}</span>`);
  return `<dt>${S.kWhoSig}</dt><dd><span>${lines.join('<br>')}</span></dd>`;
}

function whoFacts(r) {
  const f = r.facts;
  const row = (k, v) => `<dt>${k}</dt><dd><span>${v}</span></dd>`;
  const rows = [row(S.kWhoPath, `<span class="mono">${vis(r.target)}</span>`)];
  if (r.spellings.length) rows.push(row(S.kWhoSpellings, `<span class="mono">${r.spellings.map(vis).join('<br>')}</span>`));
  if (!r.folder && f.size != null) rows.push(row(S.kWhoSize, esc(fmtSize(f.size))));
  if (f.createdMs != null) rows.push(row(S.kWhoCreated, esc(fmtDate(f.createdMs))));
  if (f.modifiedMs != null) rows.push(row(S.kWhoModified, esc(fmtDate(f.modifiedMs))));
  const attrs = [f.hidden && S.whoAttr.hidden, f.system && S.whoAttr.system].filter(Boolean);
  if (attrs.length) rows.push(row(S.kWhoAttrs, esc(attrs.join(', '))));
  const hash = f.sha256
    ? `<dt>${S.kWhoHash}</dt><dd><span><input type="text" class="mono" id="whohash" readonly value="${esc(f.sha256)}"></span><button class="btn secondary" data-act="who-copy">${S.whoCopy}</button></dd>`
    : row(S.kWhoHash, vis(`${S.whoHashSkip[f.hashSkipped] || ''}${f.hashDetail ? ` (${f.hashDetail})` : ''}`));
  const sig = f.signature ? whoSig(f.signature) : '';
  const sigNotes = f.signature?.state === 'valid' && looksMs(f.signature) ? `<div class="strip warn" style="margin:16px 0 0"><span>${esc(S.sigLooksMs)}</span></div>` : '';
  const hashNotes = f.sha256 ? `<div class="fine" style="margin-top:10px">${S.whoHashLocal}</div><div class="fine">${S.whoHashAv}</div>` : '';
  const notes = r.notes.map((n) => `<div class="strip info" style="margin:16px 0 0"><span>${esc(S.whoNotes[n] || n)}</span></div>`).join('');
  return `<div class="card"><h3 style="margin-bottom:16px">${r.folder ? S.whoFolderTitle : S.whoFileTitle}</h3><dl class="kv">${rows.join('')}${hash}${sig}</dl>${hashNotes}${sigNotes}${notes}
    <div class="fine" style="margin-top:10px">${esc(S.whoWhen(fmtDate(r.createdMs)))}</div></div>`;
}

function whoResult(r) {
  const hits = (src) => r.found.filter((h) => h.source === src);
  const withHits = WHO_SOURCES.filter((src) => hits(src).length);
  const summary = r.found.length ? S.whoSummary(r.found.length, withHits.length) : S.whoNothing;
  const cards = withHits.map((src) => `<div class="card"><div class="group-head" style="cursor:default"><span class="grow"><h3>${esc(S.whoSource[src])} <span class="muted">${hits(src).length}</span></h3>`
    + `<div class="desc">${esc(S.whoSourceDesc[src])}</div></span></div><div class="children">${hits(src).map(whoHit).join('')}</div></div>`).join('');
  const quiet = WHO_SOURCES.filter((src) => !hits(src).length && !r.unchecked.some((u) => u.source === src));
  const checked = quiet.length ? `<div class="card"><h3>${S.whoCheckedTitle}</h3><div class="muted" style="margin-top:8px">${quiet.map((src) => esc(S.whoSource[src])).join(', ')}</div></div>` : '';
  const why = (u) => (u.why === 'error' ? `${S.whoError}${u.detail ? ` (${u.detail})` : ''}` : S.whoWhy[u.why] || u.detail);
  const lines = r.unchecked.map((u) => S.whoUnchecked(S.whoSource[u.source], u.place || (u.count ? S.whoItems(u.source, u.count) : S.whoWhole), why(u)))
    .concat(r.dropped ? [S.whoDropped(r.dropped)] : [], r.droppedUnchecked ? [S.whoDroppedUnchecked(r.droppedUnchecked)] : []);
  const unchecked = lines.length ? `<div class="card"><h3>${S.whoUncheckedTitle}</h3><div class="children">${lines.map((t) => `<div class="child"><span class="grow"><div class="s">${vis(t)}</div></span></div>`).join('')}</div></div>` : '';
  const covered = `<div class="card"><h3>${S.whoNotCoveredTitle}</h3><div class="children">${S.whoNotCovered.map((t) => `<div class="child"><span class="grow"><div class="s">${esc(t)}</div></span></div>`).join('')}</div></div>`;
  return `${whoFacts(r)}<p class="count" style="margin-top:16px">${esc(summary)}</p>${cards}${checked}${unchecked}${covered}`;
}

views.who = () => {
  const w = state.who;
  const back = `<button class="link back" data-act="home">${ic('\uE76B')} ${S.allPrograms}</button>`;
  const form = `<div class="card"><label class="field" style="margin-top:0"><span class="lbl">${S.whoPathLabel}</span>
    <input type="text" id="whopath" maxlength="4096" autocomplete="off" spellcheck="false" placeholder="${esc(S.whoPathPlaceholder)}" value="${esc(w.path)}" ${w.error && !w.busy ? 'aria-invalid="true" aria-describedby="whoerr"' : ''}></label>
    <div style="margin-top:16px"><button class="btn primary" data-act="who-find" ${w.busy ? 'disabled' : ''}>${w.report ? S.whoAgain : S.whoFind}</button></div>
    <div class="fine" style="margin-top:10px">${S.whoPasteNote}</div></div>`;
  const body = w.busy ? `<div class="card"><div class="center" style="min-height:0;padding:32px 0"><div class="spinner"></div><h3>${S.whoSearching}</h3><div class="muted">${S.whoSearchingSub}</div></div></div>`
    : w.error ? `<div class="strip danger" id="whoerr" role="alert"><span>${esc(errText(w.error))}${moreBlock(rawOf(errText(w.error)))}</span></div>`
    : w.report ? whoResult(w.report) : '';
  const bar = w.report && !w.busy ? `<div></div><div class="acts"><button class="btn primary" data-act="who-export">${S.whoExport}</button></div>` : '';
  return { html: `<div class="col">${back}<div class="head"><div><h1 class="display">${S.whoTitle}</h1><p class="subtitle">${S.whoSub}</p></div><span class="badge call">${S.refsBadge}</span></div>
    ${strip('warn', w.report?.facts?.signature?.state === 'valid' ? [S.whoNote[0], `${S.whoNote[1]} ${S.whoSigNotSafe}`] : S.whoNote)}${form}${body}</div>`, bar };
};


// "Leftovers with no program" (docs/orphans.md): a report only. No checkbox, no selection, no remove button: per folder only "Открыть папку" and
// "Кто ссылается". Every name and path goes through vis(). The first open of a session starts the search; the result is kept when the view is left.
// shortcut: B and B2 are a count until the ship condition passes (the core withholds them); the window keeps one report.
const ORPH_GROUPS = ['gone', 'none', 'binaries', 'hint', 'empty'];
const ORPH_OPEN = ['gone', 'none', 'binaries'];
const ORPH_REASONS = ['link', 'protected', 'known', 'windows', 'owned', 'installed', 'referenced', 'running', 'ranExists', 'recent'];
const ORPH_LIST = 200;
const visWbr = (p) => vis(p).replace(/\\/g, '\\<wbr>');
const orphIdle = () => ({ report: null, error: null, busy: false, cancelled: false, gen: 0, closed: new Set(['hint', 'empty']), reasons: new Set() });

function orphRow(o) {
  const name = o.path.slice(o.path.lastIndexOf('\\') + 1); // a name may hold '/', which lastPart would cut at
  const pills = [o.saves && ['warn', S.orphPill.saves], o.exes > 0 && o.group === 'binaries' && ['warn', S.orphPill.programs], o.shared && ['muted', S.orphPill.shared]].filter(Boolean).map(pill).join(' ');
  const lines = [];
  for (const p of o.ranGone || []) lines.push(S.orphRanGone(p));
  if (o.ranNote) lines.push(S.orphMoved(o.ranNote));
  if (o.hint) lines.push(o.weakHint ? S.orphHintWeak(o.hint) : S.orphHint(o.hint));
  for (const f of o.uninstallers || []) lines.push(S.orphUninstaller(f));
  if (o.group === 'none' || o.group === 'binaries') lines.push(S.orphNoRefs);
  if (o.saves) lines.push(S.orphSavesNote);
  if (o.shared) lines.push(S.orphSharedNote);
  const when = o.newestMs ? ` · ${esc(S.orphChanged(fmtDate(o.newestMs)))}` : '';
  return `<div class="child"><span class="grow"><div class="t">${vis(name)} ${pills}</div><div class="s mono">${visWbr(o.path)}</div>`
    + `<div class="s">${esc(fmtSize(o.size))}${when}</div>${lines.map((t) => `<div class="s">${vis(t)}</div>`).join('')}</span>`
    + `<button class="iconbtn" data-act="folder" data-path="${esc(o.path)}" title="${S.openFolder}" aria-label="${S.openFolder}">${ic('\uE8B7')}</button>`
    + `<button class="btn secondary" data-act="orph-who" data-path="${esc(o.path)}">${S.orphWho}</button></div>`;
}

function orphGroup(g, rows, o) {
  const open = !o.closed.has(g);
  const total = rows.reduce((a, r) => a + (r.size || 0), 0);
  const head = `<div class="group-head nocheck"><h3 class="group-title"><button title="${esc(S.orphGroupDesc[g])}" class="group-toggle" data-act="orph-group" data-group="${g}" aria-expanded="${open}"${open ? ` aria-controls="orph-${g}"` : ''} aria-labelledby="gt-orph-${g}">
    <span class="grow"><span class="gname" id="gt-orph-${g}">${esc(S.orphGroup[g])}</span></span>
    <span class="sizeval">${N(rows.length)} · ${esc(fmtSize(total))}</span>
    <span class="ic chev" aria-hidden="true">${open ? '' : ''}</span></button></h3></div>`;
  return `<div class="card">${head}${open ? `<div class="children" id="orph-${g}">${rows.map(orphRow).join('')}</div>` : ''}</div>`;
}

function orphHidden(r, o) {
  const by = (reason) => r.excluded.filter((x) => x.reason === reason);
  const rows = ORPH_REASONS.map((reason) => {
    const n = (r.excludedCounts.find((c) => c.reason === reason) || { count: 0 }).count;
    if (!n) return '';
    const open = o.reasons.has(reason);
    const list = open ? by(reason).slice(0, ORPH_LIST) : [];
    const more = open ? Math.max(0, n - list.length) : 0;
    return `<div class="child"><span class="grow"><button class="link" data-act="orph-reason" data-reason="${reason}" aria-expanded="${open}">${esc(S.orphHiddenCount(S.orphHidden[reason], n))} ${ic(open ? '' : '')}</button>`
      + `${open ? `<div class="children">${list.map((x) => `<div class="child"><span class="grow"><div class="s mono">${visWbr(x.path)}</div></span></div>`).join('')}</div>${more ? `<div class="fine">${esc(S.orphHiddenMore(more))}</div>` : ''}` : ''}</span></div>`;
  }).join('');
  const extra = r.excludedMore ? `<div class="fine" style="margin-top:8px">${esc(S.orphHiddenMore(r.excludedMore))}</div>` : '';
  return rows ? `<div class="card"><h3>${S.orphHiddenTitle}</h3><div class="children">${rows}</div>${extra}</div>` : '';
}

function orphResult(r, o) {
  const shown = r.found.filter((x) => ORPH_GROUPS.includes(x.group));
  const total = shown.reduce((a, x) => a + (x.size || 0), 0);
  const places = r.incomplete.map((p) => S.orphIncompletePlace[p] || p).join(', ');
  const inc = r.complete ? '' : `<div class="strip warn" role="status"><span><b>${S.orphIncompleteTitle}.</b> ${vis(S.orphIncomplete(places))}</span></div>`;
  const withheldNone = r.complete ? r.withheld.filter((c) => c.group === 'none' || c.group === 'binaries').reduce((a, c) => a + c.count, 0) : 0;
  const cards = ORPH_GROUPS.map((g) => { const rows = shown.filter((x) => x.group === g).sort((a, b) => b.size - a.size); return rows.length ? orphGroup(g, rows, o) : ''; }).join('');
  const summary = shown.length ? S.orphSummary(shown.length, fmtSize(total)) : S.orphNothing;
  const why = (u) => (u.why === 'error' ? `${S.whoError}${u.detail ? ` (${u.detail})` : ''}` : S.whoWhy[u.why] || u.detail);
  const lines = r.unchecked.map((u) => (S.orphUnchecked[u.kind] || (() => u.kind))(u.count))
    .concat(r.whoUnchecked.map((u) => S.whoUnchecked(S.whoSource[u.source], u.place || (u.count ? S.whoItems(u.source, u.count) : S.whoWhole), why(u))));
  if (r.otherProfiles) lines.push(S.orphOtherUsers(r.otherProfiles));
  const unchecked = lines.length ? `<div class="card"><h3>${S.orphUncheckedTitle}</h3><div class="children">${lines.map((t) => `<div class="child"><span class="grow"><div class="s">${vis(t)}</div></span></div>`).join('')}</div></div>` : '';
  const covered = `<div class="card"><h3>${S.orphNotCoveredTitle}</h3><div class="children">${S.orphNotCovered.map((t) => `<div class="child"><span class="grow"><div class="s">${esc(t)}</div></span></div>`).join('')}</div></div>`;
  return `${inc}<p class="count" style="margin-top:16px">${esc(summary)}</p>${withheldNone ? `<div class="strip info"><span>${esc(S.orphWithheld(withheldNone))}</span></div>` : ''}${cards}${orphHidden(r, o)}${unchecked}${covered}`;
}

views.orphans = () => {
  const o = state.orph;
  const back = `<button class="link back" data-act="home">${ic('')} ${S.allPrograms}</button>`;
  const body = o.busy ? `<div class="card"><div class="center" style="min-height:0;padding:32px 0"><div class="spinner"></div><h3>${S.orphSearching}</h3><div class="muted">${S.orphSearchingSub}</div>
      <div style="margin-top:16px"><button class="btn secondary" data-act="orph-cancel">${S.orphCancel}</button></div></div></div>`
    : o.error ? `<div class="strip danger" id="orpherr" role="alert"><span>${esc(errText(o.error))}${moreBlock(rawOf(errText(o.error)))}</span></div>`
    : o.report ? orphResult(o.report, o)
    : o.cancelled ? `<div class="strip info" role="status"><span>${esc(S.orphCancelled)}</span><button class="btn secondary" data-act="orph-again">${S.orphAgain}</button></div>` : '';
  const bar = o.report && !o.busy ? `<div></div><div class="acts"><button class="btn secondary" data-act="orph-again">${S.orphAgain}</button><button class="btn primary" data-act="orph-export">${S.orphExport}</button></div>` : '';
  return { html: `<div class="col">${back}<div class="head"><div><h1 class="display">${S.orphTitle}</h1><p class="subtitle">${S.orphSub}</p></div><span class="badge call">${S.refsBadge}</span></div>
    ${strip('warn', S.orphNote)}${body}</div>`, bar };
};

// A pass that was cancelled or replaced by a newer one (`gen`) is ignored when it answers.
async function orphFind() {
  const old = state.orph || orphIdle();
  const gen = old.gen + 1;
  set({ orph: { ...old, report: null, error: null, busy: true, cancelled: false, gen } });
  try {
    const report = await invoke('orphans_find');
    if (state.orph?.gen === gen) set({ orph: { ...state.orph, report, error: null, busy: false } });
  } catch (e) {
    if (state.orph?.gen !== gen) return;
    if (String(e) === 'cancelled') set({ orph: { ...state.orph, report: null, error: null, busy: false, cancelled: true } });
    else set({ orph: { ...state.orph, report: null, error: e, busy: false } });
  }
}

function orphCancel() {
  invoke('orphans_cancel').catch(() => {});
  set({ orph: { ...state.orph, report: null, error: null, busy: false, cancelled: true, gen: state.orph.gen + 1 } });
}

async function orphExport() {
  try { const path = await invoke('orphans_export'); set({ toast: { text: path, path } }); } catch (e) { fail(e); }
}

// The run button needs a name and, when uninstallers were found, an explicit choice (none is preselected).
const forceReady = () => {
  const f = state.force;
  return !!f.name.trim() && (!f.check.found.uninstallers.length || f.un !== null);
};

async function forcePick(folder) {
  set({ busy: true });
  let picked;
  try { picked = await invoke('force_pick', { folder, title: folder ? S.forcePickTitleFolder : S.forcePickTitleFile, filter: S.forceFilter }); }
  catch (e) { set({ busy: false, error: errText(e) }); return; }
  if (!picked) { set({ busy: false }); return; }
  await forceChecked(false);
}

// From the checking phase on, for any pick (dialog, finder, operation): the core checks the path in its slot; an `ok` answer is what binds the run to it.
async function forceChecked(fromOp) {
  set({ busy: true, force: { phase: 'checking' } });
  let check;
  try { check = await invoke('force_check'); } catch (e) { set({ force: { phase: 'pick' }, busy: false, error: errText(e) }); return; }
  const f = { phase: check.type === 'ok' ? 'confirm' : check.type, check, un: null, name: '', publisher: '', fromOp };
  if (check.type === 'ok') { f.name = check.found.name || ''; f.publisher = check.found.publisher || ''; }
  set({ force: f, busy: false });
}

// Prefilled from the operation's InstallLocation only (path only, I1: the name, publisher and uninstaller never come from the record): the core puts the folder
// in its slot and the usual check and confirmation follow. A missing, linked or relative folder falls back to the dialog with the reason (docs/force.md).
async function forceFromOp(opId) {
  set({ busy: true });
  let p;
  try { p = await invoke('force_from_op', { opId }); } catch (e) { set({ busy: false, error: errText(e) }); return; }
  if (!p) { set({ view: 'force', force: { phase: 'pick', gone: { hint: state.op?.id === opId ? state.op.app.installLocation || '' : '' } }, busy: false, popover: false }); return; }
  set({ view: 'force', force: { phase: 'checking' }, popover: false });
  await forceChecked(true);
}

async function forceRun() {
  const f = state.force, fd = f.check.found;
  const uninstaller = f.un !== null && f.un >= 0 ? fd.uninstallers[f.un] : null;
  if (uninstaller) {
    set({ view: 'running', busy: true, elapsed: 0, procs: [], runName: f.name.trim() });
    timer = setInterval(() => { state.elapsed++; const el = $('#elapsed'); if (el) el.textContent = fmtElapsed(state.elapsed); }, 1000);
  } else set({ view: 'loading', loading: S.forceStarting, busy: true });
  let op;
  try { op = await invoke('force_run', { name: f.name.trim(), publisher: f.publisher.trim() || null, uninstaller }); }
  catch (e) {
    clearInterval(timer);
    set({ view: 'force', busy: false, loading: null, error: errText(e) });
    await forceChecked(f.fromOp); // a run uses its check up (I3): the same path is checked again before a retry
    return;
  }
  clearInterval(timer);
  state.busy = false;
  await afterNative(op);
}

// ---------- find a program by its window (roadmap 3b, docs/window-pick.md) ----------
// The page never holds a window handle or a path: it asks the core to pick, to list windows, to map "the target" or "what was dropped", and gets an answer
// numbered by its request (`reply.seq`; a number that is not newer than the last one is dropped). Every title, file name and path is untrusted text and goes
// through vis() (bidi and invisible characters become visible labels) before it is shown.
// shortcut: the page keeps one finder state; a second pick replaces the first, upgrade: none needed (one pick or mapping runs at a time in the core).
let finderSeen = 0;
const finderFile = (f) => f?.name || '?';
const finderStem = (f) => String(f?.name || '').replace(/\.[^.]*$/, '');
// What a hosted program, a runtime or a browser window does not say: the window may belong to another program than the image that shows it.
const finderNote = (f) => {
  if (!f) return '';
  if (f.webApp) return strip('warn', visRaw(S.finderWebApp(finderFile(f))));
  if (f.host === 'host') return strip('warn', visRaw(S.finderHost(finderFile(f))));
  if (f.host === 'runtime') return strip('warn', visRaw(S.finderRuntime(finderFile(f))));
  return '';
};
// The strips of the card of a program the finder found. `Inside`, `Installer` and `Shortcut` are weaker evidence: a warning, not a statement.
function finderCardStrips(a) {
  const v = state.cardFinder;
  if (!v || v.id !== a.id) return '';
  const name = visRaw(v.name);
  const text = { inside: () => S.finderInsideWeak(name), installer: () => S.finderInstallerWeak(name), shortcut: () => S.finderShortcutWeak(name) };
  const how = v.how;
  const main = v.several ? strip('warn', [S.finderAmbiguous, S.finderReasons[how]].filter(Boolean))
    : text[how] ? strip('warn', text[how]()) : strip('info', visRaw((S.finderCard[how] || S.finderCard.folder)(finderFile(v.facts))));
  return main + finderNote(v.facts);
}
function finderFactsCard(f) {
  const row = (k, val, mono) => `<dt>${k}</dt><dd><span class="${mono ? 'mono' : ''}">${val}</span></dd>`;
  const rows = [f.exe ? row(S.finderKFile, vis(f.exe), true) : row(S.finderKFile, vis(f.name), true), f.title ? row(S.finderKTitle, vis(f.title)) : '', f.pid ? row(S.finderKPid, `${vis(f.name)} (${esc(f.pid)})`) : ''].join('');
  return `<div class="card"><h3 style="margin-bottom:16px">${S.finderFacts}</h3><dl class="kv">${rows}</dl>${f.noHandle && f.exe ? `<div class="muted" style="margin-top:10px">${S.finderNoHandle}</div>` : ''}</div>`;
}
// The answers that are not a program of the list: one strip with the reason, what was found, and the ways on.
function finderAnswerHtml(reply) {
  const a = reply.answer, f = a.facts, n = visRaw(finderFile(f));
  const strips = {
    several: () => strip('info', S.finderSeveralSub),
    windows: () => strip('warn', S.finderShell[f.via] || S.finderWindows(n)) + `<p class="subtitle">${S.finderShellMore}</p>`,
    unlisted: () => strip('info', S.finderExternal),
    temporary: () => strip('warn', S.finderTemporary(n)),
    steamUnlisted: () => strip('warn', S.finderSteamUnlisted),
    systemPackage: () => strip('warn', S.finderSystemPackage, '', visRaw(a.family)),
    own: () => strip('info', S.finderOwn),
    unreadable: () => strip('warn', S.finderUnreadable),
    notProgram: () => strip('info', a.many ? S.finderNotProgramMany : S.finderNotProgram),
    gone: () => strip('warn', S.finderGone),
    refused: () => { const why = S.forceRefused[a.code]; return strip('danger', typeof why === 'function' ? why(visRaw(a.detail)) : why || a.code, '', visRaw(a.detail)); },
  };
  const choices = a.type === 'several' ? `<div id="wlist" data-rove="button[data-act=finder-app]">${a.apps.map((x) => `<button class="card row finder-candidate" data-act="finder-app" data-id="${esc(x.id)}">
      <span class="grow"><span class="name">${vis(x.name)}</span><span class="muted">${vis(x.publisher || S.finderPublisher)}</span></span>
      <span class="finder-reason">${esc(S.finderReasons[x.how] || '')}</span>${ic('\uE76C')}</button>`).join('')}</div>` : '';
  const plain = ['gone', 'notProgram', 'own'].includes(a.type); // no note about hosts, and no facts when there is nothing to show
  const noFacts = ['gone', 'own'].includes(a.type) || (a.type === 'notProgram' && !f.exe);
  return `${(strips[a.type] || (() => ''))()}${plain ? '' : finderNote(f)}${choices}${noFacts ? '' : finderFactsCard(f)}`;
}
views.finder = () => {
  const fs = state.finder;
  const back = `<button class="link back" data-act="finder-cancel" ${state.busy ? 'disabled' : ''}>${ic('\uE76B')} ${S.allPrograms}</button>`;
  if (fs.phase === 'waiting') {
    return { html: `<div class="center"><div class="spinner"></div><h1 class="display">${S.finderWaitTitle}</h1><p class="subtitle">${S.finderWaitSub}</p></div>`, bar: '' };
  }
  if (fs.phase === 'mapping') {
    return { html: `<div class="center"><div class="spinner"></div><h1 class="display">${esc(fs.name ? S.finderMapping(visRaw(fs.name)) : S.finderMappingAny)}</h1><p class="subtitle">${S.finderMappingSub}</p></div>`, bar: '' };
  }
  if (fs.phase === 'list') {
    const rows = fs.rows;
    const body = !rows ? loadingBlock(S.finderListTitle)
      : !rows.length ? `<div class="card muted">${S.finderListEmpty}</div>`
      : `<p class="count" id="wcount" role="status">${esc(S.finderListRefresh)}</p><div id="wlist" data-rove="button[data-act=finder-row]">${rows.map((r) => `<button class="card row" data-act="finder-row" data-id="${r.index}" data-generation="${r.generation}"><span class="grow"><div class="name">${vis(r.title)}</div><div class="muted">${vis(r.name)}</div></span>${ic('\uE76C')}</button>`).join('')}</div>`;
    return { html: `<div class="col">${back}<div class="head"><div><h1 class="display">${S.finderListTitle}</h1><p class="subtitle">${S.finderListSub}</p></div></div>${fs.note ? strip('warn', fs.note) : ''}${body}</div>`, bar: '' };
  }
  const reply = fs.reply, a = reply.answer, f = a.facts;
  const acts = [];
  if (a.type === 'windows') {
    acts.push(`<button class="btn secondary" data-act="finder-file" ${dis()}>${S.finderFile}</button><button class="btn primary" data-act="finder-list" ${dis()}>${S.finderWindowsList}</button>`);
  } else {
    if (f.exe) acts.push(`<button class="btn secondary" data-act="finder-who" ${dis()}>${S.whoStart}</button>`);
    if (a.type === 'unlisted') acts.push(`<button class="btn secondary" data-act="finder-review" ${dis()}>${S.finderReviewPath}</button>`);
    else if (a.type !== 'several' && f.name && f.name !== '?') acts.push(`<button class="btn secondary" data-act="finder-search" ${dis()}>${esc(S.finderSearchList(visRaw(finderStem(f))))}</button>`);
    acts.push(`<button class="btn secondary" data-act="finder-list" ${dis()}>${S.finderAnother}</button>`);
    if (a.type !== 'unlisted') acts.push(`<button class="btn primary" data-act="finder-cancel" ${dis()}>${S.toPrograms}</button>`);
  }
  const title = a.type === 'several' ? S.finderSeveralTitle : S.finderTitle;
  return { html: `<div class="col">${back}<div class="head"><div><h1 class="display">${title}</h1></div></div>${finderAnswerHtml(reply)}</div>`, bar: `<div></div><div class="acts">${acts.join('')}</div>` };
};

const finderIdle = (patch = {}) => set({ view: 'list', tab: 'programs', finder: null, busy: false, ...patch });
// A failure of a finder command: the busy mark is cleared and the list (or the answer) stays; a message the user can act on goes to the banner.
function finderError(e) {
  const t = String(e);
  if (t === 'FINDER_GONE' || t === 'FINDER_STALE') { finderList(S.finderGone); return; }
  set({ view: 'list', tab: 'programs', finder: null, busy: false, error: errText(e) });
}
// Maps what the core holds: `finder_resolve` (the window picked or chosen) or `finder_dropped`. The answer is numbered; a stale one is dropped.
async function finderMap(cmd, name, args) {
  const previous = state.finder;
  set({ view: 'finder', finder: { phase: 'mapping', name: name || '' }, busy: true, popover: false, menu: false });
  let reply;
  try { reply = await invoke(cmd, args); } catch (e) { finderError(e); return; }
  if (!reply && cmd === 'finder_file') { set({ finder: previous, busy: false }); $('[data-act="finder-file"]')?.focus(); return; }
  if (!reply || reply.seq <= finderSeen) { finderIdle(); return; }
  finderSeen = reply.seq;
  const a = reply.answer;
  if (a.type === 'program') {
    state.busy = false; state.finder = null; // openCard sets the view in the same tick, so no render sees a finder view without its state
    await openCard(a.app.id, { id: a.app.id, name: a.app.name, how: a.how, facts: a.facts }, true);
  } else if (a.type === 'unlisted' && cmd === 'finder_resolve') await finderUnlisted(reply);
  else set({ view: 'finder', finder: { phase: 'answer', reply }, busy: false });
}
// A program the list does not know goes to the existing forced-removal confirmation, bound to this request: the core re-checks exactly its path.
async function finderUnlisted(reply) {
  try {
    const found = await invoke('finder_force', { seq: reply.seq });
    set({ view: 'force', finder: null, busy: false, force: { phase: 'confirm', check: { type: 'ok', found }, un: null, name: found.name || '', publisher: found.publisher || '', via: reply.answer.facts } });
  } catch (e) {
    if (String(e) === 'FINDER_STALE') set({ view: 'finder', finder: { phase: 'answer', reply: { seq: reply.seq, answer: { type: 'gone', facts: reply.answer.facts } } }, busy: false });
    else finderError(e);
  }
}
async function finderList(note = '') {
  const request = { phase: 'list', rows: null, note };
  set({ view: 'finder', finder: request, busy: false, popover: false, menu: false });
  try {
    const rows = await invoke('finder_windows');
    if (state.finder === request) set({ finder: { ...request, rows } });
  } catch (e) { if (state.finder === request) finderError(e); }
}
// The overlay picker: the window is minimized by the core while the overlay is up, so the page only waits. A cancel brings the user back to the toolbar button.
async function finderPick() {
  if (state.busy) return;
  set({ view: 'finder', finder: { phase: 'waiting' }, busy: true, popover: false, menu: false });
  let end;
  try { end = await invoke('finder_pick', { strings: { title: S.finderOverlayTitle, unknown: S.finderOverlayUnknown } }); }
  catch (e) {
    if (String(e) === 'FINDER_NO_FOCUS') { finderList(S.finderNoFocus); return; }
    finderError(e);
    return;
  }
  if (end.type === 'picked') await finderMap('finder_resolve', end.name);
  else if (end.type === 'list') finderList();
  else { finderIdle(); $('[data-act="finder-pick"]')?.focus(); }
}

// A drop: the zone shows while a drag is over the window on a screen that can take it; the paths stay in the core.
const takesPath = () => !state.busy && !state.modal && ((state.view === 'list' && state.tab === 'programs') || (state.view === 'finder' && ['answer', 'list'].includes(state.finder?.phase)));
const dropOk = () => !state.info?.elevated && takesPath(); // a drop does not reach an elevated window (UIPI); a path from the Explorer menu does
function renderDrop() {
  setHtml($('#dropzone'), state.drop ? `<div class="drop"><div class="dropcard">${ic('\uE8E5')}<h2>${S.finderDropTitle}</h2><p>${S.finderDropSub}</p></div></div>` : '');
}

// What can be done next after an uninstaller that did not finish the job: the actions are named by the case (afterNative), not guessed here.
const outcomeBtn = { launcherRecheck: ['launcher-recheck', 'recheck'], recheck: ['pkg-reconcile', 'recheck'], provRecheck: ['prov-reconcile', 'recheck'], provUndo: ['prov-undo-ask', 'provUndo'], scan: ['scan-op', 'searchLeftovers'], preview: ['outcome-preview', 'outShowLeftovers'], force: ['outcome-force', 'forceStart'], home: ['home', 'toPrograms'] };
views.outcome = () => {
  const o = state.outcome, name = o.name ?? state.op?.app?.displayName;
  const btns = (o.next || ['home']).map((k, i) => `<button class="btn ${i === 0 ? 'primary' : 'secondary'}" data-act="${outcomeBtn[k][0]}" ${k === 'home' ? '' : dis()}>${S[outcomeBtn[k][1]]}</button>`).join('');
  return {
    html: `<div class="col"><div class="center" style="align-items:flex-start;text-align:left">
      ${name ? `<p class="eyebrow">${esc(name)}</p>` : ''}
      <h1 class="display">${esc(o.title)}</h1>
      ${o.sub ? `<p class="subtitle">${esc(o.sub)}</p>` : ''}
      ${o.strips ? `<div style="align-self:stretch;margin-top:12px">${o.strips}</div>` : ''}
      ${state.op?.restorePoint ? `<div style="align-self:stretch;margin-top:12px">${rpStrip(state.op)}</div>` : ''}
      ${o.detail ? `<div class="card muted pre" style="margin-top:12px">${esc(o.detail)}${moreBlock(o.raw)}</div>` : ''}
      ${o.output ? `<details class="more" style="align-self:stretch;margin-top:12px" open><summary>${esc(o.outputName || S.outOutput)}</summary>${o.dropped ? `<div class="muted">${esc(S.mgrDropped(o.dropped))}</div>` : ''}<pre class="mono muted pre" style="white-space:pre-wrap;word-break:break-all">${esc(o.output)}</pre></details>` : ''}
      <div style="margin-top:16px;display:flex;gap:12px;flex-wrap:wrap">${btns}</div></div></div>`,
    bar: '',
  };
};

function groupStatus(open, text, safe = false) {
  return `<span class="group-status"><span class="badge ${safe ? 'safe' : 'call'}">${esc(text)}</span>
    <span class="ic chev" aria-hidden="true">${open ? '\uE70E' : '\uE70D'}</span></span>`;
}

const inReviewGroup = (choices, g) => choices.filter(([c]) => c.group === g);
const sizeText = ({ bytes, unknown }) => unknown ? (bytes ? S.reviewPartialSize(fmtSize(bytes)) : S.reviewUnknownSize) : fmtSize(bytes);

function reviewGroupCard(g, visible) {
  const choices = inReviewGroup(visible, g);
  if (!choices.length) return '';
  const cands = choices.flat();
  const toggleable = choices.filter(groupable);
  const nSel = toggleable.filter(choiceChecked).length;
  const allSafe = cands.every((c) => !isBlocked(c) && c.tier === 'safe' && !c.noCopy && !manualMention(c) && !manualTrace(c));
  const open = filteringReview() ? !state.review.collapsed.has(g) : state.expanded.has(g);
  const [title, defaultDesc] = S.groups[g];
  const desc = (integratedMentions(state.plan) && S.mentionGroupDesc[g]) || defaultDesc;
  const size = reviewSize(cands);
  const scope = filteringReview() ? S.reviewGroupScope(title) : title;
  const checkedCount = choices.filter(choiceChecked).length;
  const checked = toggleable.length && nSel === toggleable.length;
  const indet = nSel > 0 && nSel < toggleable.length;
  // a preview selects nothing, so it has no checkboxes at all (a ticked but disabled box looked like a choice)
  const head = `<div class="group-head${state.preview ? ' nocheck prev' : ''}">
    ${state.preview ? '' : `<input type="checkbox" data-act="toggle-group" data-group="${g}" ${checked ? 'checked' : ''} ${indet ? 'data-indet' : ''} ${!toggleable.length ? 'disabled' : ''} aria-label="${esc(scope)}">`}
    <h3 class="group-title"><button title="${esc(desc)}" class="group-toggle" data-act="expand" data-group="${g}" aria-expanded="${open}"${open ? ` aria-controls="grp-${g}"` : ''} aria-labelledby="gt-${g}">
    <span class="tile ${allSafe ? '' : 'warn'}">${ic(S.groupIcon[g])}</span>
    <span class="grow"><span class="gname" id="gt-${g}">${esc(title)}${state.preview ? '' : ` <span class="group-count" title="${S.reviewCount(checkedCount, choices.length)}">${S.reviewGroupCount(checkedCount, choices.length)}</span>`}</span></span>
    <span class="sizeval" ${size.bytes || size.unknown ? `title="${S.reviewGroupSize}"` : ''}>${esc(size.bytes || size.unknown ? sizeText(size) : S.objects(choices.length))}</span>
    ${groupStatus(open, allSafe ? S.badgeSafe : S.badgeCall, allSafe)}</button></h3></div>`;
  let kids = '';
  if (open) {
    const sorted = [...choices.filter(([c]) => c.tier !== 'weak'), ...choices.filter(([c]) => c.tier === 'weak')];
    kids = `<div class="children" id="grp-${g}">${sorted.map((choice, i) => childRow(choice, `rd-${g}-${i}`)).join('')}</div>`;
  }
  return `<div class="card">${head}${kids}</div>`;
}

// At most one status pill. The manual registry hint comes after all existing risk warnings.
function rowPill(c, tg) {
  const p = tg.some(isBlocked) ? ['danger', S.pillBlocked]
    : tg.some(candNeedsRights) && rightsMissing(state.op) ? ['muted', S.needsRightsPill]
      : tg.some((x) => x.noCopy) ? ['warn', S.pillNoCopy]
        : tg.some((x) => x.evidence.some((e) => e.code === 'userDataLikely')) ? ['warn', S.pillUserData]
          : manualMention(c) || manualTrace(c) ? ['warn', S.pillManualMention]
            : tg.some((x) => x.volume) ? ['muted', S.pillVolume] : null;
  return p ? ` ${pill(p)}` : '';
}

const mentionWait = (c, b) => b.code === 'appStillInstalled' && b.path && state.plan?.mentionIds?.includes(c.id);
const blockLabel = (c, b) => mentionWait(c, b) ? S.mentionWaiting(visRaw(b.path)) : S.blockCode[b.code] || b.code;

const evidenceLine = (e) => `${evText(e.code)} (${e.points > 0 ? '+' : ''}${e.points})`;
function reviewBlockDetail(raw) {
  if (!raw) return '';
  if (typeof S.statusDetail[raw] === 'string') return S.statusDetail[raw];
  for (const [prefix, label] of Object.entries(S.reviewBlockDetails)) {
    if (raw.startsWith(prefix)) return `${label} ${visRaw(raw.slice(prefix.length))}`;
  }
  return '';
}
function rowReasons(c) {
  // a folder named like the program (docs/lookalike-names.md): the rule that named it, and the data warning, instead of "weak match"
  const lk = c.group === 'lookalike' ? c.evidence.find((e) => e.code === 'lookalike') : null;
  const why = lk ? [S.lookalikeRule[lk.detail] || S.lookalikeRule.unknown, ...(c.evidence.some((e) => e.code === 'userDataLikely') ? [S.lookalikeData] : [])].join(' · ')
    : c.tier === 'weak' ? S.weakMatch : [...c.evidence].sort((a, b) => b.points - a.points).map((e) => evText(e.code)).join(' · ');
  const details = c.blocks.filter((b) => !mentionWait(c, b) && b.detail);
  const blockWhy = details.map((b) => { const d = reviewBlockDetail(b.detail); return d !== S.blockCode[b.code] ? d : ''; }).filter(Boolean).join('; ');
  const blocked = c.blocks.length ? S.blocked(c.blocks.map((b) => blockLabel(c, b)).join('; ')) + (blockWhy ? ` — ${blockWhy}` : '') : '';
  const was = isRevert(c) ? S.wasNow(fmtVal(c.target.previous), fmtVal(c.ident?.val)) : '';
  const sys = isSystem(c.target) ? sysLines(c.target, c.ident).state : '';
  const bnote = c.group === 'browser' ? S.browserRowNote : c.group === 'policies' ? S.policiesRowNote : '';
  const untied = manualMention(c) ? S.mentionUntied : manualTrace(c) ? S.reviewTrace : '';
  const rights = candNeedsRights(c) ? (noRightsRow(c) ? S.reviewNoRights : S.reviewRights) : '';
  const checks = [blocked, untied, rights, was, sys, bnote].filter(Boolean);
  const evidence = [...(lk ? [why] : []), ...c.evidence.map(evidenceLine), S.score(c.score)];
  const raw = [...details.filter((b) => !reviewBlockDetail(b.detail)).map((b) => b.detail), ...c.evidence.filter((e) => e.code !== 'lookalike').map((e) => e.detail)].filter(Boolean);
  return { checks, evidence, raw, brief: [...checks, why].filter(Boolean) };
}

function reasonPanel(tg, facts, rid) {
  const possible = tg.every(tickable);
  const line = (k, text) => `<div><dt>${k}</dt><dd>${esc(visRaw(text))}</dd></div>`;
  const parts = tg.map((c, i) => {
    const { checks, evidence, raw } = facts[i];
    const method = !possible && (!state.preview || c.blocks.some((b) => b.code === 'otherVolume')) ? S.reviewNoAction
      : c.volume ? S.reviewVolume : S.reviewMethodsText[recoveryMethod(c)];
    return `${c.together ? `<strong>${esc(visRaw(candWhere(c)))}</strong>` : ''}<dl>
      ${line(S.reviewEvidence, evidence.join(' · '))}
      ${checks.length ? line(S.reviewChecks, checks.join('\n')) : ''}
      ${line(S.reviewRecovery, method)}</dl>
      ${raw.length ? `<details class="review-technical"><summary data-act="technical" data-id="${esc(c.id)}">${S.reviewTechnical}</summary><div class="mono pre">${esc(visRaw(raw.join('\n')))}</div></details>` : ''}`;
  });
  const notes = [];
  if (state.preview) notes.push(S.reviewPreviewOnly);
  if (tg.length > 1) notes.push(possible || state.preview ? S.reviewOnlyTogether : S.reviewExcluded);
  if (!state.preview && possible && tg.some(isBlocked)) notes.push(choiceChecked(tg) ? S.reviewOverride : S.reviewManual);
  return `<div class="review-reasons" id="${rid}-more">${parts.join('')}${notes.map((n) => `<p>${esc(n)}</p>`).join('')}</div>`;
}

function childRow(tg, rid) {
  const c = tg[0], facts = tg.map(rowReasons), open = state.review.reasons.has(c.id);
  const name = c.together ? S.chocoRecord(tg.length) : visRaw(candName(c));
  const reasons = facts.flatMap((f) => f.brief).map(visRaw);
  const tip = [...reasons, ...facts.flatMap((f) => [...f.evidence, ...f.raw.map(visRaw)])].join('\n');
  const folder = c.target.type === 'path'
    ? `<button class="iconbtn" data-act="folder" data-path="${esc(c.target.path)}" tabindex="-1" title="${S.showInFolder} (Enter)" aria-label="${S.showInFolder}">${ic('')}</button>` : '';
  return `<div class="child review-child ${c.tier === 'weak' ? 'weakrow' : ''}" title="${esc(tip)}" ${state.preview ? `tabindex="-1" data-act="row" data-id="${esc(c.id)}" aria-describedby="${rid}"` : ''}>
    ${state.preview ? '' : `<input type="checkbox" data-act="toggle" data-id="${esc(c.id)}" aria-label="${esc(name)}" aria-describedby="${rid}" ${choiceChecked(tg) ? 'checked' : ''} ${tg.every(tickable) ? '' : 'disabled'}>`}
    <div class="grow"><div class="t">${esc(name)}${rowPill(c, tg)}</div><div class="s">${tg.map((x) => esc(visRaw(candWhere(x)))).join('<br>')}</div>
      <span class="sr" id="${rid}">${esc(reasons.join('. '))}</span></div>
    <span class="sizeval muted">${c.target.type === 'path' ? esc(sizeText(reviewSize(tg))) : ''}</span>${folder}
    <button class="link reason-toggle" data-act="reason" data-id="${esc(c.id)}" aria-label="${esc(S.reviewReasonFor(name))}" aria-expanded="${open}" ${open ? `aria-controls="${rid}-more"` : ''}>${S.reviewReason}${ic(open ? '\uE70E' : '\uE70D')}</button>
    </div>${open ? reasonPanel(tg, facts, rid) : ''}`;
}

// Other users' leftovers (docs/profiles.md): a report only, so no checkbox and no folder button anywhere in the card.
function otherUsersCard(plan) {
  const ps = plan.otherUsers || [];
  if (!ps.length) return '';
  const open = state.expanded.has('otherUsers');
  const n = ps.reduce((s, p) => s + p.found.length, 0);
  const head = `<div class="group-head nocheck"><h3 class="group-title"><button title="${esc(S.otherUsersDesc)}" class="group-toggle" data-act="expand" data-group="otherUsers" aria-expanded="${open}"${open ? ' aria-controls="grp-otherUsers"' : ''} aria-labelledby="gt-otherUsers">
    <span class="tile warn">${ic(S.otherUsersIcon)}</span>
    <span class="grow"><span class="gname" id="gt-otherUsers">${esc(S.otherUsersTitle)}</span></span>
    <span class="sizeval">${esc(S.otherUsersSummary(ps.length, n))}</span>
    ${groupStatus(open, S.otherUsersBadge)}</button></h3></div>`;
  const profile = (p) => {
    const notes = [];
    if (p.folders !== 'read') notes.push((S.profileFolders[p.folders] || p.folders) + (p.detail ? ` (${p.detail})` : ''));
    if (p.registry !== 'read' && p.folders !== 'skipped') notes.push(S.profileRegistry[p.registry] || p.registry);
    if (p.ownCopy) notes.push(S.profileOwnCopy(p.ownCopy));
    else if (p.folders === 'read' && !p.found.length) notes.push(S.profileNothing);
    const rows = p.found.map((f) => {
      const tip = f.evidence.map((e) => `${evText(e.code)} (${e.points > 0 ? '+' : ''}${e.points})`).join('\n');
      return `<div class="child" title="${esc(tip)}"><span class="grow"><div class="t">${esc(candName(f))}</div><div class="s">${esc(candWhere(f))}</div>
        <div class="s">${esc(f.evidence.map((e) => evText(e.code)).join(' · '))}</div></span>
        <span class="sizeval muted">${f.target.type === 'path' ? fmtSize(f.size) : ''}</span></div>`;
    }).join('');
    return `<div class="child"><span class="grow"><div class="t">${esc(S.profileTitle(lastPart(p.path) || p.sid))}</div></span></div>${notesMore(notes)}${rows}`;
  };
  return `<div class="card">${head}${open ? `<div class="children" id="grp-otherUsers">${ps.map(profile).join('')}</div>` : ''}</div>`;
}

// Folders that may hold the program's own files, saves for a Steam game (docs/launchers.md): a report only, so no checkbox; one button per folder opens it in Explorer.
function savesCard(plan) {
  const ps = plan.saves || [];
  if (!ps.length) return '';
  const l = state.preview ? state.details?.launch : state.op?.launch;
  return `<div class="card" id="saves"><h3 style="margin-bottom:8px">${esc(l?.launcher?.kind === 'steam' ? S.savesTitle : S.yourFilesTitle)}</h3>${ps.map((p) => `<div class="child"><span class="grow"><div class="s mono">${pathWbr(p)}</div></span>
    <button class="btn secondary" data-act="folder" data-path="${esc(p)}">${S.showInFolder}</button></div>`).join('')}</div>`;
}

// Folders named almost like the program (docs/lookalike-names.md): a report only, never removed here; the rule and the data warning sit in the row.
function lookalikeCard(plan) {
  const ps = plan.lookalikes || [];
  if (!ps.length) return '';
  return `<div class="card" id="lookalikes"><h3 style="margin-bottom:8px">${esc(S.lookalikeTitle)}</h3>${ps.map((x) => `<div class="child"><span class="grow"><div class="s mono">${pathWbr(x.path)}</div>
    <div class="s muted">${esc(S.lookalikeRule[x.rule] || S.lookalikeRule.unknown)}${x.userData ? ' · ' + esc(S.lookalikeData) : ''}</div></span>
    <button class="btn secondary" data-act="folder" data-path="${esc(x.path)}">${S.showInFolder}</button></div>`).join('')}</div>`;
}

// A friend's install log as a report (roadmap 3l, docs/shared-logs.md): rows that exist here, report only. No checkbox, no data-group, no group-toggle anywhere
// in the card (Ctrl+A and the group checkboxes only know candidate groups), and nothing here reads or changes `state.plan` or `state.selected`.
// `state.sh` is {key, seq, data}: `key` names the program (preview) or operation (review) the answer is for; a failed read shows no card (it is a hint).
// shortcut: the import button is in the preview only (an uninstalled program has no registry entry to match), upgrade: import from the card of a leftovers-only row if asked.
let shSeq = 0, shBusy = false;
const shKey = () => (state.preview ? (state.appId ? `app:${state.appId}` : '') : state.op ? `op:${state.op.id}` : '');
function shLoad() {
  const key = shKey();
  if (!key) return;
  const seq = ++shSeq;
  state.sh = { key, seq, data: null };
  const [cmd, args] = state.preview ? ['shared_for_app', { id: state.appId }] : ['shared_for_op', { opId: state.op.id }];
  invoke(cmd, args).then((data) => { if (state.sh?.seq === seq) set({ sh: { ...state.sh, data } }); }).catch(() => {});
}
function shEnsure() {
  if (state.view !== 'review') { if (state.sh) state.sh = null; return; }
  const key = shKey();
  if (key && state.sh?.key !== key) shLoad();
}
const fmtIso = (v) => { const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(v ?? '')); return m ? `${m[3]}.${m[2]}.${m[1]}` : esc(v ?? ''); };
function sharedErr(e) {
  const s = String(e), code = /SHARED_[A-Z_]+/.exec(s)?.[0];
  if (!code) return errText(e);
  const field = code === 'SHARED_NO_MATCH' ? /SHARED_NO_MATCH: (\w+)/.exec(s)?.[1] : '';
  const base = S.sharedErrors[code] || errText(e);
  return field && S.sharedErrNoMatchField[field] ? `${base} (${S.sharedErrNoMatchField[field]})` : base;
}
function sharedCard() {
  const w = state.sh;
  if (!w || w.key !== shKey() || !w.data) return '';
  const d = w.data, canImport = state.preview && !state.details?.app.package;
  if (!d.log && !d.stale.length && !canImport) return '';
  const rows = d.rows.map((r) => `<div class="child"><span class="grow"><div class="s mono">${pathWbr(r.path)}</div>
    <div class="s muted">${esc(S.sharedKind[r.kind] || r.kind)}${r.createdMs ? ' · ' + esc(S.sharedCreated(new Date(r.createdMs).toLocaleDateString('ru-RU'))) : ''}</div></span>
    ${r.kind === 'key' ? '' : `<button class="btn secondary" data-act="folder" data-path="${esc(r.path)}">${S.showInFolder}</button>`}</div>`).join('');
  const head = d.log ? `<div class="s muted">${esc(S.sharedLog(fmtIso(d.log.traced), d.log.entries))}</div>` : '';
  const why = d.why === 'ownTrace' ? strip('info', S.sharedOwnTrace) : d.why === 'tooMany' ? strip('warn', S.sharedTooMany) : '';
  const none = d.log && !d.why && !d.rows.length ? `<div class="muted">${S.sharedNone}</div>` : '';
  const del = (x) => `<button class="btn secondary" data-act="shared-remove" data-id="${esc(x.id)}">${S.sharedRemove}</button>`;
  const stale = d.stale.map((x) => `<div class="child"><span class="grow s muted">${esc(S.sharedStale(fmtIso(x.traced)))}</span>${del(x)}</div>`).join('');
  const ask = state.shAsk ? strip('warn', S.sharedReplaceAsk(fmtIso(state.shAsk.date)), `<button class="btn secondary" data-act="shared-import-replace">${S.sharedReplace}</button> <button class="btn secondary" data-act="shared-ask-no">${S.sharedKeep}</button>`) : '';
  return `<div class="card" id="sharedlog"><h3 style="margin-bottom:8px" title="${esc(S.sharedSub)}">${esc(S.sharedTitle)}</h3>
    ${head}${why}${ask}${rows}${none}${stale}${d.rows.length ? notesMore([S.sharedFootnote]) : ''}
    <div class="acts" style="margin-top:12px">${d.log ? del(d.log) : ''}${canImport ? `<button class="btn secondary" data-act="shared-import">${S.sharedImport}</button>` : ''}</div></div>`;
}
async function sharedImport(replace) {
  if (shBusy || !state.preview || !state.appId) return;
  shBusy = true;
  try {
    const r = await invoke('shared_import', { appId: state.appId, replace, title: S.sharedImportTitle, filter: S.sharedFilter });
    state.shAsk = null; state.sh = null;
    set({ error: null, toast: r ? { text: S.sharedImported } : state.toast });
  } catch (e) {
    const m = /SHARED_EXISTS: (\S+)/.exec(String(e));
    if (m) set({ shAsk: { date: m[1] }, error: null }); else set({ error: sharedErr(e), shAsk: null });
  } finally { shBusy = false; }
}
async function sharedExportOpen(traceId) {
  const pending = beginTransition();
  const current = () => pending() && state.view === 'trace' && state.trace?.phase === 'done' && state.trace.summary.id === traceId;
  try {
    const p = await invoke('shared_export_preview', { traceId });
    if (!current()) return;
    set({ shx: { traceId, rows: p.rows, leftOut: p.leftOut, ticked: new Set(p.rows.filter((r) => !r.mark).map((r) => r.id)) }, modal: 'shared-export', error: null });
  } catch (e) { if (current()) set({ error: sharedErr(e) }); }
}
async function sharedExportGo() {
  const x = state.shx;
  if (shBusy || !x || !x.ticked.size) return;
  shBusy = true;
  try {
    const path = await invoke('shared_export_save', { traceId: x.traceId, ids: x.rows.filter((r) => x.ticked.has(r.id)).map((r) => r.id), title: S.sharedExportTitle, filter: S.sharedFilter });
    if (path) set({ modal: null, shx: null, toast: { text: S.sharedExported(path), path } });
  } catch (e) { set({ modal: null, shx: null, error: sharedErr(e) }); }
  finally { shBusy = false; }
}

// References into the program's folder (docs/references.md): a report only, so no checkbox and no folder button anywhere in the card.
// shortcut: not shown in the result and history views; records are grouped per kind and file here only (the core keeps one record per registry entry).
const REF_KINDS = ['firewall', 'handler', 'com', 'eventSource', 'run'];
// the Group Policy and MDM stores of firewall rules (and the sandbox's stand-ins): reported, never removed
const FW_POLICY = /\\Policies\\Microsoft\\WindowsFirewall\\|\\FirewallPolicy\\Mdm\\|Firewall(Policy|Mdm)Rules$/i;
function referencesCard(plan) {
  const r = plan.references;
  if (!r || !(r.found.length || r.unchecked.length || r.droppedKeys || r.error)) return '';
  const open = state.expanded.has('references');
  const runOnly = (r.found.length || r.unchecked.length) && r.found.every((x) => x.kind === 'run') && r.unchecked.every((x) => x.kind === 'run');
  const fileKey = (x) => String(x.path).toLowerCase();
  const files = new Set(r.found.map(fileKey)).size;
  const gone = new Set(r.found.filter((x) => x.missing).map(fileKey)).size;
  const partial = r.unchecked.length > 0 || r.droppedKeys > 0 || !!r.error;
  const head = `<div class="group-head nocheck"><h3 class="group-title"><button title="${esc(runOnly ? S.refsRunScope : S.refsDesc)}" class="group-toggle" data-act="expand" data-group="references" aria-expanded="${open}"${open ? ' aria-controls="grp-references"' : ''} aria-labelledby="gt-references">
    <span class="tile warn">${ic(S.refsIcon)}</span>
    <span class="grow"><span class="gname" id="gt-references">${esc(S.refsTitle)}</span></span>
    <span class="sizeval">${esc(S.refsSummary(r.found.length, files, gone, partial))}</span>
    ${groupStatus(open, S.refsBadge)}</button></h3></div>`;
  if (!open) return `<div class="card">${head}</div>`;
  // One row per kind and file: a program can register a hundred ProgIDs for one exe.
  const rows = new Map();
  for (const x of r.found) {
    const k = `${x.kind}|${fileKey(x)}`;
    if (!rows.has(k)) rows.set(k, { kind: x.kind, path: x.path, missing: x.missing, items: [] });
    rows.get(k).items.push(x);
  }
  const groups = [...rows.values()].sort((a, b) => (REF_KINDS.indexOf(a.kind) - REF_KINDS.indexOf(b.kind)) || (b.missing - a.missing));
  const row = (g) => {
    const labels = g.items.map((x) => x.kind === 'run' ? S.refRunLabel(x.label, x.key.hive === 'hklm', x.key.view) : x.label);
    const tip = g.items.slice(0, 20).map((x) => `${x.label} — ${regDisplay(x.key)}${x.value ? ` → ${x.value}` : ''}`).join('\n')
      + (g.items.length > 20 ? `\n${S.refMore(g.items.length - 20)}` : '');
    const what = `${S.refKind[g.kind] || g.kind}: ${S.refCount(g.items.length)} · ${labels.slice(0, 3).join(', ')}${labels.length > 3 ? ` ${S.refMore(labels.length - 3)}` : ''}`;
    return `<div class="child" title="${vis(tip)}"><span class="grow"><div class="t">${vis(lastPart(g.path))}</div><div class="s">${visWbr(g.path)}</div>
      <div class="s">${vis(what)}</div>${g.missing ? `<div class="s">${esc(S.refMissing)}</div>` : ''}</span></div>`;
  };
  const notes = [
    ...(plan.candidates.some((c) => c.group === 'handlers') ? [S.refHandlersOffered] : []),
    ...(plan.candidates.some((c) => c.group === 'firewall') ? [S.refFirewallOffered] : []),
    ...(r.found.some((x) => x.kind === 'firewall' && FW_POLICY.test(x.key.path)) ? [S.refFirewallPolicy] : []),
    ...(r.error ? [S.refFailed] : r.found.length ? [] : [S.refNothing]),
    ...r.unchecked.map((u) => S.refUnchecked(regDisplay(u.key), u.denied ? S.refNoAccess : u.detail)),
    ...(r.dropped ? [S.refDropped(r.dropped)] : []),
    ...(r.droppedKeys ? [S.refDroppedKeys(r.droppedKeys)] : []),
    ...(runOnly ? [] : [S.refSecurityLog]),
  ];
  const scope = runOnly ? `<div class="child"><div class="s">${esc(S.refsRunScope)}</div></div>` : '';
  return `<div class="card">${head}<div class="children" id="grp-references">${scope}${groups.map(row).join('')}${notesMore(notes)}</div></div>`;
}

// Mentions in the registry (docs/mentions.md): a report only, so no checkbox and no folder button anywhere in the card. Started once per review (`startMentions`) and
// cancelled from one place (`mentionsGuard`, the first thing `render` does). Its data-group names are `mentions` and `mentions-<group>`, never a candidate group
// (Ctrl+A only acts on a visible candidate group).
// shortcut: reports are available only in the review. Add history if a saved snapshot is ever stored with an operation.
const MENT_GROUPS = ['program', 'installer', 'windows', 'other'];
const MENT_ENTRIES_MAX = 50;
let mseq = 0;
const inMentionReview = (m) => !!m && state.view === 'review' && !state.preview && !integratedMentions(state.plan) &&
  state.op?.id === m.opId && state.plan?.createdMs === m.planMs && state.mentions?.seq === m.seq;
function cancelMentions({ opId, planMs, ticket }) {
  // Before the ticket arrives there is no worker. The awaiting caller will retire the ticket.
  if (ticket) invoke('mentions_cancel', { opId, planMs, ticket }).catch(() => { /* also bounded by the walk deadline */ });
}
function mentionsGuard() {
  const m = state.mentions;
  if (!m || m.status !== 'busy' || inMentionReview(m)) return;
  state.mentions = null;
  cancelMentions(m);
}
async function startMentions(op, fresh = false) {
  if (integratedMentions(op.plan)) { state.mentions = null; return; }
  const planMs = op.plan.createdMs, seq = ++mseq;
  const m = state.mentions = { opId: op.id, planMs, seq, status: 'busy', report: null };
  state.mopen = new Set(['g:program']);
  render();
  try {
    m.ticket = await invoke('mentions_reserve', { opId: op.id, planMs, fresh });
    if (!inMentionReview(m)) { cancelMentions(m); return; }
    const report = await invoke('mentions_find', { opId: op.id, planMs, ticket: m.ticket });
    if (inMentionReview(m)) set({ mentions: { ...m, status: 'done', report } });
  } catch {
    if (inMentionReview(m)) set({ mentions: { ...m, status: 'failed' } });
  }
}
const canSaveMentions = (m) => m.status === 'done' && !m.report.why && m.report.cut !== 'cancel' && m.report.reportId > 0;
async function saveMentions() {
  const m = state.mentions;
  if (!inMentionReview(m) || !canSaveMentions(m) || state.busy || m.saving) return;
  set({ mentions: { ...m, saving: true, saveError: null } });
  try {
    const path = await invoke('mentions_export', { opId: m.opId, planMs: m.planMs, reportId: m.report.reportId, title: S.mentSaveFolder });
    if (inMentionReview(m)) set({ mentions: { ...m, saving: false, saveError: null }, ...(path ? { toast: { text: S.mentSaved(visRaw(path)), path } } : {}) });
  } catch (e) {
    if (inMentionReview(m)) set({ mentions: { ...m, saving: false, saveError: errText(e) } });
  }
}
// the key path up to its third component (the sandbox's own base key is not counted)
const mentTop = (k) => {
  const p = state.info?.sandbox ? String(k.path).replace(/^Software\\uniinstaller-tests\\[^\\]+\\/i, '') : String(k.path);
  return p.split('\\').slice(0, 3).join('\\');
};
// keys Windows does not let us read are not mentioned in the window (the owner, 2026-12-16); `uni mentions` counts them
const mentPartial = (r) => !!(r.cut || r.dropped || r.error || r.userSkipped);
function mentionsCard(plan) {
  const m = state.mentions;
  if (state.preview || integratedMentions(plan) || !m || m.opId !== state.op?.id || m.planMs !== plan.createdMs) return '';
  const r = m.report;
  const open = state.expanded.has('mentions');
  const rowsOf = (g) => {
    const rows = new Map();
    for (const x of r.found.filter((y) => y.group === g)) {
      const top = mentTop(x.key), k = `${x.key.hive}|${x.key.view}|${top.toLowerCase()}`;
      if (!rows.has(k)) rows.set(k, { id: `r:${g}|${k}`, key: { hive: x.key.hive, view: x.key.view, path: top }, items: [] });
      rows.get(k).items.push(x);
    }
    return [...rows.values()];
  };
  const nrows = r ? MENT_GROUPS.reduce((n, g) => n + rowsOf(g).length, 0) : 0;
  const summary = m.status === 'busy' ? S.mentBusy : m.status === 'failed' ? S.mentFailed
    : r.why ? S.mentNotRun : r.found.length ? S.mentSummary(r.found.length, nrows, mentPartial(r)) : S.mentNone + (mentPartial(r) ? S.mentPartial : '');
  const head = `<div class="group-head nocheck"><h3 class="group-title"><button title="${esc(S.mentDesc)}" class="group-toggle" data-act="expand" data-group="mentions" aria-expanded="${open}"${open ? ' aria-controls="grp-mentions"' : ''} aria-labelledby="gt-mentions">
    <span class="tile warn">${ic(S.mentIcon)}</span>
    <span class="grow"><span class="gname" id="gt-mentions">${esc(S.mentTitle)}</span></span>
    <span class="sizeval" role="status">${m.status === 'busy' ? '<span class="spinner sm" aria-hidden="true"></span> ' : ''}${esc(summary)}</span>
    ${groupStatus(open, S.mentBadge)}</button></h3></div>`;
  if (!open) return `<div class="card">${head}</div>`;
  const note = (t) => `<div class="child"><span class="grow"><div class="s">${esc(t)}</div></span></div>`;
  if (m.status !== 'done') {
    const failed = m.status === 'failed';
    return `<div class="card">${head}<div class="children" id="grp-mentions">${note(failed ? S.mentErrorNote : S.mentBusy)}${failed ? `<div class="child"><button class="btn secondary" data-act="mention-again" ${dis()}>${S.mentAgain}</button></div>` : ''}</div></div>`;
  }
  const entry = (x) => {
    const where = x.value == null ? ` ${S.mentKeyName.toLowerCase()}` : ` → ${x.value || S.mentDefault}`;
    return `<div class="s mono">${vis(regDisplay(x.key))}${vis(where)}: ${vis(x.text)}</div>`;
  };
  const row = (g) => {
    const open = state.mopen.has(g.id);
    const names = [...new Set(g.items.map((x) => x.value).filter((v) => v != null).map((v) => v || S.mentDefault))];
    const owners = [...new Set(g.items.map((x) => x.owner).filter(Boolean))];
    const pills = [g.items.some((x) => x.list) ? S.mentList : '', g.items.some((x) => x.binary) ? S.mentBinary : '', g.items.some((x) => x.where === 'keyName') ? S.mentKeyName : ''].filter(Boolean).map((t) => `<span class="pill muted">${esc(t)}</span>`).join(' ');
    const shown = g.items.slice(0, MENT_ENTRIES_MAX);
    return `<div class="mrowbox"><button class="child mrow" data-act="mention-row" data-id="${esc(g.id)}" aria-expanded="${open}" title="${esc(S.mentRowOpen)}"><span class="grow"><div class="t mono">${vis(regDisplay(g.key))}</div>
      <div class="s">${esc(S.mentRowCount(g.items.length))}${names.length ? ' · ' : ''}${vis(names.slice(0, 3).join(', '))}${names.length > 3 ? esc(` ${S.mentMoreValues(names.length - 3)}`) : ''}</div>
      ${owners.length ? `<div class="s">${esc(S.mentOwner(owners.join(', ')))}</div>` : ''}${pills ? `<div class="s">${pills}</div>` : ''}</span><span class="ic chev" aria-hidden="true">${open ? '' : ''}</span></button>
      ${open ? `<div class="mentries">${shown.map(entry).join('')}${g.items.length > shown.length ? `<div class="s">${esc(S.mentEntriesMore(g.items.length - shown.length))}</div>` : ''}</div>` : ''}</div>`;
  };
  const groups = MENT_GROUPS.map((g) => {
    const rows = rowsOf(g);
    if (!rows.length) return '';
    const gopen = state.mopen.has(`g:${g}`), [title, desc] = S.mentGroups[g];
    return `<div class="mgroup" data-group="mentions-${g}"><button title="${esc(desc)}" class="group-toggle mgtoggle" data-act="mention-group" data-id="g:${g}" aria-expanded="${gopen}"><span class="grow"><span class="gname">${esc(title)}</span></span>
      <span class="sizeval">${esc(S.mentRowCount(rows.reduce((n, x) => n + x.items.length, 0)))}</span><span class="ic chev" aria-hidden="true">${gopen ? '' : ''}</span></button>${gopen ? rows.map(row).join('') : ''}</div>`;
  }).join('');
  const sk = r.skipped, offered = sk.offered + sk.references + sk.targeted;
  const notes = [
    ...(r.why ? [S.mentWhy[r.why] || r.why] : []),
    ...(r.error ? [S.mentErrorNote] : []),
    ...(!r.why && !r.found.length && !r.error ? [S.mentNone] : []),
    ...(r.spellings.length > 1 ? [S.mentSpellings(r.spellings.map(visRaw).join('; '))] : []),
    ...(r.formsDropped.length ? [S.mentFormsDropped(r.formsDropped.map(visRaw).join('; '))] : []),
    ...(r.formsCut ? [S.mentFormsCut] : []),
    ...(offered ? [S.mentOffered(offered)] : []),
    ...(sk.installer ? [S.mentInstallerRecords(sk.installer)] : []),
    ...(sk.nested ? [S.mentNested(sk.nested)] : []),
    ...(r.notWalked.length ? [S.mentNotWalked(r.notWalked.map((k) => visRaw(regDisplay(k))).join('; '))] : []),
    ...(r.vanished ? [S.mentVanished(r.vanished)] : []),
    ...(r.tooLong ? [S.mentTooLong(r.tooLong)] : []),
    ...(r.tooDeep ? [S.mentTooDeep(r.tooDeep)] : []),
    ...(r.dropped ? [S.mentDropped(r.dropped)] : []),
    ...(r.links ? [S.mentLinks(r.links)] : []),
    ...(r.cut ? [S.mentCut[r.cut] || r.cut] : []),
    ...(r.userSkipped ? [S.mentUserSkipped] : []),
    ...(r.why ? [] : [S.mentNotSearched, S.mentStats(r.keys, r.ms)]),
  ];
  const save = canSaveMentions(m);
  const actions = r.why ? '' : `<div class="child ment-actions">
    <button class="btn secondary" data-act="mention-again" ${m.saving ? 'disabled' : dis()}>${S.mentAgain}</button>
    ${save ? `<button class="btn secondary" data-act="mention-export" aria-describedby="ment-save-note" ${m.saving ? 'aria-disabled="true" aria-busy="true"' : dis()}>${m.saving ? S.mentSaving : S.mentSave}</button>
    <div class="s" id="ment-save-note">${mentPartial(r) ? S.mentSavePartial + ' ' : ''}${S.mentSaveNote}</div>` : ''}
    ${m.saveError ? `<div class="s" role="alert">${esc(S.mentSaveError(m.saveError))}</div>` : ''}</div>`;
  return `<div class="card">${head}<div class="children" id="grp-mentions">${groups}${notesMore(notes)}${actions}</div></div>`;
}

function reviewSummary({ counts, size, chosen }) {
  const open = state.review.summaryOpen;
  const totals = Object.entries(S.reviewMethods).map(([k, label]) =>
    `<span data-method="${k}" class="${k === 'permanent' && counts[k] ? 'risk' : ''}">${label} <b>${counts[k]}</b></span>`);
  const notes = Object.entries(S.reviewRisks).filter(([k]) => counts[k]).map(([k, label]) => S.reviewRiskCount(label, counts[k]));
  if (size.unknown) notes.push(S.reviewUnknown(size.unknown));
  const info = [S.reviewScope, ...(counts.quarantine ? [S.reviewSpace] : []), S.reviewBackup];
  const secondary = chosen.filter((choice) => choice.some((c) => c.volume)).length;
  if (secondary) {
    notes.unshift(S.volumeCount(secondary));
    info.push(S.reviewVolume, S.volumeKeep);
  }
  if (chosen.some((choice) => choice.length > 1)) info.push(S.reviewMixed);
  return `<section class="review-summary" aria-label="${S.selected}">
    <div class="review-line">${totals.join('')}
      <button class="link" data-act="summary-info" aria-expanded="${open}" ${open ? 'aria-controls="review-info"' : ''}>${S.reviewSummary}${ic(open ? '\uE70E' : '\uE70D')}</button>
    </div>
    ${notes.length ? `<div class="review-flags">${notes.map((n) => `<span>${esc(n)}</span>`).join('')}</div>` : ''}
    ${open ? `<div id="review-info">${info.map((n) => `<p>${n}</p>`).join('')}</div>` : ''}
  </section>`;
}

function reviewChanges() {
  const { compared, changes: d, changesOpen: open, removed, index } = state.review;
  if (!compared) return '';
  if (!d) return strip('info', `${S.reviewCompareLost} ${S.reviewResetNote}`);
  const kinds = Object.keys(S.reviewDiffKinds).filter((k) => d[k].length);
  const summary = kinds.map((k) => S.reviewRiskCount(S.reviewDiffKinds[k], d[k].length)).join('  ·  ');
  const replaced = new Set(d.replaced);
  const sections = !open ? '' : kinds.map((k) => {
    const labels = k === 'gone' ? removed : d[k].map((id) => {
      const c = index.byId.get(id)?.find((x) => x.id === id);
      return `${c ? candWhere(c) : id}${replaced.has(id) ? ` — ${S.reviewNewFile}` : ''}`;
    });
    return `<h3>${S.reviewDiffKinds[k]}</h3><ul>${labels.map((s) => `<li>${esc(visRaw(s))}</li>`).join('')}</ul>`;
  }).join('');
  return `<section class="review-diff">
    ${kinds.length ? `<button class="link" data-act="review-changes" aria-expanded="${open}" ${open ? 'aria-controls="review-delta"' : ''}>${S.reviewDiff}${ic(open ? '\uE70E' : '\uE70D')}</button> <span>${esc(summary)}</span>` : S.reviewNoDiff}
    ${d.rootChanged ? `<p>${S.reviewRootChanged}</p>` : ''}
    ${d.incomplete ? `<p class="risk">${S.reviewComparePartial}</p>` : ''}
    <p class="muted">${S.reviewResetNote}</p>
    ${open ? `<div id="review-delta">${sections}</div>` : ''}
  </section>`;
}

function reviewToolbar({ visible, hidden }) {
  const { query, filter, index } = state.review;
  const options = Object.entries(S.reviewFilters).filter(([k]) => !state.preview || !['selected', 'lifted'].includes(k));
  const result = [S.reviewFound(visible.length, index.choices.length), ...(hidden ? [S.reviewHidden(hidden)] : [])];
  const active = filteringReview();
  return `<div id="review-tools" class="toolbar">
    <div class="search">${ic('\uE721')}<input id="rq" type="search" autocomplete="off" spellcheck="false" aria-label="${S.reviewQuery}" placeholder="${S.reviewPlaceholder}" value="${esc(query)}" aria-controls="revlist"></div>
    <select id="rfilter" aria-label="${S.reviewFilter}" aria-controls="revlist">${options.map(([k, label]) => `<option value="${k}" ${k === filter ? 'selected' : ''}>${label}</option>`).join('')}</select>
    ${active ? `<button class="link" data-act="review-reset">${S.reviewReset}</button>` : ''}
    ${!state.preview && filter !== 'selected' ? `<button class="btn secondary" data-act="selected-only" ${!state.selected.size ? 'disabled' : ''}>${S.reviewInspect}</button>` : ''}
    ${active ? `<div class="review-scope"><span id="review-found">${esc(result.join(' · '))}</span> ${!state.preview ? S.reviewVisible : ''}</div>` : ''}
  </div>`;
}

// The uninstaller of the program that was previewed can be started from the preview (its card is loaded, the command is usable).
const canRunFromPreview = () => !!state.details && state.details.app.id === state.appId && !state.details.launchError;
views.review = () => {
  const plan = state.plan, op = state.op;
  const current = reviewNow(), total = state.review.index.choices.length;
  const eyebrow = state.preview ? S.previewEyebrow : isPkgOp(op) ? S.pkgRemovedEyebrow : op.forced ? S.forceEyebrow(op.native?.exitCode) : op.launch?.launcher ? S.steamRemovedEyebrow : S.removedEyebrow(op.native?.exitCode);
  const strips = [];
  if (!state.preview && plan.mentionsCut) {
    const why = S.registryCutReasons[plan.mentionsCut] || S.registryCutReasons.failed;
    strips.push(`<div class="strip warn" role="status" title="${esc(why)}"><span>${esc(S.registryIncomplete)}<span class="sr"> ${esc(why)}</span></span></div>`);
  }
  if (plan.stillRunning?.length) strips.push(strip('warn', S.stillRunning(plan.stillRunning.join(', '))));
  if (plan.installDirStatus.type === 'rejected') {
    const st = plan.installDirStatus;
    strips.push(st.reason === 'LEFTOVERS_FOLDER_PRESENT' ? strip('warn', S.leftoversFolder(plan.installDir || state.op?.app.installLocation || '')) : strip('warn', S.dirRejected(S.statusDetail[st.reason] || st.reason)));
  }
  const msiN = !state.preview && op?.msi ? op.msi.paths.length : 0;
  if (plan.installDirStatus.type === 'notSet') strips.push(strip('warn', op?.forced ? S.forceFileOnly(op.forced.picked) : msiN ? S.dirNotSetMsi : S.dirNotSet));
  if (op?.forced) {
    strips.push(strip('info', S.forceReviewNote));
    if (!op.forced.searchNames.length) strips.push(strip('warn', S.forceNoNameSearch(op.app.displayName)));
  }
  strips.push(...rightsStrips(op, plan.candidates.some(candNeedsRights)));
  if (op && !state.preview) strips.push(restartStrip(op));
  if (state.busage?.length) strips.push(strip('info', S.browserUsage(state.busage)));
  if (plan.packagesUnread) strips.push(strip('warn', S.packagesUnread));
  if (plan.managersUnread) strips.push(strip('warn', S.managersUnread));
  if (current.counts.permanent) {
    const grouped = current.chosen.some((choice) => choice.length > 1 && choice.some((c) => c.noCopy));
    strips.push(strip('warn', grouped ? S.reviewGroupedRisk : S.noCopyStrip(current.counts.permanent)));
  }
  const tu = plan.trace;
  if (tu) {
    const when = fmtDate(tu.createdMs);
    if (tu.trusted) {
      { const [u0, u1] = S.traceUsed(when); strips.push(strip('info', [u0, tu.reported ? `${u1} ${S.traceReported(tu.reported)}` : u1])); }
    } else {
      strips.push(strip('warn', S.traceNotUsed(when, S.distrust[tu.distrust] || tu.distrust)));
    }
  }
  const { rows: sel, chosen, size, visible, hidden, counts } = current;
  const n = chosen.length, regN = sel.filter(isRegistry).length;
  const registryOnly = !state.preview && integratedMentions(plan) && plan.candidates.length > 0 && plan.candidates.every(isRegistry);
  const amount = registryOnly ? S.registryRecords(regN) : S.reviewCount(n, total);
  const summary = registryOnly ? S.registryFound(total) : sel.some((c) => c.target.type === 'path') ? S.reviewFiles(sizeText(size)) : '';
  const incomplete = plan.mentionsCut || plan.packagesUnread || plan.managersUnread;
  const previewFiles = state.preview ? plan.candidates.filter((c) => c.target.type === 'path' && !isBlocked(c)) : [];
  const title = !total ? (incomplete ? S.reviewPartialTitle : S.reviewDoneTitle) : state.preview ? S.reviewTotal(total) : amount;
  const subtitle = previewFiles.length ? S.reviewFiles(sizeText(reviewSize(previewFiles))) : summary;
  const bigLine = `<h1 class="big">${esc(title)}</h1>${subtitle ? `<p class="count">${esc(subtitle)}</p>` : ''}`;
  const who = state.preview ? state.details?.app : op?.app; // the identity line: the program the preview or the removal is about
  const head = `<div class="head review-heading"><div class="ident">${who ? appTile(who, 'sm') : ''}
    <div>${who ? `<span>${esc(visRaw(who.displayName))}</span>` : ''}<p class="eyebrow">${esc(eyebrow)}</p></div></div>
    <div>${bigLine}</div></div>`;
  const groups = GROUPS.map((g) => reviewGroupCard(g, visible)).join('') || `<p class="muted" id="review-empty">${S.reviewEmpty}</p>`;
  const controls = reviewChanges() + (total ? (state.preview ? '' : reviewSummary(current)) + reviewToolbar(current) : '');
  const rescan = state.preview ? '' : `<button class="btn secondary" data-act="scan-op" title="${S.reviewScanTip}" ${dis()}>${S.scanAgain}</button>`;
  const content = total ? groups : `<div class="card"><h3>${incomplete ? S.noCheckedLeftovers : S.noLeftovers}</h3>
    <div class="review-line" style="margin-top:14px">${rescan}<button class="btn primary" data-act="home">${S.done}</button></div></div>`;
  const body = `${controls}<div id="revlist" data-before="#rq" data-rove=".group-head input[data-act=toggle-group], .group-toggle, .child input[data-act=toggle], .child[data-act=row], .reason-toggle, .review-technical summary, .mrow">${content + otherUsersCard(plan) + referencesCard(plan) + mentionsCard(plan) + lookalikeCard(plan) + sharedCard() + savesCard(plan)}</div>`;
  const warnings = [hidden && S.reviewHidden(hidden), counts.permanent && S.reviewNoCopyCount(counts.permanent)].filter(Boolean);
  const bar = state.preview
    ? `<div></div><div class="acts"><button class="btn secondary" data-act="back-card">${S.back}</button>
       ${canRunFromPreview() ? `<button class="btn primary" data-act="preview-run" ${dis()}>${S.runUninstaller}</button>` : ''}</div>`
    : `<div class="review-bar"><div class="tot">${esc(amount)}</div><div class="lbl${warnings.length ? ' risk' : ''}">${esc(warnings.join(' · ') || summary)}</div></div>
       <div class="acts">${rescan}
       <button class="btn primary" data-act="apply" ${dis()} ${sel.length ? '' : 'disabled'}>${hidden ? S.reviewSelected(n) : ic('') + ' ' + S.deleteSelected}</button></div>`;
  const nav = `<div class="review-nav"><button class="link back" data-act="home">${ic('')} ${S.allPrograms}</button><button class="link" data-act="export-json">${S.exportJson}</button></div>`;
  return { html: `<div class="col">${nav}${head}${strips.join('')}${body}</div>`, bar: plan.candidates.length || state.preview ? bar : '' };
};

// A removed package is back: Windows registers its family again for this user (live read, so an app installed by hand counts too).
const pkgBack = (op) => isPkgOp(op) && op.entryAfter === 'gone' && !!pkgLive(op)?.options?.registered;
// The strips of a package operation: what is not recoverable by Uninstaller and the ways back (D10), the unsettled outcome, the folder Windows left.
function pkgStrips2(op) {
  if (!isPkgOp(op)) return '';
  const l = pkgLive(op), o = l?.options, out = [];
  if (pkgUnsettled(op)) out.push(strip('warn', S.pkgUnsettled(detailText(op.statusDetail)), `<button class="btn secondary" data-act="pkg-reconcile" ${dis()}>${S.recheck}</button>`));
  if (op.entryAfter === 'gone' && o) {
    const data = op.items.find((i) => pkgDataItem(op, i) && !i.restore && !op.backupDeleted);
    if (o.registered) {
      out.push(strip('info', S.reinstalledStrip, data ? `<button class="btn secondary" data-act="pkg-restore-data" ${dis()}>${S.restoreData}</button>` : ''));
    } else {
      const btns = (o.staged ? `<button class="btn secondary" data-act="pkg-reinstall-ask" ${dis()}>${S.reinstall}</button>` : '')
        + (o.storeUri ? `<button class="btn secondary" data-act="pkg-open-store" ${dis()}>${S.openStore}</button>` : '');
      out.push(strip('info', S.pkgGone, btns));
      // shortcut: the App Installer source is shown as text only (untrusted, never a link), upgrade: AddPackageByAppInstallerFileAsync after an explicit confirmation.
      if (!o.staged && !o.storeUri) {
        const u = op.app.package?.installerUri;
        out.push(strip('info', S.pkgReinstallSource, u ? `<span class="mono">${esc(u)}</span><button class="btn secondary" data-act="pkg-copy-uri">${S.copyText}</button>` : ''));
      }
    }
  }
  // Windows still installs the removed app for new users: the same dialog as on the card, with the loss block (the user's own copy is gone)
  if (op.entryAfter === 'gone' && l?.prov?.provisioned && !l.prov.block) out.push(strip('info', S.provStill, `<button class="btn secondary" data-act="prov-ask-op" ${dis()}>${S.provBtn}</button>`));
  if (l?.left && op.entryAfter === 'gone') out.push(strip('info', S.pkgLeft(l.left), `<button class="btn secondary" data-act="folder" data-path="${esc(l.left)}">${S.showInFolder}</button>`));
  return out.join('');
}
function recoveryPanel(op, nRest, nSelected) {
  const r = op.recovery;
  const summary = state.history?.find((h) => h.op?.id === op.id && !!h.op.protected === !!op.protected)?.op;
  const eligible = !op.backupDeleted && restorable(op).length > 0;
  // A new write moves the age anchor. Never reuse the date from a history row opened before it.
  const snapshot = state.fromHistory?.snapshot === op && summary?.itemCount === op.items.length && summary.status === op.status
    && !!summary.backupDeleted === !!op.backupDeleted ? summary : null;
  const due = eligible && backupWindow(snapshot || { protected: op.protected, hasBackup: true }, state.bk, state.info.protected, Date.now());
  const policy = [S.storeName(op.protected), eligible && op.backupBytes ? S.historyEstimate(fmtSize(op.backupBytes)) : '',
    due?.days && !snapshot ? S.historyPolicy(due.days) : policyNote(due)].filter(Boolean);
  const showDate = due?.days && !snapshot && !inBatch() && !r?.interrupted
    ? ` <button class="link" data-act="history-date">${S.historyShowDate}</button>` : '';
  const vendor = r && S.nativeOutcome[r.native];
  const native = vendor ? [vendor, r.exitCode != null && S.recoveryCode(r.exitCode)].filter(Boolean).join(' · ') : '';
  const count = (key) => r?.[key] ? `<span class="fact ${['permanent', 'locked', 'failed', 'unknown', 'conflicts', 'lost', 'restoreFailed', 'restoring'].includes(key) ? 'warn-fact' : ''}" data-fact="${key}">${S.recoveryFacts[key]} <b>${r[key].toLocaleString('ru-RU')}</b></span>` : '';
  const facts = Object.keys(S.recoveryFacts).map(count).join('');
  const inspect = r?.next === 'checkProgram' && !inBatch() ? `<button class="btn secondary" data-act="history-program" ${dis()}>${S.checkProgram}</button>` : '';
  const button = nRest ? `<button class="btn secondary" data-act="restore-check" ${dis()} ${state.checking ? 'disabled' : ''}>${nSelected ? S.checkSelected : S.checkRestore}</button>` : '';
  if (!r && !nRest) return '';
  return `<section class="card recovery-summary">
    ${native || r?.restart ? `<div class="vendor">${esc([native, r?.restart && r.native !== 'restart' && S.recoveryRestart].filter(Boolean).join(' · '))}</div>` : ''}
    ${facts ? `<div class="recovery-facts">${facts}</div>` : ''}
    <div class="recovery-step"><span class="grow">${esc([r?.partial && r.permanent && S.partialReason, stepNote(r)].filter(Boolean).join(' '))}</span>${inspect}${button}</div>
    <div class="muted">${esc(policy.join(' · '))}${showDate}${due?.days ? `<br>${S.historyWarning}` : ''}</div>
    ${state.checking ? `<div role="status">${S.checkProgress}</div>` : ''}
  </section>`;
}
views.result = () => {
  const op = state.op, r = op.recovery;
  const historyBack = fromHistory(op), backAction = historyBack ? 'history-back' : 'home';
  const verify = op.verify;
  const vLines = verify
    ? [verify.appStillListed ? S.verifyListed : S.verifyGone, verify.reappeared.length ? S.verifyReappeared(verify.reappeared.length) : S.verifyClean].slice(op.forced ? 1 : 0) : [];
  const forcedStrip = op.forced ? strip('info', op.native ? S.forceResultRan(op.launch.exe) : S.forceResultSkipped) : '';
  // leftovers only, the program's folder still there: the folder is not offered, so the way on is the forced removal (the entry is gone now, so rule 4 no longer fires)
  const folderStrip = op.native?.uninstallerMissing && op.plan?.installDirStatus?.reason === 'LEFTOVERS_FOLDER_PRESENT' ? strip('warn', S.leftoversFolder(op.plan.installDir || op.app.installLocation || ''), forceOpBtn(op)) : '';
  const verCard = vLines.length ? `<div class="card"><h3 style="margin-bottom:8px">${S.verification}</h3>${vLines.map((l) => `<div class="muted">${esc(l)}</div>`).join('')}</div>` : '';
  const denied = op.items.some((i) => i.status === 'accessDenied' && i.target.type === 'path' && !lockFound(i)) && !state.info.elevated && !op.protected
    ? strip('warn', S.deniedStrip, forceOpBtn(op)) : '';
  const sysRestored = op.items.some((i) => isSystem(i.target) && i.restore === 'restored') ? strip('info', S.systemRestoredNote) : '';
  const restSet = new Set(restorableNow(op).map((i) => i.candidateId));
  const pick = restSet.size >= 2, rsel = rselOf(op), intr = new Set(interrupted(op).map((i) => i.candidateId));
  // `lead` (the screen has checkboxes): a restorable row gets its checkbox, the others a gap of its width, so every card lines up
  const rowOf = (i, lead) => {
    const row = resultCandidate(op, i);
    const status = i.status === 'reverted' && envList(row) ? 'removed' : i.status;
    const p = intr.has(i.candidateId) ? S.restoreInterruptedPill : i.restore ? S.restoreStatus[i.restore] : i.noCopy && i.status === 'removed' ? S.noCopyPill : S.itemStatus[status];
    const name = candName(row);
    const where = candWhere(row);
    const note = pkgWaits(op, i) ? S.pkgReasons.PKG_DATA_WAITS : [
      i.volumeBackup && !op.backupDeleted && i.restore !== 'restored' && (i.status === 'inProgress' ? S.volumePending : S.volumeStored),
      detailText(i.restoreDetail || i.detail),
    ].filter(Boolean).join(' ');
    const box = !lead ? '' : restSet.has(i.candidateId)
      ? `<input type="checkbox" data-act="rtoggle" data-id="${esc(i.candidateId)}" aria-label="${esc(name)}" ${rsel.has(i.candidateId) ? 'checked' : ''}>` : '<span class="chkgap"></span>';
    return `<div class="child">${box}<span class="grow"><div class="t">${esc(name)}</div><div class="s">${esc(where)}</div>${note ? `<div class="s">${esc(note)}${moreBlock(rawOf(note))}</div>` : ''}${lockLines(i).map((t) => `<div class="s">${esc(t)}</div>`).join('')}</span><span class="rowend">${pill(p || ['muted', i.status])}</span></div>`;
  };
  const groups = GROUPS.map((g) => {
    const its = op.items.filter((i) => itemGroup(op, i) === g);
    if (!its.length) return '';
    const ids = its.filter((i) => restSet.has(i.candidateId)).map((i) => i.candidateId);
    const lead = pick, title = esc(S.groups[g][0]), nSel = ids.filter((id) => rsel.has(id)).length;
    const head = !lead ? `<h3 style="margin-bottom:6px">${title}</h3>`
      : `<div class="group-head rhead${ids.length < 2 ? ' nocheck' : ''}">${ids.length < 2 ? '' : `<input type="checkbox" data-act="rtoggle-group" data-group="${g}" ${nSel === ids.length ? 'checked' : ''} ${nSel && nSel < ids.length ? 'data-indet' : ''} aria-label="${title}">`}<h3 class="group-title">${title}</h3></div>`;
    return `<div class="card">${head}${its.map((i) => rowOf(i, lead)).join('')}</div>`;
  }).join('');
  const readOnly = otherStore(op), nRest = restSet.size;
  const nRetry = readOnly || intr.size ? 0 : retryable(op).length;
  const needsRestart = op.native?.rebootRequired && state.info.bootMs <= op.native.endedMs;
  const scanAllowed = !readOnly && !op.backupDeleted && !intr.size && !op.items.some((i) => i.status === 'inProgress')
    && !op.native?.launchError && !needsRestart && !pkgUnsettled(op);
  const canCheckRun = op.status === 'running' && (op.native || op.launch?.launcher || r?.native === 'notApplicable');
  const scanLabel = scanAllowed && (op.status === 'awaitingReview' || canCheckRun || (op.status === 'pendingReboot' && !op.items.length) || op.items.some((i) => i.status === 'changed'));
  // A finished operation can be searched again (docs/restore.md "Rescan"): what the program or Windows left later is found, earlier items stay.
  const rescan = !scanLabel && scanAllowed && ['completed', 'completedWithWarnings', 'partiallyCompleted', 'restored', 'partiallyRestored'].includes(op.status);
  // The apply freed rows that were blocked or dangling-to-be (docs/handlers.md, "Rescan hint"): the rescan leads, "Готово" steps back.
  const hint = rescan && op.verify?.rescanMayFind > 0;
  const item = (act, label, cls = '', off = '') => `<button role="menuitem" class="menuitem ${cls}" data-act="${act}" ${dis()} ${off ? `disabled title="${esc(off)}"` : ''}>${label}</button>`;
  const moreMenu = `<div class="menuwrap"><button class="btn secondary" data-act="res-menu" aria-haspopup="menu" aria-expanded="${state.menu === 'result'}" ${dis()}>${S.menuMore} ${ic('\uE70D')}</button>${state.menu === 'result'
    ? `<div class="menu up" id="resmenu" role="menu" aria-label="${S.menuLabel}" data-rove="button[role=menuitem]">${item('export-report', S.exportReport)}${!readOnly && (restorable(op).length || purgeLeft(op)) ? item('purge-ask', purgeLeft(op) ? S.purgeFinish : S.purgeBackup, 'danger', pkgUnsettled(op) ? S.purgeBlocked : '') : ''}</div>` : ''}</div>`;
  const label = readOnly && nRest ? S.readOnlyBackups : rsel.size ? S.restoreSelLabel(rsel.size, nRest) : S.canRestore(nRest);
  const bar = `<div><div class="lbl">${label}</div></div>
    <div class="acts">${moreMenu}
    ${nRetry ? `<button class="btn secondary" data-act="retry" ${dis()}>${S.retryFailed}</button>` : ''}
    ${!readOnly && rsel.size ? `<button class="btn secondary" data-act="restore-sel" ${dis()} ${state.checking ? 'disabled' : ''}>${S.restoreSel}</button>` : ''}
    ${!readOnly && nRest ? `<button class="btn secondary" data-act="restore" ${dis()} ${state.checking ? 'disabled' : ''}>${S.restoreAll}</button>` : ''}
    ${rescan ? `<button class="btn ${hint ? 'primary' : 'secondary'}" data-act="scan-op" ${dis()}>${S.rescanLeftovers}</button>` : ''}
    ${scanLabel ? `<button class="btn primary" data-act="scan-op" ${dis()}>${S.searchLeftovers}</button>` : `<button class="btn ${hint ? 'secondary' : 'primary'}" data-act="home">${S.done}</button>`}</div>`;
  const intrStrip = intr.size ? strip('warn', S.restoreInterrupted, !readOnly && interrupted(op).some((i) => restSet.has(i.candidateId)) ? `<button class="btn secondary" data-act="restore-resume" ${dis()} ${state.checking ? 'disabled' : ''}>${S.restoreResume}</button>` : '') : '';
  const clean = op.status === 'completed' && op.items.length > 0 && r && !r.restart && !r.interrupted && !r.permanent
    && r.quarantined + r.captured === op.items.length && !r.restored && !r.conflicts && !r.lost && !r.restoreFailed;
  const html = `<div class="col"><button class="link back" data-act="${backAction}">${ic('\uE76B')} ${historyBack ? S.historyBack : S.allPrograms}</button><div class="head">${clean ? `<span class="donemark">${ic('\uE73E')}</span>` : ''}<div><p class="eyebrow">${esc(S.resultEyebrow(op.app.displayName, fmtDate(op.createdMs)))}${op.forced ? ` ${pill(['warn', S.forcedPill])}` : ''}${op.native?.uninstallerMissing ? ` ${pill(['muted', S.noUninstallerOpPill])}` : ''}${pkgBack(op) ? ` ${pill(['accent', S.reinstalledPill])}` : ''}</p>
    <h1 class="display">${esc(S.opStatus[op.status] || op.status)}</h1>
    <p class="subtitle">${esc(!op.backupDeleted && op.items.some((i) => i.restore) ? S.restoredCounts(op.items.filter((i) => i.restore === 'restored').length, op.items.filter(hasBackup).length) : S.objects(op.items.length))}${op.statusDetail ? ` · ${esc(detailText(op.statusDetail))}` : ''}</p></div>
    </div>
    ${recoveryPanel(op, nRest, rsel.size)}${rpStrip(op)}${purgeStrip(op)}${pkgStrips2(op)}${intrStrip}${readOnly ? '' : locksStrip(op)}${restartStrip(op)}${rightsStrips(op, false).join('')}${denied}${sysRestored}${hint ? strip('info', S.rescanMayFind) : ''}${forcedStrip}${folderStrip}${iwAfterOk(op) ? iwBlock(`op:${op.id}`, true) : ''}${verCard}${pick ? `<div id="reslist" data-rove=".rhead input[data-act=rtoggle-group], .child input[data-act=rtoggle]">${groups}</div>` : groups}</div>`;
  return { html, bar };
};

// ---------- popover, modal, toast, banner ----------
// A redraw replaces nodes, so what the user sees must not depend on them: markup that did not change is not rewritten (keeps focus, scroll,
// text selection and a running animation); returns whether it was.
const setHtml = (el, html) => { if (el._html === html) return false; el.innerHTML = html; el._html = html; return true; };

// ---- backups in the settings popover (docs/backups.md "Settings file") ----
// `state.bk` is what `backup_settings` answered: {own, other}, each {protected, stored, corrupt, effective, seenMs}. The markup is built only from it
// (never from the draft), so ticking and the arrow keys never rewrite the popover; the draft lives in the DOM and in `state.bkDraft`, and the texts that
// change meanwhile (`#bktotal`, `#bkmsg`) are written into fixed slots. A mirror of the core's `settings::rank`, `safer`, `less_safe` and `effective`.
const BK_DAYS = [30, 90, 180, 365], BK_DEFAULT = { autoDelete: true, days: 90 }, BK_OFF = { autoDelete: false, days: 90 }, DAY_MS = 86400000;
const bkRank = (b) => (b.autoDelete ? b.days : Infinity);
const bkLess = (cur, want) => bkRank(want) < bkRank(cur);
const bkSafer = (a, b) => (bkRank(b) > bkRank(a) ? b : a);
const bkValue = (s) => s.stored ?? (s.corrupt ? BK_OFF : BK_DEFAULT); // what a store's file stands for: missing is the default, unreadable is off
const bkOpinion = (s) => (s ? s.stored ?? (s.corrupt ? BK_OFF : null) : null); // what it says to the other store: a missing file has no opinion
const bkEff = (own, other) => (other ? bkSafer(own, other) : own);
const bkBase = () => (state.bk ? bkValue(state.bk.own) : BK_DEFAULT);
const bkCurrent = () => state.bkDraft || { autoDelete: bkBase().autoDelete, days: bkBase().days };
// Which stores a save writes: this window's own, and the protected one while the helper is on.
const bkTargets = (bk) => (bk.other?.protected && !state.info.elevated && helperOn() ? ['own', 'other'] : ['own']);
// The "other store keeps it longer" strip needs the other file to exist; the unreadable-file strips name the store and the way out.
function bkStrips() {
  const bk = state.bk, own = bk.own, other = bk.other, el = state.info.elevated;
  const out = [];
  if (own.corrupt) out.push(strip('danger', S.bkOwnBad, '', S.bkWhy[own.corrupt] || own.corrupt));
  if (other?.corrupt) out.push(strip('danger', el ? S.bkOtherBadElevated : S.bkOtherBadNormal, '', S.bkWhy[other.corrupt] || other.corrupt));
  const op = bkOpinion(other);
  if (op && !own.corrupt && !other.corrupt && bkRank(own.effective) !== bkRank(bkValue(own))) {
    const text = el ? S.bkKeepsElevated(S.bkValue(op), S.bkValue(own.effective)) : S.bkKeepsNormal(S.bkValue(op), S.bkValue(own.effective));
    const act = el ? '' : helperOn() ? `<button class="btn secondary" id="bksync" data-act="bk-sync">${S.bkSync}</button>` : `<span class="muted">${S.bkNeedRights}</span>`;
    out.push(strip('warn', text, act));
  }
  return out.join('');
}
function bkMarkup() {
  const bk = state.bk;
  if (!bk) return '';
  const b = bkBase();
  const days = [...new Set([...BK_DAYS, b.days])].sort((x, y) => x - y);
  const radios = days.map((d) => `<label class="segopt"><input class="sr" type="radio" id="bkd${d}" name="bkdays" value="${d}" ${b.days === d ? 'checked' : ''} ${b.autoDelete ? '' : 'disabled'}><span>${esc(S.bkDays(d))}</span></label>`).join('');
  return `<fieldset class="themeset bkset"><legend>${S.bkTitle}</legend>
    <div class="bkrow"><span id="bktotal" role="status"></span><button class="btn secondary" id="bkhist" data-act="bk-history">${S.bkHistory}</button></div>
    <label class="check"><input type="checkbox" id="bkauto" ${b.autoDelete ? 'checked' : ''}> ${S.bkAuto}</label>
    <div class="muted" id="bkdays-l">${S.bkDaysLabel}</div><div class="seg" role="radiogroup" aria-labelledby="bkdays-l">${radios}</div>
    <p class="muted">${S.bkNote}</p>${bkStrips()}
    <div class="bkrow"><button class="btn secondary" id="bksave" data-act="bk-save" ${bk.own.corrupt ? '' : 'disabled'}>${S.bkSave}</button><span id="bkmsg" role="status"></span></div></fieldset>`;
}
// The draft changes only the DOM: Save is enabled when it differs from what is stored, the days are off while automatic deletion is.
function bkSyncDom() {
  const save = $('#bksave');
  if (!save || !state.bk) return;
  const d = bkCurrent(), b = bkBase();
  save.disabled = !(state.bk.own.corrupt || d.autoDelete !== b.autoDelete || (d.autoDelete && d.days !== b.days));
  document.querySelectorAll('#popover input[name=bkdays]').forEach((r) => { r.disabled = !d.autoDelete; });
}
function bkTotalText() {
  if (!state.history) return S.bkTotalLoading;
  const rows = state.history.filter((h) => h.type === 'ok' && h.op.hasBackup && !h.op.backupDeleted);
  const bytes = rows.reduce((n, h) => n + (h.op.backupBytes || 0), 0);
  const incomplete = state.history.some((h) => h.type === 'unavailable');
  if (incomplete && !rows.length) return S.historyUnavailable;
  return S.bkTotal(rows.length, bytes ? fmtSize(bytes) : '') + (incomplete ? S.historyIncomplete : '');
}
function fillBkSlots() {
  const t = $('#bktotal'), m = $('#bkmsg');
  if (t) t.textContent = bkTotalText();
  if (m) m.textContent = state.bkMsg || '';
}
// Where focus goes when the control it was on is gone or disabled: the checked radio, else the checkbox, else the first button of the popover.
function bkFocusFallback() {
  ($('#popover input[name=bkdays]:checked:not(:disabled)') || $('#bkauto') || $('#popover button'))?.focus({ preventScroll: true });
}
let bkSeq = 0;
async function bkReload() {
  const request = ++bkSeq;
  try {
    const bk = await invoke('backup_settings');
    if (request === bkSeq && JSON.stringify(bk) !== JSON.stringify(state.bk)) set({ bk });
  } catch { if (request === bkSeq && inHistory()) set({ bk: null }); }
}
function bkOpened() {
  state.bkMsg = '';
  bkReload();
  // The settings total can join the active history read. An explicit refresh always starts a new one.
  if (!state.history && !historyPending) loadHistory();
}
// What a save would change at the next start, by the history rows: the rows of both stores that become due and were not (the same safer-of-two rule).
function bkImpact(ask) {
  const bk = state.bk;
  if (!state.history || state.history.some((h) => h.type === 'unavailable')) return null;
  const has = (t) => ask.targets.includes(t);
  const ownFile = bkValue(bk.own), othFile = bk.other ? bkValue(bk.other) : null;
  const ownAfter = has('own') ? ask.want : ownFile, othAfter = has('other') ? ask.want : othFile;
  const ownOpAfter = has('own') ? ask.want : bkOpinion(bk.own), othOpAfter = has('other') ? ask.want : bkOpinion(bk.other);
  const eff = {
    before: { own: bkEff(ownFile, bkOpinion(bk.other)), other: othFile && bkEff(othFile, bkOpinion(bk.own)) },
    after: { own: bkEff(ownAfter, othOpAfter), other: othAfter && bkEff(othAfter, ownOpAfter) },
  };
  const due = (e, op) => !!e && e.autoDelete && Date.now() > op.retentionFromMs + e.days * DAY_MS;
  const rows = state.history.filter((h) => h.type === 'ok' && h.op.hasBackup && !h.op.backupDeleted && h.op.retentionFromMs != null).map((h) => h.op);
  const newly = rows.filter((op) => { const s = !!op.protected === !!state.info.protected ? 'own' : 'other'; return due(eff.after[s], op) && !due(eff.before[s], op); });
  const changed = ['own', 'other'].some((s) => eff.before[s] && bkRank(eff.before[s]) !== bkRank(eff.after[s]));
  return { n: newly.length, bytes: newly.reduce((n, op) => n + (op.backupBytes || 0), 0), changed };
}
function bkAskOrRun(want, targets) {
  const bk = state.bk;
  if (!targets.some((t) => bkLess(bkValue(bk[t]), want))) return bkRun(want, targets, false);
  state.bkAsk = { want, targets };
  set({ modal: 'bk-confirm' });
}
// Own store first, then the protected one through the helper; the view is reloaded after every outcome so the UI never guesses what was written.
async function bkRun(want, targets, confirmed) {
  if (state.bkBusy) return;
  state.bkBusy = true;
  const view = state.bk;
  const call = (store) => invoke('backup_settings_set', { store, seenMs: view[store].seenMs, autoDelete: want.autoDelete, days: want.days, confirmed });
  let msg, bad = false;
  try {
    if (targets.includes('own')) await call('own');
    let otherErr = null;
    if (targets.includes('other')) await call('other').catch((e) => { otherErr = e; });
    msg = otherErr ? S.bkSavedOwnOnly(errText(otherErr)) : S.bkSaved;
  } catch (e) {
    bad = true;
    msg = String(e) === 'the settings changed since they were shown; look at them again' ? S.bkChanged : errText(e);
  }
  state.bkBusy = false;
  state.bkMsg = msg;
  await bkReload();
  fillBkSlots();
  announce(msg, bad);
}

// ---- the Explorer menu switch in the settings popover (docs/explorer-menu.md) ----
// The markup is built only from `state.info.menu` (what the core answered last); the box is set from it again after every answer, so a refused change never leaves it ticked.
function menuMarkup() {
  const m = state.info.menu;
  if (!m) return '';
  const why = m.why === 'otherUser' ? S.menuOtherUser : m.why === 'debug' ? S.menuDebug : m.why === 'portable' ? S.menuPortable : '';
  const controls = m.can ? `<button class="btn secondary" id="menufix" data-act="menu-fix">${S.menuFix}</button>
    <button class="btn secondary" id="menuoff" data-act="menu-off">${S.menuOff}</button>` : '';
  const warn = m.state === 'other' ? strip('warn', S.menuOther, controls) : '';
  return `<fieldset class="themeset bkset"><legend>${S.menuTitle}</legend>
    <label class="check"><input type="checkbox" id="menuon" ${m.state === 'on' ? 'checked' : ''} ${m.can ? '' : 'disabled'}> ${S.menuOn}</label>
    <p class="muted">${S.menuNote}</p>${why ? `<p class="muted">${why}</p>` : ''}${warn}${state.menuError ? strip('danger', state.menuError) : ''}</fieldset>`;
}
async function menuSet(on) {
  if (state.menuBusy) return;
  state.menuBusy = true;
  let err = '';
  try { state.info.menu = await invoke('explorer_menu_set', { on }); }
  catch (e) {
    err = errText(e);
    try { state.info.menu = await invoke('explorer_menu'); } catch { /* the state shown stays */ }
  }
  state.menuBusy = false;
  state.menuError = err;
  render();
  const box = $('#menuon');
  if (box) box.checked = state.info.menu.state === 'on';
  announce(err || (state.info.menu.state === 'on' ? S.menuIsOn : S.menuIsOff), !!err);
}

// winget's data at start (docs/package-managers.md): off unless ticked; the user store's settings file keeps it.
function wingetMarkup() {
  return `<fieldset class="themeset bkset"><legend>winget</legend>
    <label class="check"><input type="checkbox" id="wingetauto" ${state.wingetAuto ? 'checked' : ''}> ${S.wingetAuto}</label>
    <p class="muted">${S.wingetAutoNote}</p>
    <button class="btn secondary" data-act="winget-load" ${state.wingetBusy ? 'disabled' : ''}>${S.wingetCheck}</button></fieldset>`;
}
async function wingetAutoSet(on) {
  try { await invoke('winget_auto_set', { on }); state.wingetAuto = on; if (on && !state.winget) loadWinget(); } catch (e) { fail(e); }
  render();
}

let popoverShown = false;
const popoverOpener = (kind) => $(kind === 'look' ? '[data-act="look"]' : '[data-act="settings"]');
// The appearance panel (title bar, spec "Appearance"): three labelled window thumbnails, and the transparency slider only in Прозрачная.
function lookHtml() {
  const t = themePreference.get(), pct = glassPct();
  const thumb = (v, label) => `<label class="thumb t-${v}"><input type="radio" id="th-${v}" name="theme" value="${v}" ${t === v ? 'checked' : ''}>
    <span class="pic"><span class="ts"></span><span class="tw"><i class="sel"></i><i></i><i></i><i class="pn"></i></span><span class="tk ic" aria-hidden="true">\uE73E</span></span><span class="lbl">${label}</span></label>`;
  return `<div class="card" role="dialog" aria-labelledby="lt"><div class="lookhead"><h3 id="lt">${S.look}</h3><button class="iconbtn" data-act="look-close" aria-label="${S.lookClose}" title="${S.lookClose}">${ic('\uE711')}</button></div>
    <fieldset class="thumbs"><legend class="sr">${S.look}</legend>${thumb('light', S.themeLight)}${thumb('dark', S.themeDark)}${thumb('glass', S.themeGlass)}</fieldset>
    ${t === 'glass' ? `<div class="alpharow"><label class="lbl" for="glassr"><span>${S.glassAlpha}</span><span id="glassv" class="num">${S.glassPct(pct)}</span></label>
      <input id="glassr" type="range" min="10" max="65" step="5" value="${pct}" aria-valuetext="${S.glassPct(pct)}"></div>` : ''}</div>`;
}
function renderPopover() {
  const p = $('#popover');
  const hadFocus = p.contains(document.activeElement);
  const kind = state.popover === 'look' ? 'look' : state.popover ? 'settings' : null;
  if (popoverShown === 'settings' && kind !== 'settings') {
    if (pendingUpdate?.source === 'settings') cancelUpdate(pendingUpdate.read);
    state.updateMessage = '';
  }
  const lookBtn = $('[data-act="look"]');
  if (lookBtn) lookBtn.setAttribute('aria-expanded', String(kind === 'look'));
  if (!kind) {
    p.hidden = true;
    if (popoverShown && hadFocus) popoverOpener(popoverShown)?.focus();
    popoverShown = false;
    return;
  }
  if (popoverShown && popoverShown !== kind) { popoverShown = false; p._html = null; } // another panel: it takes the focus like a new one
  p.hidden = false;
  p.className = `at-${kind}`;
  const fk = hadFocus ? focusKey(document.activeElement) : null;
  const onHelper = hadFocus && kind === 'settings' && document.activeElement.closest('#helper-control');
  const onMenuAction = hadFocus && kind === 'settings' && document.activeElement.matches('#menufix, #menuoff');
  let html;
  if (kind === 'look') html = lookHtml();
  else {
    const i = state.info;
    const themeName = { light: S.themeLight, dark: S.themeDark, glass: S.themeGlass }[themePreference.get()];
    const keys = `<details class="more" id="keysd" ${state.keysOpen ? 'open' : ''}><summary>${S.keysTitle}</summary><div class="keylist">${S.keys.map(([k, t]) => `<div class="keyrow"><span class="keys">${esc(k)}</span><span class="muted">${esc(t)}</span></div>`).join('')}</div></details>`;
    html = `<div class="card" role="dialog" aria-labelledby="pt"><h3 id="pt" style="margin-bottom:12px">${S.settings}</h3><dl class="kv">
    <dt>${S.version}</dt><dd><span>${esc(i.version)}</span></dd>
    ${helperRow()}
    ${i.sandbox ? `<dt>${S.sandboxPath}</dt><dd><span class="mono">${pathWbr(i.dataDir)}</span></dd>` : ''}
    ${i.protectedDir ? `<dt>${S.protectedFolder}</dt><dd><span class="mono">${pathWbr(i.protectedDir)}</span></dd>` : ''}
    <dt>${S.dataFolder}</dt><dd><span class="mono">${pathWbr(i.dataDir)}</span><button class="btn secondary" data-act="folder" data-path="${esc(i.dataDir)}">${S.openFolder}</button></dd>
    <dt>${S.appearanceRow}</dt><dd><span>${esc(themeName)}</span><button class="btn secondary" data-act="look-from-settings">${S.appearanceOpen}</button></dd></dl>
    ${i.portable ? `<p class="muted" id="portablenote">${esc(S.portableNote(i.portable))}</p>` : ''}
    ${bkMarkup()}${menuMarkup()}${wingetMarkup()}${keys}
    ${i.portable || state.updateLocked ? `<p class="muted" id="updatesoff" style="margin-top:14px">${i.portable ? S.updatesOff : state.updateLocked}</p>`
      : `<div style="margin-top:14px"><button class="btn secondary" data-act="check-update" ${dis()}>${S.checkUpdates}</button></div>
    <div class="muted" id="upmsg" role="status" style="margin-top:8px"></div>`}</div>`;
  }
  const rewritten = setHtml(p, html);
  if (rewritten && kind === 'settings') state.bkDraft = null; // the markup is the stored state again
  if (!popoverShown) { popoverShown = kind; p.tabIndex = -1; (p.querySelector('input:checked:not(:disabled), button:not(:disabled), input:not(:disabled)') || p).focus(); } // a running step disables some controls: the first usable one takes the focus
  else if (rewritten && onHelper) {
    // The rights button disappears while starting and changes its action when the helper answers.
    (p.querySelector('#helper-control button:not(:disabled)') || p.querySelector('#helper-control'))?.focus({ preventScroll: true });
  }
  else if (rewritten && hadFocus && !refocus(fk)) {
    const menuBox = onMenuAction && p.querySelector('#menuon:enabled');
    if (menuBox) menuBox.focus();
    else if (kind === 'settings') bkFocusFallback();
    else (p.querySelector('input:checked') || p).focus();
  }
  if (kind === 'settings') {
    fillBkSlots();
    const status = $('#upmsg');
    if (status && status.textContent !== state.updateMessage) status.textContent = state.updateMessage;
  }
}

// ---- installed together (3k, docs/installed-with.md): programs the same traced installer run created ----
// `state.iw` is {key, seq, data, ticked}: `key` names the program or operation the answer is for, `seq` drops a stale answer, `ticked` starts empty on
// every open and is never preselected. A failed read shows no block (it is a hint; the removal does not depend on it).
let iwSeq = 0;
function iwLoad(key, cmd, args) {
  const seq = ++iwSeq;
  state.iw = { key, seq, data: null, ticked: [] };
  invoke(cmd, args).then((data) => { if (state.iw?.seq === seq) set({ iw: { ...state.iw, data } }); }).catch(() => {});
}
const iwKeyApp = () => `app:${state.appId}`;
const iwN = () => (state.iw?.key === iwKeyApp() ? state.iw.ticked.length : 0);
// The result block: only for an operation outside a batch whose restore is not interrupted, and not for a forced, package, startup or browser one.
const iwAfterOk = (op) => !!op && !inBatch() && !interrupted(op).length && !op.forced && !op.startup && !op.browser && !isPkgOp(op);
function iwAfterEnsure() {
  const op = state.op;
  if (iwAfterOk(op) && state.iw?.key !== `op:${op.id}`) iwLoad(`op:${op.id}`, 'installed_with_after', { opId: op.id });
}
// shortcut: the block is shown only in the single confirmation and on the result outside a batch (not on the outcome, the card, the batch confirmation or a
// batch result), upgrade: a hand-off from a batch summary needs its own design (it would replace the summary).
function iwBlock(key, after) {
  const w = state.iw, mates = w?.key === key ? w.data?.mates : null;
  if (!mates?.length) return '';
  const on = new Set(w.ticked), n = on.size, ex = w.data.excluded || {};
  const rows = mates.map((m, i) => `<label class="check sdelrow"><input type="checkbox" data-act="iw-tick" data-id="${esc(m.appId)}" aria-describedby="iwd${i}" ${on.has(m.appId) ? 'checked' : ''}> <span><span class="name">${esc(m.name)}</span> <span class="muted">${esc([m.publisher, m.version].filter(Boolean).join(' · '))}</span><div class="muted sline" id="iwd${i}">${esc(S.iwSame(fmtDate(m.createdMs)))}</div></span></label>`).join('');
  const runs = [...new Map(mates.map((m) => [m.traceId, m])).values()].map((m) => `<div class="muted sline">${esc(S.iwWhyInstaller(m.installer, fmtDate(m.createdMs)))}</div>`).join('');
  const left = ex.components + ex.microsoft + ex.samePublisher + ex.other;
  return `<fieldset class="iwset"><legend>${S.iwTitle}</legend><div class="muted">${S.iwNote}</div><div class="sdellist">${rows}</div>
    <details class="more"><summary>${S.iwWhy}</summary>${runs}${left ? `<div class="muted">${esc(S.iwExcluded(ex.components, ex.microsoft, ex.samePublisher, ex.other))}</div>` : ''}</details>
    ${after ? `<div class="acts"><button class="btn primary" data-act="iw-after-go" ${n && !state.busy ? '' : 'disabled'}>${S.iwAfterGo(n)}</button></div>` : n ? `<div class="muted">${S.iwGoNote}</div>` : ''}</fieldset>`;
}

// One dialog shape for every confirmation. `go` is the confirming button; the cancel button gets the focus (nothing is done by Enter alone).
const dialogHtml = ({ title, body, go, goAct, goLabel, goOff = false, goId = '', danger = false, alt = '' }) => `<div class="overlay" data-act="modal-cancel-overlay"><div class="dialog" role="dialog" aria-modal="true" aria-labelledby="mt">
  <h2 id="mt">${title}</h2>${body}
  <div class="acts"><button class="btn secondary" id="mcancel" data-act="modal-cancel">${goAct ? S.cancel : S.close}</button>${alt}
  ${goAct ? `<button class="btn ${danger ? 'danger' : 'primary'}" ${goId ? `id="${goId}"` : ''} data-act="${goAct}" ${goOff ? 'disabled' : ''}>${goLabel}</button>` : ''}</div></div></div>`;

function modalHtml() {
  if (state.modal === 'update-offer') return updateOfferHtml(updateView(), { S, esc });
  if (state.modal === 'views') return programViews.modal();
  if (state.modal === 'snapshots-remove') return snapshotsTool.modal();
  if (state.modal === 'bk-confirm') {
    const a = state.bkAsk, im = bkImpact(a);
    const turningOn = a.want.autoDelete && a.targets.some((t) => !bkValue(state.bk[t]).autoDelete);
    const text = !im ? [state.history && S.bkIncomplete, S.bkConfirmUnknown].filter(Boolean).join(' ') : im.n ? S.bkConfirmDue(im.n, im.bytes ? fmtSize(im.bytes) : '') : im.changed ? S.bkConfirmNone : S.bkConfirmNoChange;
    return dialogHtml({ title: esc(S.bkConfirmTitle(turningOn)), body: `<div class="muted">${esc(text)}</div>`, goAct: 'bk-confirm-go', goLabel: S.bkConfirmGo, danger: true });
  }
  if (state.modal === 'startup-history') return startupHistory.confirm();
  if (state.modal === 'browser-sources') return browserReport(state.breport);
  if (state.modal === 'startup-svc') {
    const e = sEntry(state.sask.id), [t, d] = S.startupSvcConfirm(e?.name || '');
    return dialogHtml({ title: esc(t), body: `<div class="muted">${esc(d)}</div>`, goAct: 'startup-svc-go', goLabel: S.startupSvcOk });
  }
  if (state.modal === 'startup-del') {
    const rows = sDeletable(), n = rows.filter((e) => state.sdel.has(e.id)).length;
    const row = (e) => `<label class="check sdelrow"><input type="checkbox" data-act="sdel-tick" data-id="${esc(e.id)}" ${state.sdel.has(e.id) ? 'checked' : ''}> <span><span class="name">${esc(e.name)}</span> <span class="muted">${esc(S.startupFlow[e.kind] || '')}</span><div class="muted sline">${esc(e.command)}</div></span></label>`;
    return dialogHtml({ title: esc(S.startupDelTitle), body: `<div class="muted">${S.startupDelText}</div><div class="sdellist">${rows.map(row).join('')}</div>`, goAct: 'startup-del-go', goLabel: `${S.startupDelOk} (${n})`, goOff: !n, danger: true });
  }
  if (state.modal === 'shared-export') {
    const x = state.shx, n = x.rows.filter((r) => x.ticked.has(r.id)).length;
    const row = (r) => `<label class="check sdelrow"><input type="checkbox" data-act="shx-tick" data-id="${esc(r.id)}" ${x.ticked.has(r.id) ? 'checked' : ''}> <span><span class="mono">${pathWbr(r.path)}</span> <span class="muted">${esc(S.sharedKind[r.kind] || r.kind)}${r.mark ? ' · ' + esc(S.sharedExportMark[r.mark] || '') : ''}</span></span></label>`;
    return dialogHtml({ title: esc(S.sharedExportTitle), body: `<div class="muted">${esc(S.sharedExportText)}</div>${x.leftOut ? `<div class="muted" style="margin-top:8px">${esc(S.sharedExportLeft(x.leftOut))}</div>` : ''}${x.rows.length ? `<div class="sdellist">${x.rows.map(row).join('')}</div>` : `<div class="muted" style="margin-top:8px">${esc(S.sharedExportEmpty)}</div>`}`, goAct: 'shared-export-go', goLabel: S.sharedExportGo(n), goOff: !n });
  }
  if (state.modal === 'browser-del') {
    const rows = bDeletable(), n = rows.filter((e) => state.bdel.has(e.id)).length, mixed = bMixed();
    const row = (e) => `<label class="check sdelrow"><input type="checkbox" data-act="bdel-tick" data-id="${esc(e.id)}" ${state.bdel.has(e.id) ? 'checked' : ''}> <span><span class="name">${esc(e.name)}</span> <span class="muted">${esc(S.browserKinds[e.kind] || '')}</span><div class="muted sline">${esc(e.place)}</div></span></label>`;
    return dialogHtml({ title: esc(S.browserDelTitle), body: `<div class="muted">${S.browserDelText}</div><div class="muted" style="margin-top:8px">${S.browserDelWarn}</div>${mixed ? `<div class="strip warn" role="alert" style="margin-top:8px">${S.browserMixed}</div>` : ''}<div class="sdellist">${rows.map(row).join('')}</div>`, goAct: 'browser-del-go', goLabel: `${S.browserDelOk} (${n})`, goId: 'mgo', goOff: !n || mixed, danger: true });
  }
  if (state.modal === 'risky') {
    const sel = selectedCands(), nc = sel.filter((c) => c.noCopy), bl = sel.filter(isBlocked);
    const data = nc.filter((c) => c.evidence.some((e) => e.code === 'userDataLikely')).length;
    const why = (c) => `${candName(c)} — ${[...new Set(c.blocks.map((b) => blockLabel(c, b)))].join('; ') || S.pillBlocked}`;
    const grouped = [...nc, ...bl].some((c) => c.together);
    const body = `${grouped ? `<p>${S.reviewRiskParts}</p>` : ''}${nc.length ? `<p>${esc(S.riskyNoCopy(nc.length, sizeText(reviewSize(nc))))}${data ? `<br>${esc(S.riskyData(data))}` : ''}</p>` : ''}
      ${bl.length ? `<p>${esc(S.riskyBlocked(bl.length))}</p><div class="cmd" id="riskylist">${bl.slice(0, 10).map((c) => esc(visRaw(why(c)))).join('<br>')}${bl.length > 10 ? `<br>${esc(S.riskyMore(bl.length - 10))}` : ''}</div>` : ''}`;
    return dialogHtml({ title: esc(S.riskyTitle), body, goAct: 'modal-risky-go', goLabel: S.riskyGo, danger: true });
  }
  if (state.modal === 'system') {
    const n = selectedCands().filter((c) => isSystem(c.target)).length;
    return dialogHtml({ title: esc(S.confirmSystemTitle(n)), body: `<div class="muted">${S.confirmSystemNote}</div>`, goAct: 'modal-system-go', goLabel: S.proceedSystem });
  }
  if (state.modal === 'revert') {
    const n = selectedCands().filter(isRevert).length;
    return dialogHtml({ title: esc(S.confirmRevertTitle(n)), body: `<div class="muted">${S.confirmRevertNote}</div>`, goAct: 'modal-revert-go', goLabel: S.proceedRevert });
  }
  if (state.modal === 'close') {
    const hs = state.closeList || [];
    return dialogHtml({
      title: esc(S.confirmCloseTitle(hs.length)),
      body: `<div class="cmd">${hs.map((h) => esc(`${holderName(h)}${h.image && h.image !== holderName(h) ? ` — ${h.image}` : ''}, PID ${h.pid}`)).join('<br>')}</div><div class="muted">${S.confirmCloseNote}</div>`,
      goAct: 'modal-close-go', goLabel: S.closeGo,
    });
  }
  if (state.modal === 'restore-check') {
    const { rows, ready, ids, uses, op } = state.rlinks;
    const records = new Map(op.items.map((i) => [i.candidateId, resultCandidate(op, i)]));
    const requested = new Set(ids);
    const group = (kind) => {
      const groupRows = rows.filter((r) => r.state === kind);
      if (!groupRows.length) return '';
      return `<section class="check-group" data-check="${kind}">
        <h3>${esc(S.checkStates[kind])} · ${groupRows.length}</h3>
        ${groupRows.map((r) => {
          const rec = records.get(r.id);
          const note = [!requested.has(r.id) && S.checkRequired, S.checkReasons[r.reason] || S.checkReasons.unverified].filter(Boolean).join(' · ');
          return `<div class="check-record"><b>${esc(candName(rec))}</b><div class="muted">${esc(candWhere(rec))}</div><div>${esc(note)}</div></div>`;
        }).join('')}</section>`;
    };
    const optional = uses.length ? `<section class="check-group"><h3>${S.checkOptional}</h3><div class="muted">${S.restoreUsesText}</div>
      ${uses.map((l) => `<div class="check-record">${esc(candName(records.get(l.from)))} — ${esc(candWhere(records.get(l.to)))}</div>`).join('')}</section>` : '';
    const body = `<div class="muted">${S.checkOnly}</div>${ready.length ? '' : `<p>${S.checkNone}</p>`}
      <div class="check-list" tabindex="0" role="region" aria-label="${S.checkTitle}">${['conflict', 'unavailable', 'unknown', 'ready'].map(group).join('')}${optional}</div>`;
    return dialogHtml({
      title: S.checkTitle, body, goAct: ready.length ? 'restore-checked' : 'restore-recheck',
      goLabel: ready.length ? S.checkReturn(ready.length) : S.checkAgain,
      alt: ready.length ? `<button class="btn secondary" data-act="restore-recheck">${S.checkAgain}</button>` : '',
    });
  }
  if (state.modal === 'restore-links') {
    const { ids, needs, uses } = state.rlinks, op = state.op;
    const rec = (id) => op.items.find((i) => i.candidateId === id);
    const nameOf = (id) => { const i = rec(id); return i ? candName(resultCandidate(state.op, i)) : id; };
    const whereOf = (id) => { const i = rec(id); return i ? candWhere(resultCandidate(state.op, i)) : id; };
    const needIds = [...new Set(needs.map((l) => l.to))];
    const list = (rows) => `<div class="cmd">${rows.map(esc).join('<br>')}</div>`;
    const body = `${needIds.length ? `<div class="muted">${S.restoreNeedsText}</div>${list(needIds.map((id) => `${nameOf(id)} — ${whereOf(id)}`))}` : ''}
      ${uses.length ? `<div class="muted">${S.restoreUsesText}</div>${list(uses.map((l) => `${nameOf(l.from)} — ${whereOf(l.to)}`))}` : ''}`;
    const nWith = new Set([...ids, ...needIds, ...uses.map((l) => l.to)]).size, nOnly = new Set([...ids, ...needIds]).size;
    return dialogHtml({
      title: esc(S.restoreLinksTitle), body, goAct: 'rlinks-all', goLabel: S.restoreWithLinks(nWith), goId: 'mgo',
      alt: uses.length ? `<button class="btn secondary" data-act="rlinks-only">${S.restoreOnlyChosen(nOnly)}</button>` : '',
    });
  }
  if (state.modal === 'reinstall') {
    const op = state.op, withData = op.items.some((i) => pkgDataItem(op, i) && !i.restore && !op.backupDeleted);
    return dialogHtml({
      title: esc(S.reinstallTitle(op.app.displayName)), body: `<div class="muted">${S.reinstallNote}</div>`,
      goAct: withData ? 'pkg-reinstall-data' : 'pkg-reinstall-only', goLabel: withData ? S.reinstallWithData : S.reinstallOnly, goId: 'mgo',
      alt: withData ? `<button class="btn secondary" data-act="pkg-reinstall-only">${S.reinstallOnly}</button>` : '',
    });
  }
  if (state.modal === 'purge') {
    const op = state.op, extra = [op.items.some((i) => i.restore === 'restored') ? `<div class="muted" style="margin-top:8px">${S.purgeKeepsRestored}</div>` : '', interrupted(op).length ? strip('warn', S.purgeInterrupted) : ''].join('');
    return dialogHtml({ title: esc(S.purgeTitle), body: `<div class="muted">${esc(S.purgeNote(state.op.backupBytes ? fmtSize(state.op.backupBytes) : ''))}</div>${extra}`, goAct: 'modal-purge-go', goLabel: S.purgeGo, danger: true });
  }
  if (state.modal === 'pointfail') {
    const f = state.pointFail;
    return dialogHtml({
      title: esc(S.rpFailTitle), body: `<div class="muted">${esc(f.error || rpText(f.point))}</div><div class="muted" style="margin-top:8px">${S.rpFailNote}</div>`,
      goAct: 'point-go', goLabel: f.batch ? S.rpGoWithoutBatch : S.rpGoWithout, goId: 'mgo',
    });
  }
  if (state.modal === 'upgrade') {
    const u = state.upg;
    return dialogHtml({ title: esc(S.upgradeTitle(u.name)), body: `<div class="muted">${esc(S.upgradeFromTo(u.from, u.to))}</div><div class="muted" style="margin-top:8px">${S.upgradeWill}</div><div class="cmd">${esc(u.cmd)}</div><div class="muted">${S.upgradeNote}</div>`, goAct: 'upgrade-go', goLabel: S.upgradeBtn, goId: 'mgo' });
  }
  if (state.modal === 'provision') return provDialog();
  if (state.modal === 'prov-undo') {
    const op = state.op;
    return dialogHtml({ title: esc(S.provUndoTitle(op.app.displayName)), body: `<div class="muted">${S.provUndoNote}</div><div class="muted" style="margin-top:8px">${S.provUndoLine}</div>`, goAct: 'prov-undo-go', goLabel: S.provUndoGo, goId: 'mgo' });
  }
  const d = state.details;
  if (d.app.package) return pkgDialog(d);
  if (d.uninstallerGone) {
    return dialogHtml({
      title: esc(S.leftoversTitle(d.app.displayName)),
      body: `<div class="muted">${S.leftoversWill}</div><div class="cmd">${esc(d.uninstallerGone)}</div><div class="muted">${S.leftoversNote}</div>
      ${d.app.hidden ? `<label class="check"><input type="checkbox" data-act="hidden-ok" ${state.hiddenOk ? 'checked' : ''}> ${S.hiddenConfirm}</label>` : ''}`,
      goAct: 'modal-leftovers', goLabel: S.removeLeftovers, goId: 'mrun', goOff: !!d.app.hidden && !state.hiddenOk, danger: true,
    });
  }
  const mgr = mgrRoute(d), iwOn = iwN() > 0;
  // while a program of the same installer is ticked, the next screen is the batch confirmation, which has these choices itself: they are greyed here
  const frozen = (h) => (iwOn ? `<fieldset class="iwoff" disabled>${h}</fieldset>` : h);
  const cmd = d.launch ? (mgr ? d.launch.manager.display : d.launch.quiet && state.quietOn ? quietCmd(d.launch) : [d.launch.exe, d.launch.args].filter(Boolean).join(' ')) : '';
  return dialogHtml({
    title: esc(S.confirmTitle(d.app.displayName)),
    body: `<div class="muted">${mgr ? S.mgrWill : S.willRun}</div><div class="cmd">${esc(cmd)}</div>${mgr ? '' : `<div class="muted">${S.confirmNote}</div>`}
    ${frozen(mgr ? mgrBlock(d) : `${mgrVia(d)}${quietBlock(d)}`)}${dependsOn([d]).length ? strip('warn', S.dependsWarn(d.app.displayName)) : d.app.sharedComponent ? strip('warn', S.componentWarn) : ''}
    ${frozen(`${rpBox('rp-want', state.rpWant)}
    ${d.app.hidden ? `<label class="check"><input type="checkbox" data-act="hidden-ok" ${state.hiddenOk ? 'checked' : ''}> ${S.hiddenConfirm}</label>` : ''}`)}${iwBlock(iwKeyApp(), false)}`,
    goAct: iwOn ? 'iw-go' : 'modal-run', goLabel: iwOn ? S.iwGo(iwN() + 1) : S.run, goId: 'mrun', goOff: iwOn ? false : runOff(d),
  });
}

// The opt-in "without the uninstaller's windows": the box when the program has a quiet command, else the reason it shows its own window. Ticking swaps the
// shown command for the quiet one and looks at the programs running from the folder (`quiet_running`); the core checks again before it starts.
function quietBlock(d) {
  const l = d.launch;
  if (!l) return '';
  if (!l.quiet) return `<div class="muted" style="margin-top:8px">${esc(S.quietNo(quietWhy(l)))}</div>`;
  const on = state.quietOn, run = state.quietRun || [];
  return `<label class="check" style="margin-top:8px"><input type="checkbox" data-act="quiet-on" ${on ? 'checked' : ''}> ${S.quietBox}</label>
    ${on ? strip('warn', S.quietNote) : ''}${on && mayRestart(l) ? strip('warn', S.quietMayRestart) : ''}${on && needsUac(d.app) ? strip('info', S.quietUac) : ''}
    ${on && run.length ? strip('warn', S.quietRunningApps(run.join(', ')), `<button class="btn secondary" data-act="quiet-recheck" ${dis()}>${S.recheck}</button>`) : ''}`;
}
const runOff = (d) => (!!d.app.hidden && !state.hiddenOk) || (!!state.quietOn && !!d.launch?.quiet && !!state.quietRun?.length) || (mgrRoute(d) && (!!state.quietRun?.length || !!d.managerRefused));
// The choice of a program Chocolatey owns: its own uninstaller (the default) or the manager's command without windows.
function mgrVia(d) {
  const alt = altRun(d.launch);
  if (!alt) return '';
  const why = d.managerRefused ? S.errors[d.managerRefused] || d.managerRefused : '';
  const radio = (v, label, off) => `<label class="check"><input type="radio" name="viamgr" data-act="via-set" data-via="${v}" ${(v === 'mgr') === !!state.viaMgr ? 'checked' : ''} ${off ? 'disabled' : ''}> ${label}</label>`;
  return `<div style="margin-top:8px"><div class="muted">${S.mgrViaLabel}</div>${radio('own', S.mgrViaOwn, false)}${radio('mgr', S.mgrViaChoco, !!d.managerRefused)}${why ? `<div class="muted">${esc(why)}</div>` : ''}
    <div class="muted">${S.mgrOwnNote}</div></div>`;
}
// What a manager's command says before it runs: no windows and no stop, a restart may follow (Chocolatey), what Scoop keeps, the programs to close.
function mgrBlock(d) {
  const m = d.launch.manager, run = state.quietRun || [], a = d.app.manager;
  return `${strip('warn', S.mgrQuiet)}${m.kind === 'chocolatey' ? strip('warn', S.quietMayRestart) : ''}${m.kind === 'scoop' ? `<div class="muted">${esc(S.scoopPersist)}</div><div class="muted">${esc(S.scoopReinstall(a?.bucket, m.id))}</div>` : ''}${d.managerRefused ? strip('warn', S.errors[d.managerRefused] || d.managerRefused) : ''}
    ${run.length ? strip('warn', S.quietRunningApps(run.join(', ')), `<button class="btn secondary" data-act="quiet-recheck" ${dis()}>${S.recheck}</button>`) : ''}`;
}
async function quietCheck() {
  const id = state.appId;
  try {
    const names = await invoke('quiet_running', { id });
    if (state.modal === 'uninstall' && state.appId === id && (state.quietOn || mgrRoute())) set({ quietRun: names });
  } catch { /* the run asks again and refuses by itself */ }
}

// The removal of a package: Windows does it (no uninstaller runs), so the dialog names the package and asks about the data. The data folder is kept
// in the backup unless the box is cleared; after a refused keep (PKG_KEEP_FAILED) it cannot be kept and the user must say so.
const pkgGoOff = (d) => (!!d.app.hidden && !state.hiddenOk) || (!!state.keepFailed && !state.keepAck);
function pkgDialog(d) {
  const a = d.app, data = state.pkg?.id === a.id ? state.pkg.data : null;
  // shortcut: dependents are the listed packages whose `dependsOn` names this one (hidden ones are not listed unless shown); whether Windows removes optional packages with their main one is not verified, upgrade: a lab package with an optional one.
  const deps = (state.apps || []).filter((x) => x.package?.dependsOn?.includes(a.package.fullName)).map((x) => x.displayName);
  const cant = state.keepFailed;
  const keep = cant ? `${strip('warn', S.keepDataCant(cant))}<label class="check"><input type="checkbox" data-act="keep-ack" ${state.keepAck ? 'checked' : ''}> ${S.keepDataAck}</label>`
    : data ? `<label class="check"><input type="checkbox" data-act="keep-data" ${state.keepData ? 'checked' : ''}> ${esc(S.keepData(data.size != null ? fmtSize(data.size) : ''))}</label>
      <div id="keepoff" ${state.keepData ? 'hidden' : ''}>${strip('warn', S.keepDataOff)}</div>` : '';
  return dialogHtml({
    title: esc(S.pkgConfirmTitle(a.displayName)),
    body: `<div class="muted">${S.pkgWill}</div><div class="cmd">${esc(a.package.fullName)}</div><div class="muted">${S.pkgThen}</div>
    ${d.pkgNonRemovable ? strip('warn', S.pkgNonRemovable) : ''}${deps.length ? `<div class="muted">${esc(S.pkgDependents(deps.join(', ')))}</div>` : ''}${a.package.provisioned ? `<div class="muted">${S.provStillOnRemove}</div>` : state.pkg?.id === a.id && state.pkg.prov?.inDeprovisioned ? strip('warn', S.provNoMoreOnRemove) : ''}${keep}
    ${a.hidden ? `<label class="check"><input type="checkbox" data-act="hidden-ok" ${state.hiddenOk ? 'checked' : ''}> ${S.hiddenConfirm}</label>` : ''}`,
    goAct: 'modal-run', goLabel: S.pkgRun, goId: 'mrun', goOff: pkgGoOff(d), danger: true,
  });
}

// The dialog "do not install for new users" (docs/provisioned.md): the facts come from the core fresh each time it opens (the helper's, with the names of
// the users). Nothing is sent that the user did not tick: `lossOk` only from its own box, never from a default.
const provNeedsLoss = (f) => !!f.rights && (f.nobody || f.unknown);
const provGoOff = () => {
  const pr = state.prov, f = pr?.facts;
  return !f || !!f.block || !f.provisioned || !f.rights || (provNeedsLoss(f) && !pr.lossOk) || (pr.hidden && !pr.hiddenOk) || state.busy;
};
function provDialog() {
  const pr = state.prov, f = pr.facts;
  const block = f.block ? pkgText(f.block) || detailText(f.block) : '';
  const users = f.users && f.users.length ? S.provInstalledFor(f.users.join(', ')) : '';
  const lines = [S.provNew, S.provKeeps + (users ? ` ${users}` : ''), f.publisherDisplay === 'Microsoft Corporation' ? S.provMs : ''].filter(Boolean);
  const warn = f.warn ? pkgText(f.warn) : '';
  return dialogHtml({
    title: esc(S.provConfirmTitle(f.displayName)),
    body: `<div class="muted">${S.provWill}</div><div class="cmd">${esc(f.fullName)}</div>
    ${lines.map((t) => `<div class="muted">${esc(t)}</div>`).join('')}
    ${strip('warn', S.provLoss)}<div class="muted">${S.provBack}</div>
    ${warn ? strip('warn', warn) : ''}${block ? strip('danger', block) : ''}${!f.provisioned && !block ? strip('info', S.pkgReasons.PROV_NOT_PROVISIONED) : ''}
    ${f.rights ? '' : strip('warn', S.provRights, grantBtn())}
    ${provNeedsLoss(f) ? `${strip('warn', S.provNobody)}<label class="check"><input type="checkbox" data-act="prov-loss-ok" ${pr.lossOk ? 'checked' : ''}> ${S.provLossAck}</label>` : ''}
    ${pr.hidden ? `<label class="check"><input type="checkbox" data-act="prov-hidden-ok" ${pr.hiddenOk ? 'checked' : ''}> ${S.hiddenConfirm}</label>` : ''}`,
    goAct: 'prov-go', goLabel: S.provRun, goId: 'mrun', goOff: provGoOff(), danger: true,
  });
}
let provAsking = null; // no redraw while the facts are read: the button keeps the focus the dialog returns to
async function provAsk(appId) {
  if (state.busy || state.updating || state.modal || provAsking?.()) return;
  const current = programTransition(appId);
  if (!current()) return;
  const app = (state.apps || []).find((x) => x.id === appId) || (state.details?.app.id === appId ? state.details.app : null);
  provAsking = current;
  try {
    const facts = await invoke('provision_info', { appId });
    if (!current()) return;
    set({ modal: 'provision', prov: { appId, facts, lossOk: false, hiddenOk: false, hidden: !!app?.hidden && !provOnly(app), back: state.view } });
  } catch (e) { if (current()) fail(e); } finally { if (provAsking === current) provAsking = null; }
}
async function provRun() {
  const pr = state.prov, f = pr.facts;
  set({ modal: null, busy: true, view: 'working', working: { title: S.provRunning, sub: f.displayName } });
  try {
    const op = await invoke('deprovision', { appId: pr.appId, fullName: f.fullName, hiddenOk: pr.hidden && pr.hiddenOk, lossOk: provNeedsLoss(f) && pr.lossOk });
    set({ prov: null });
    await showProv(op);
  } catch (e) {
    set({ view: pr.back || 'list', busy: false, working: null, error: errText(e), prov: null });
  }
}
// The outcome screen of a provision operation, from the operation and what Windows says now (read without rights; History opens it the same way).
async function showProv(op, current) {
  let opts = null;
  if (['completed', 'completedWithWarnings', 'restored', 'running'].includes(op.status)) { try { opts = await invoke('provision_options', { opId: op.id }); } catch { /* unknown: the undo is offered and checked when it runs */ } }
  if (current && !current()) return;
  set({ view: 'outcome', op, plan: op.plan, outcome: provOutcome(op, opts), busy: false, working: null, closeInfo: null });
}
function provOutcome(op, opts) {
  const p = op.provision || {}, name = op.app.displayName, d = p.deprovision, out = [];
  const o = { next: ['home'], name, title: S.opStatus[op.status] || op.status, strips: '' };
  const note = op.statusDetail ? detailText(op.statusDetail) : '';
  const hex = d && d.hresult ? `0x${(d.hresult >>> 0).toString(16).toUpperCase().padStart(8, '0')}` : '';
  if (op.status === 'running') {
    o.title = S.provUnknownTitle; o.sub = S.provUnknownSub(note); o.next = ['provRecheck', 'home'];
  } else if (op.status === 'failed') {
    o.title = S.provFailedTitle; o.sub = S.provFailedSub;
    o.detail = [hex && S.hresult(hex), d?.activityId && S.pkgLog(d.activityId), note].filter(Boolean).join('\n');
  } else if (op.status === 'restored') {
    o.title = S.provRestoredTitle(name); o.sub = S.provRestoredSub;
    if (p.provisionedFullName && p.provisionedFullName !== p.fullName) out.push(strip('info', S.provDifferent(p.provisionedFullName)));
  } else {
    o.title = S.provDoneTitle(name); o.sub = S.provDoneSub;
    if (p.late || op.statusDetail === 'PROV_LATE') out.push(strip('info', S.pkgReasons.PROV_LATE));
    else if (note) out.push(strip(op.status === 'completedWithWarnings' ? 'warn' : 'info', note));
    if (opts?.canReturn === 'no') out.push(strip('warn', S.provNoReturn));
    else { o.next = ['provUndo', 'home']; if (opts?.canReturn === 'unknown') out.push(strip('info', S.provUndoUnknown)); }
  }
  o.strips = out.join('');
  return o;
}
async function provUndo() {
  const opId = state.op.id;
  set({ modal: null, busy: true, view: 'working', working: { title: S.provUndoRunning, sub: state.op.app.displayName } });
  try { await showProv(await invoke('reprovision', { opId })); } catch (e) {
    const error = errText(e);
    try { await showProv(await invoke('load_op', { opId })); set({ error }); } catch { set({ view: 'list', busy: false, working: null, error }); }
  }
}

// Everything behind an open dialog is inert (no Tab, no reader reach); focus goes to Cancel when it opens and back to the control that opened it when it closes.
let shownModal = null, modalReturn = null;
function renderModal(fk) {
  const m = $('#modal');
  const opened = state.modal && state.modal !== shownModal;
  const closed = !state.modal && shownModal;
  if (opened) modalReturn = fk;
  // a tick inside a dialog rewrites it: the control that had the focus gets it back (a keyboard user ticks the next row without starting over)
  const inner = !opened && state.modal && m.contains(document.activeElement) ? focusKey(document.activeElement) : null;
  const scroll = !opened && (state.modal === 'views' ? '.view-body' : state.modal === 'update-offer' ? '#update-notes' : null);
  const top = scroll && $(scroll)?.scrollTop;
  const rewrote = setHtml(m, state.updating ? progressMarkup : state.modal ? modalHtml() : '');
  if (rewrote && top) $(scroll).scrollTop = top;
  if (rewrote && inner && !refocus(inner) && state.modal === 'update-offer') $('#mcancel').focus();
  for (const sel of ['#sidebar', '#titlebar', '#banner', '#main', '#bar', '#popover', '#toast']) {
    $(sel).inert = !!state.modal || (state.updating && sel !== '#titlebar');
  }
  $('#titlebar [data-act="look"]').disabled = !!state.updating;
  shownModal = state.modal;
  if (opened) $(['restore-links', 'reinstall'].includes(state.modal) ? '#mgo' : '#mcancel').focus();
  if (closed) { const k = modalReturn; modalReturn = null; return k; }
  return null;
}

// Messages for screen readers: a polite region for status, an assertive one for errors. The text is set after a tick so a repeated text is read again.
function announce(text, assertive = false) {
  const el = $(assertive ? '#alert' : '#live');
  el.textContent = '';
  if (text) setTimeout(() => { el.textContent = text; }, 50);
}

// The toast goes away after 9 s unless the pointer or the focus is on it; it is announced when it appears and can be closed.
let toastShown = null, toastHold = false, toastTimer;
const toastArm = () => { clearTimeout(toastTimer); if (state.toast && !toastHold) toastTimer = setTimeout(() => set({ toast: null }), 9000); };
function renderToast() {
  if (state.toast?.undo && (state.view !== 'list' || state.tab !== 'startup')) state.toast = null;
  const t = $('#toast');
  setHtml(t, state.toast ? `<div class="t"><span class="mono">${esc(state.toast.text)}</span>${state.toast.path ? `<button class="link" data-act="folder" data-path="${esc(state.toast.path)}">${S.openFolder}</button>` : ''}${state.toast.undo ? `<button class="link" data-act="startup-undo">${S.startupUndo}</button>` : ''}<button class="iconbtn" data-act="toast-close" aria-label="${S.close}">${ic('\uE711')}</button></div>` : '');
  if (state.toast !== toastShown) {
    toastShown = state.toast;
    toastHold = false;
    if (toastShown) announce(toastShown.text);
    toastArm();
  }
}
{
  const t = $('#toast');
  const hold = (v) => () => { toastHold = v; toastArm(); };
  t.addEventListener('pointerenter', hold(true));
  t.addEventListener('pointerleave', () => { toastHold = t.contains(document.activeElement); toastArm(); });
  t.addEventListener('focusin', hold(true));
  t.addEventListener('focusout', () => { toastHold = t.matches(':hover'); toastArm(); });
}

let announcedBanner = '';
// Banners stack (at most 3, in priority order); each has its own dismiss, so nothing hides behind another.
const bannerStrip = (text, acts = '', raw = '') => `<div class="strip info"><span>${esc(text)}${moreBlock(raw)}</span>${acts ? `<span class="stripact">${acts}</span>` : ''}</div>`;
function renderBanner() {
  const b = $('#banner');
  const list = [];
  if (state.error) list.push(`<div class="strip danger"><span>${S.error}: ${esc(state.error)}${moreBlock(rawOf(state.error))}</span><span class="stripact"><button class="btn secondary" data-act="dismiss-error">${S.close}</button></span></div>`);
  if (!state.updating && (state.update || state.updateNotice)) {
    const { current, offered, waitReason } = state.update || {};
    const version = current && offered ? S.updateAvailable(current, offered) : '';
    const reason = state.update && (updateBlocker() || waitReason);
    const checking = pendingUpdate?.source === 'retry';
    const pending = checking && state.updateNotice !== S.updateChecking ? S.updateChecking : '';
    const text = [state.updateNotice, version, reason && S.updateOffer.wait[reason], pending].filter(Boolean).join(' ');
    const review = state.update ? `<button class="btn secondary" data-act="update-review" aria-haspopup="dialog" ${dis()}>${S.updateReview}</button>` : '';
    const refresh = !state.updateLocked && (!state.update || waitReason) ? `<button class="link" data-act="update-refresh" aria-disabled="${checking}" ${dis()}>${S.updateRetry}</button>` : '';
    list.push(bannerStrip(text, `${review}${refresh}<button class="link" data-act="update-later">${S.later}</button>`));
  }
  if (state.continuations.length && !state.contHidden) {
    const c = state.continuations;
    list.push(bannerStrip(S.rebootBanner(c[0].app.displayName, c.length - 1), `<button class="btn secondary" data-act="continue-op" ${dis()}>${S.continueOp}</button><button class="link" data-act="continue-later">${S.later}</button><button class="link" data-act="continue-off">${S.retryAfterRebootOff}</button>`));
  }
  if (state.batchInterrupted.length && !state.batch) {
    const n = state.batchInterrupted[0].items.filter((i) => !i.opId && !i.skipped && !i.status && !i.run).length;
    list.push(bannerStrip(S.batchBanner(n), `<button class="btn secondary" data-act="batch-int-show" ${dis()}>${S.batchShow}</button><button class="link" data-act="batch-int-close" ${dis()}>${S.batchClose}</button>`));
  }
  if (state.retention) {
    const { purged, failed } = state.retention;
    const bytes = purged.reduce((n, x) => n + x.backupBytes, 0);
    const text = [purged.length && S.retentionBanner(purged.slice(0, 3).map((x) => x.appName), purged.length - 3 > 0 ? purged.length - 3 : 0, bytes ? fmtSize(bytes) : '', state.retention.days ?? null),
      failed.length && S.retentionFailed(failed.length)].filter(Boolean).join(' ');
    list.push(bannerStrip(text, `<button class="btn secondary" data-act="tab" data-tab="history">${S.tabHistory}</button><button class="link" data-act="retention-ok">${S.close}</button>`));
  }
  setHtml(b, list.slice(0, 3).join(''));
  const text = [...b.querySelectorAll('.strip > span:first-child')].map((x) => x.textContent).join(' ');
  if (text !== announcedBanner) { announcedBanner = text; announce(text, !!state.error); }
}

// ---------- batch uninstall (docs/batch.md) ----------
// The order is the tick order, then the user's up/down on the confirmation (the core only accepts the exact shown order, so each move asks
// `batch_prepare` again with the new order and the screen shows what that returned).
// shortcut: no dependency or bundle analysis, the order is the user's, upgrade: an order hint (hosts after their plugins) if users remove a host first by mistake.
const pickBtn = () => (state.pick
  ? ''
  : `<button class="btn secondary" data-act="pick-start" ${dis()}>${S.pickStart}</button>`);
const pickHint = () => (state.pick ? strip('info', S.pickHint) : '');
const pickBar = () => {
  if (!state.pick) return '';
  const n = state.pick.size;
  return `<div><div class="lbl">${S.pickCount(n)}</div></div><div class="acts"><button class="btn secondary" data-act="pick-cancel" ${dis()}>${S.cancel}</button>
    <button class="btn primary" data-act="batch-prepare" ${n && !state.busy ? '' : 'disabled'}>${S.batchNext(n)}</button></div>`;
};
// A selection row is a label around its checkbox (no data-act on the label itself, or one click would fire twice).
// Why a row cannot be ticked, or '': a program needs an uninstall command; a package is blocked when it is a framework or a part of Windows.
const pickOff = (a) => (provOnly(a) ? S.pkgReasons.PROV_ONLY : a.package ? (a.hidden === 'framework' ? S.pkgReasons.PKG_FRAMEWORK : a.hidden === 'systemPackage' ? S.pkgReasons.PKG_SYSTEM : '') : a.uninstallString ? '' : S.pickNoCommand);
const pickRow = (a, order) => {
  const reason = pickOff(a), id = reason && encodeURIComponent(a.id);
  // A disabled input stays out of the tab order. Its visible explanation takes the row's place for arrow navigation.
  const blocked = reason ? `disabled aria-labelledby="pick-name-${id}" aria-describedby="pick-why-${id}"` : '';
  const note = reason ? `role="note" tabindex="-1" data-id="${esc(a.id)}" aria-labelledby="pick-name-${id} pick-why-${id}"` : '';
  return `
  <label class="prow" ${reason ? `title="${esc(reason)}"` : ''}>
    <input type="checkbox" data-act="pick" data-id="${esc(a.id)}" ${order ? 'checked' : ''} ${blocked}>
    <span class="ordbadge ${order ? '' : 'off'}">${order ? `${order}<span class="sr"> ${S.orderOf}</span>` : ''}</span>
    ${appTile(a, 'sm')}
    <span class="grow"><span class="nameline"><span class="name" ${reason ? `id="pick-name-${id}"` : ''}>${esc(a.displayName)}</span>${hiddenPill(a)}</span>
      <span class="pub" ${note}>${reason ? `<span id="pick-why-${id}">${esc(reason)}</span> · ` : ''}${esc(listPublisher(a))}</span></span>
    <span class="colsize">${sizeBytes(a) != null ? fmtSize(sizeBytes(a)) : ''}</span></label>`;
};

// A package's launch error is a code (see pkgText); other errors are core texts.
const reasonText = (r) => pkgText(r) || S.errors[r] || detailText(r);
const cmdText = (l) => [l.exe, l.args].filter(Boolean).join(' ');
// A queue item skipped because the app was running says so briefly (the card's text asks the user to close it).
const skipText = (r) => (/^PKG_RUNNING/.test(String(r)) ? S.skipRunning : quietNames(r) != null ? S.skipQuietRunning(quietNames(r)) : reasonText(r));
const subLine = (a) => esc([a.publisher, a.displayVersion].filter(Boolean).join(' · ') || '—');

let batchRequest = 0;
async function batchPrepare(ids, managers = false, previous = null, origin = previous?.origin) {
  if (state.busy || !ids.length) return;
  const read = readKey(++batchRequest), helper = helperOn();
  set(previous ? { busy: true } : { view: 'loading', loading: S.batchPreparing, busy: true });
  try {
    const entries = await invoke('batch_prepare', { ids, managers, read, resume: origin?.id });
    if (read.seq !== batchRequest || (previous && state.batch !== previous)) return;
    // Reordering and changing the route both read the live list again. Approvals never transfer
    // to newly hidden programs, newly detected quiet commands or a different Store version.
    set({ view: 'batch', batch: { phase: 'confirm', entries, read, helper, origin, hiddenOk: false, keepData: true, quiet: false, managers, rpWant: previous?.rpWant ?? rpStored() }, busy: false, loading: null });
    if (!previous) loadRpStatus();
    return entries;
  } catch (e) {
    if (read.seq !== batchRequest) return;
    if (origin) showBatchSummary(origin, errText(e));
    else set({ view: 'list', tab: 'programs', batch: null, busy: false, loading: null, error: errText(e) });
  }
}

function batchFacts(e, quiet) {
  const p = e.preview;
  if (!p) return '';
  const text = (table, key) => Object.hasOwn(table, key) ? table[key] : table.unknown;
  const facts = [text(S.batchMethod, p.method), text(S.batchSilent, p.quiet), text(S.batchRights, p.rights),
    text(S.batchInteraction, quiet && p.quiet === 'available' ? 'quiet' : p.interaction), text(S.batchRestart, p.restart)];
  const note = p.managerRefused && !e.viaManager && e.launch ? S.batchManagerBlocked(reasonText(p.managerRefused)) : '';
  return `<div class="batchfacts">${facts.map((f) => `<span>${esc(f)}</span>`).join('')}</div>${note ? `<div class="muted">${esc(note)}</div>` : ''}${p.packageWarning ? `<div class="bl">${esc(S.pkgNonRemovable)}</div>` : ''}`;
}

// Confirmation: every program in order with the exact command that will be started; the core runs only what is shown here.
function batchConfirm(b) {
  const ready = b.entries.filter((e) => e.launch);
  const hidden = ready.filter((e) => e.app.hidden);
  const perMachine = ready.some((e) => !e.app.perUser) && !state.info.elevated && !state.info.sandbox && !helperOn();
  // quiet queue (docs/quiet.md): only programs with a quiet command run without windows; the others show theirs, in the user's order
  const mgrItems = ready.filter((e) => e.viaManager), mappedItems = ready.filter((e) => altRun(e.launch));
  const quietItems = ready.filter((e) => e.launch.quiet && !e.viaManager), qOn = !!b.quiet && quietItems.length > 0;
  const windowed = ready.filter((e) => !e.app.package && !e.launch.quiet && !e.viaManager), uacN = quietItems.filter((e) => !e.app.perUser).length, deps = dependsOn(ready);
  let n = 0;
  const cards = b.entries.map((e) => {
    if (!e.launch) {
      return `<div class="card row"><span style="min-width:28px"></span>${e.app ? appTile(e.app, 'sm') : '<span class="tile letter sm">?</span>'}
        <span class="grow"><div class="name">${esc(e.app ? e.app.displayName : e.appId)}</div><div class="bl">${esc(S.batchExcluded(reasonText(e.excluded)))}</div>${batchFacts(e, false)}</span></div>`;
    }
    ++n;
    const mv = (dir, label, glyph, off) => `<button class="iconbtn" tabindex="-1" data-act="batch-move" data-dir="${dir}" data-id="${esc(e.appId)}" title="${label} (Alt+${dir < 0 ? '↑' : '↓'})" aria-label="${label}" ${off || state.busy ? 'disabled' : ''}>${ic(glyph)}</button>`;
    return `<div class="card row" tabindex="-1" data-act="brow" data-id="${esc(e.appId)}" aria-label="${esc(S.batchRowLabel(e.app.displayName, n, ready.length))}"><span class="sizeval muted" style="min-width:28px;text-align:center">${n}</span>${appTile(e.app, 'sm')}
      <span class="grow"><div class="name">${esc(e.app.displayName)}</div><div class="muted">${subLine(e.app)}</div>
        ${batchFacts(e, qOn && !e.viaManager)}
        <div class="mono muted">${esc(e.app.package ? `${S.pkgWill} ${e.app.package.fullName}` : e.viaManager ? e.launch.manager.display : qOn && e.launch.quiet ? quietCmd(e.launch) : cmdText(e.launch))}</div>
        <div class="batchflags">${e.viaManager ? pill(['muted', S.mgrBatchRow(S.mgrName[e.launch.manager.kind] || '')]) : ''}${e.app.package ? sourcePill(e.app) : ''}${e.app.hidden ? `<span class="pill warn" title="${esc(S.hiddenReason[e.app.hidden] || e.app.hidden)}">${S.hiddenPill}</span>` : ''}${e.app.sharedComponent ? pill(['warn', S.componentPill]) : ''}</div></span>
      <span class="rowend">${mv(-1, S.moveUp, '\uE70E', n === 1)}${mv(1, S.moveDown, '\uE70D', n === ready.length)}</span></div>`;
  }).join('');
  const hiddenBox = hidden.length
    ? `<label class="check" style="white-space:normal;color:var(--warn);margin-bottom:12px"><input type="checkbox" data-act="batch-hidden-ok" ${b.hiddenOk ? 'checked' : ''}> ${esc(S.batchHiddenConfirm(hidden.map((e) => e.app.displayName).join(', ')))}</label>` : '';
  const mgrBox = mappedItems.length ? `<label class="check" style="white-space:normal;margin-bottom:12px"><input type="checkbox" data-act="batch-mgr" ${b.managers ? 'checked' : ''} ${state.busy ? 'disabled' : ''}> ${S.batchMgrBox}</label>` : '';
  const mgrStrips = mgrItems.length ? strip('warn', S.mgrQuiet) + (mgrItems.some((e) => e.launch.manager.kind === 'chocolatey') ? strip('warn', S.quietMayRestart) : '') : '';
  const quietBox = quietItems.length ? `<label class="check" style="white-space:normal;margin-bottom:12px"><input type="checkbox" data-act="batch-quiet" ${qOn ? 'checked' : ''}> ${S.batchQuietBox}</label>` : '';
  const quietStrips = qOn ? [strip('warn', S.quietNote), quietItems.some((e) => mayRestart(e.launch)) ? strip('warn', S.quietMayRestart) : '',
    windowed.length ? strip('info', S.batchQuietWindows(windowed.length, windowed.map((e) => e.app.displayName).join(', '))) : '',
    uacN && !state.info.elevated && !state.info.sandbox ? strip('warn', S.batchQuietUac(uacN)) : ''].join('') : '';
  const keepBox = ready.some((e) => e.app.package)
    ? `<label class="check" style="white-space:normal;margin-bottom:12px"><input type="checkbox" data-act="batch-keep-data" ${b.keepData ? 'checked' : ''}> ${S.batchKeepData}</label>${b.keepData ? '' : strip('warn', S.keepDataOff)}` : '';
  // packages are removed by Windows and a point does not bring them back: a queue of them only has no box, a mixed one says so
  const rpBoxHtml = ready.some((e) => !e.app.package) ? rpBox('batch-rp-want', b.rpWant, ready.some((e) => e.app.package) ? `<div class="muted">${S.rpBatchPackages}</div>` : '') : '';
  const changed = b.helper !== helperOn();
  const ok = ready.length > 0 && (!hidden.length || b.hiddenOk) && !state.busy && !changed && state.helper.state !== 'starting';
  const bar = `<div></div><div class="acts"><button class="btn secondary" data-act="batch-back" ${dis()}>${S.cancel}</button>
    <button class="btn primary" data-act="batch-run" ${ok ? '' : 'disabled'}>${S.batchRun(ready.length)}</button></div>`;
  const html = `<div class="col"><button class="link back" data-act="batch-back" ${dis()}>${ic('\uE76B')} ${S.back}</button>
    <div class="head"><div><h1 class="display">${esc(S.batchTitle(ready.length))}</h1></div></div>
    ${changed ? strip('warn', S.batchRightsChanged, `<button class="btn secondary" data-act="batch-refresh" ${dis()}>${S.batchRefresh}</button>`) : ''}
    ${strip('warn', S.batchNote)}${strip('info', S.batchSharedNote)}${perMachine ? strip('warn', S.batchPerMachineWarn, grantBtn()) : ''}${deps.length ? strip('warn', S.dependsWarn(deps.map((e) => e.app.displayName).join(', '))) : ''}${ready.some((e) => e.app.sharedComponent && !deps.includes(e)) ? strip('warn', S.componentWarn) : ''}${ready.length ? '' : strip('warn', S.batchNothing)}
    <div id="batchlist" data-rove=".card.row[data-act=brow]">${cards}</div><div class="muted" style="margin:8px 0">${esc(S.batchOrderNote)}</div><div class="muted" style="margin-bottom:16px">${esc(S.batchBundleNote)}</div>${mgrBox}${mgrStrips}${quietBox}${quietStrips}${keepBox}${rpBoxHtml}${hiddenBox}</div>`;
  return { html, bar };
}

// One step up (dir -1) or down (+1) among the runnable programs. The excluded ones keep their place.
async function batchMove(id, dir) {
  const b = state.batch;
  if (!b || b.phase !== 'confirm' || state.busy) return;
  const ready = b.entries.filter((e) => e.launch).map((e) => e.appId);
  const i = ready.indexOf(id), j = i + dir;
  if (i < 0 || j < 0 || j >= ready.length) return;
  const ids = b.entries.map((e) => e.appId);
  const [from, to] = [ids.indexOf(ready[i]), ids.indexOf(ready[j])];
  [ids[from], ids[to]] = [ids[to], ids[from]];
  const entries = await batchPrepare(ids, !!b.managers, b);
  if (entries?.some((e) => e.appId === id && e.launch)) {
    announce(S.batchMoved(entries.find((e) => e.appId === id)?.app?.displayName || '', entries.filter((e) => e.launch).findIndex((e) => e.appId === id) + 1));
    $(`[data-act="brow"][data-id="${CSS.escape(id)}"]`)?.focus();
  }
}

async function batchRun(noPoint = false) {
  const b = state.batch;
  if (!b || b.phase !== 'confirm' || state.busy || b.helper !== helperOn() || state.helper.state === 'starting') return;
  const ready = b.entries.filter((e) => e.launch);
  if (!ready.length || (!b.hiddenOk && ready.some((e) => e.app.hidden))) return;
  // one point for the whole queue, before the first program (docs/restore-point.md, D6)
  if (!noPoint && ready.some((e) => !e.app.package) && rpAvail()) {
    rpSave(!!b.rpWant);
    if (b.rpWant) {
      const first = ready[0].app.displayName;
      if (!await ensurePoint(ready.map((e) => e.appId), ready.length > 1 ? S.rpBatchName(first, ready.length - 1) : first, 'batch', () => batchRun(true), true)) return;
    }
  }
  const quiet = !!b.quiet && ready.some((e) => e.launch.quiet && !e.viaManager);
  const started = performance.now();
  const items = ready.map((e) => ({ appId: e.appId, name: e.app.displayName, launch: e.launch, viaManager: e.viaManager }));
  set({ view: 'batch', batch: { phase: 'running', read: b.read, helper: b.helper, record: { items, quiet }, current: 0, wait: 'checking',
    started, itemStarted: started, stopAfter: false, stopRequested: false }, busy: true, elapsed: 0, procs: [] });
  timer = setInterval(tickElapsed, 1000);
  let record;
  try { record = await invoke('batch_run', { ids: ready.map((e) => e.appId), read: b.read, hiddenOk: b.hiddenOk, keepData: b.keepData !== false, quiet, managers: !!b.managers }); }
  catch (e) {
    clearInterval(timer);
    set({ view: 'list', tab: 'programs', batch: null, pick: null, busy: false, error: errText(e) });
    loadHistory(); loadApps(); refreshInterrupted();
    return;
  }
  clearInterval(timer);
  if (b.origin) state.batchInterrupted = state.batchInterrupted.filter((r) => r.id !== b.origin.id);
  showBatchSummary(record);
  loadApps();
  if (record.stopped || b.origin) refreshInterrupted();
}

const batchElapsed = (start) => Math.max(0, Math.round((performance.now() - start) / 1000));
function batchRestartNote(run) {
  if (!run || (run.endedMs && state.info.bootMs > run.endedMs)) return '';
  if (run.rebootRequired || run.restartStarted) return S.batchRestartAsked;
  return run.restartFinishes > 0 ? S.batchRestartFiles(run.restartFinishes) : '';
}

function batchActivity(b) {
  const { items, quiet } = b.record, n = items.length, i = b.current, current = items[i];
  const phase = S.batchPhase[b.wait] || S.batchWaitUnknown;
  const percent = b.wait === 'package' && b.percent != null ? S.pkgPercent(b.percent) : '';
  const slow = quiet && current.launch.quiet && !current.viaManager && b.wait === 'processes' && state.elapsed >= QUIET_SLOW_S;
  const note = b.wait === 'launcher' ? S.waitingSteamSub : slow ? S.quietSlow : '';
  const processes = state.procs.map((p) => esc(p.image)).join(' · ');
  return { title: S.batchRunningTitle(i + 1, n, current.name), wait: percent ? `${phase} ${percent}` : phase, note,
    images: processes ? `<div class="mono muted" id="procs">${processes}</div>` : '' };
}
function batchLiveRow(it, current) {
  const label = it.skipped ? S.batchSkipped(skipText(it.skipped)) : it.status ? batchRestartNote(it.run) : current ? S.batchNow : S.batchQueued;
  return `<div class="child" ${current ? 'aria-current="step"' : ''}><span class="grow"><div class="t">${esc(it.name)}</div>${label ? `<div class="s">${esc(label)}</div>` : ''}</span>${it.status ? pill(S.opStatusPill[it.status] || ['muted', it.status]) : ''}</div>`;
}
function batchRunning(b) {
  const { title, wait, note, images } = batchActivity(b);
  const packageHelper = b.wait === 'package' && b.helper;
  const rows = b.record.items.map((it, k) => batchLiveRow(it, k === b.current)).join('');
  return { html: `<div class="col batchlive">
    <div class="head"><div class="spinner" aria-hidden="true"></div><div><h1 class="display" id="batchtitle">${esc(title)}</h1>
      <p class="subtitle" role="status" id="batchwait">${esc(wait)}</p><p class="subtitle" id="batchnote" ${note ? '' : 'hidden'}>${esc(note)}</p></div></div>
    <div class="card"><div class="batchclock">${S.batchElapsed} <strong id="elapsed">${fmtElapsed(state.elapsed)}</strong>
      ${S.batchTotalElapsed} <strong id="batchtotal">${fmtElapsed(batchElapsed(b.started))}</strong></div>
      <div id="batchimages">${images}</div>
      <div class="batchstops">
        <div><button class="btn secondary" data-act="batch-stop-after" aria-describedby="after-note" ${b.stopAfter || b.stopRequested ? 'disabled' : ''}>${S.batchStopAfter}</button>
        <div class="muted" id="after-note">${b.stopAfter ? S.batchStopAfterSet : S.batchStopAfterNote}</div></div>
        <div>${packageHelper ? '' : `<button class="btn secondary" data-act="stop-wait" aria-describedby="wait-note" ${b.stopRequested ? 'disabled' : ''}>${b.stopRequested ? S.batchStopPending : S.batchStopWait}</button>`}
        <div class="muted" id="wait-note">${packageHelper ? S.batchWaitHelper : S.batchStopWaitNote}</div></div>
      </div></div><div class="card" id="batchrows">${rows}</div></div>`, bar: '' };
}

// Keep live regions, keyboard focus and the rest of the queue intact between native events.
function refreshBatchActivity(b, previous, oldWait) {
  const rows = $('#batchrows')?.children, i = b.current;
  if (rows?.length !== b.record.items.length || i > previous + 1 ||
      (b.helper && (oldWait === 'package') !== (b.wait === 'package'))) return render();
  const { title, wait, note, images } = batchActivity(b);
  if (previous !== i) {
    $('#batchtitle').textContent = title;
    $('#elapsed').textContent = fmtElapsed(state.elapsed);
    rows[previous].outerHTML = batchLiveRow(b.record.items[previous], false);
    rows[i].outerHTML = batchLiveRow(b.record.items[i], true);
  }
  $('#batchwait').textContent = wait;
  $('#batchnote').textContent = note;
  $('#batchnote').hidden = !note;
  $('#batchimages').innerHTML = images;
}

let interruptedRequest = 0;
async function refreshInterrupted() {
  const seq = ++interruptedRequest;
  try {
    const records = await invoke('batch_interrupted');
    if (seq === interruptedRequest) set({ batchInterrupted: records });
  } catch (e) {
    if (seq === interruptedRequest) set({ error: errText(e) });
  }
}

async function showBatchSummary(record, error = null) {
  const seq = ++openSeq;
  const b = { phase: 'done', record, loading: true };
  set({ view: 'batch', batch: b, busy: false, loading: null, pick: null, popover: false, error });
  const current = () => seq === openSeq && state.view === 'batch' && state.batch === b;
  try {
    const summary = await invoke('batch_summary', { id: record.id });
    if (!current()) return;
    if (summary?.version !== 1 || summary.id !== record.id || summary.items.length !== record.items.length
      || !summary.items.every((it, i) => Object.hasOwn(S.batchStates, it.state) && it.appId === record.items[i].appId
        && (it.opId || null) === (record.items[i].opId || null))) {
      throw new Error(S.batchSummaryFailed);
    }
    set({ batch: { ...b, loading: false, summary } });
  } catch {
    if (current()) set({ batch: { ...b, loading: false, failed: true } });
  }
}

// Summary: the hub. Leftovers are reviewed per program, opened from here after every uninstaller has finished.
// shortcut: one review per program; leftovers that two batch programs shared are offered by both reviews once both are gone, and the second apply
// reports them already gone. Upgrade: a combined review, if that confuses users.
function batchSummary(b) {
  const r = b.record, report = b.summary;
  const stopped = !!r.stopped || !r.endedMs;
  const resolved = r.stopped?.type === 'stillRunning' && (report?.reason === 'waitEnded' || report?.canContinue);
  const reason = resolved ? '' : S.batchReason[report?.reason] || (r.stopped ? (r.stopped.type === 'failed' ? S.batchStopFailed(errText(r.stopped.error)) : S.batchStop[r.stopped.type] || '') : (!r.endedMs ? S.batchStop.interrupted : ''));
  const reboot = [];
  const rows = r.items.map((it, i) => {
    const row = report?.items[i], run = row?.run || it.run;
    const status = row ? row.status : it.status;
    const note = it.skipped && (!row || row.state === 'skipped') ? S.batchSkipped(skipText(it.skipped)) : S.batchReason[row?.reason] || '';
    const kind = row?.state, wait = kind && ['uncertain', 'running'].includes(kind);
    let labels = '';
    if (row && kind !== 'completed') labels += pill([wait ? 'warn' : 'muted', S.batchStates[kind] || S.batchStates.uncertain]);
    if (status && !wait && kind !== 'stopped' && kind !== 'skipped' && !it.skipped) {
      labels += (it.viaManager ? pill(['muted', S.mgrBatchRow(S.mgrName[it.launch?.manager?.kind] || '')]) : r.quiet && it.launch?.quiet ? pill(['muted', S.quietPill]) : '') + pill(S.opStatusPill[status] || ['muted', status]);
    }
    const restart = batchRestartNote(run);
    if (restart === S.batchRestartAsked || (status === 'pendingReboot' && (!run?.endedMs || state.info.bootMs <= run.endedMs))) reboot.push(it.name);
    const details = [note, restart].filter(Boolean).map((text) => `<div class="muted">${esc(text)}</div>`).join('');
    const btn = row?.canOpen && row.opId ? `<button class="btn secondary" data-act="batch-open" data-id="${esc(row.opId)}" ${dis()}>${status === 'awaitingReview' ? S.batchReview : S.batchOpen}</button>` : '';
    return `<div class="card row batchresult" data-state="${esc(kind || 'pending')}"><span class="tile letter sm">${letter(it.name)}</span><span class="grow"><div class="name">${esc(it.name)}</div>${details}<div class="batchflags">${labels}</div></span>${btn}</div>`;
  }).join('');
  const cont = report?.canContinue;
  const review = report?.items.some((it) => ['running', 'uncertain'].includes(it.state));
  const bar = `<div></div><div class="acts">${cont ? `<button class="btn secondary" data-act="batch-continue" ${dis()}>${S.batchContinue}</button>` : ''}
    <button class="btn primary" data-act="batch-home">${S.toPrograms}</button></div>`;
  const html = `<div class="col"><div class="head"><div><h1 class="display">${stopped ? S.batchStoppedTitle : S.batchDoneTitle}</h1><p class="subtitle">${S.batchDoneSub}</p></div>
    <button class="btn secondary" data-act="batch-recheck" ${b.loading || state.busy ? 'disabled' : ''}>${S.batchCheckAgain}</button></div>
    ${b.loading ? strip('info', S.batchSummaryLoading) : b.failed ? strip('warn', S.batchSummaryFailed) : ''}
    ${reason ? strip('warn', reason) : ''}${reboot.length ? strip('warn', S.batchReboot(reboot.join(', '))) : ''}
    ${review ? strip('info', S.batchPendingWait) : cont ? strip('info', S.batchResumeHint) : ''}${rows}</div>`;
  return { html, bar };
}

views.batch = () => (state.batch.phase === 'confirm' ? batchConfirm(state.batch) : state.batch.phase === 'running' ? batchRunning(state.batch) : batchSummary(state.batch));

// The outcome, review and result of an operation that belongs to the batch on screen go back to its summary instead of the program list.
const inBatch = () => state.batch?.phase === 'done' && !!state.op && state.batch.record.items.some((i) => i.opId === state.op.id);
const withBatchBack = (v) => {
  if (!inBatch()) return v;
  const link = `<button class="link back" data-act="batch-show">${ic('\uE76B')} ${S.batchBack}</button>`;
  const home = /<button class="link back" data-act="home">.*?<\/button>/s;
  return { ...v, html: home.test(v.html) ? v.html.replace(home, () => link) : v.html.replace(/^<div class="col">/, () => `<div class="col">${link}`) };
};
for (const k of ['outcome', 'review', 'result']) { const f = views[k]; views[k] = () => withBatchBack(f()); }

// ---------- rendering ----------
// A redraw can replace the focused node. Remember the control by its root, id or data-* attributes and its place among the matches
// and found again afterwards; the caret of a text field comes back with it.
const attrEsc = (v) => String(v).replace(/["\\]/g, '\\$&');
function focusKey(el) {
  const root = el?.closest?.('#main, #bar, #popover, #modal, #banner, #toast, #sidebar');
  if (!root || el === root) return null;
  const ds = Object.entries(el.dataset).filter(([k]) => k !== 'indet'); // data-indet only marks a state, it changes with the redraw
  if (!el.id && !ds.length) return null;
  const sel = el.id ? `#${CSS.escape(el.id)}` : el.tagName.toLowerCase() + ds.map(([k, v]) => `[data-${k.replace(/[A-Z]/g, (m) => `-${m.toLowerCase()}`)}="${attrEsc(v)}"]`).join('');
  const n = Math.max([...root.querySelectorAll(sel)].indexOf(el), 0);
  return { root: `#${root.id}`, sel, n, range: typeof el.selectionStart === 'number' ? [el.selectionStart, el.selectionEnd] : null };
}
function refocus(k) {
  if (!k) return false;
  const all = [...document.querySelectorAll(`${k.root} ${k.sel}`)];
  const el = all[k.n] || all[0];
  if (!el || el.disabled) return false;
  el.focus({ preventScroll: true });
  if (k.range) { try { el.setSelectionRange(...k.range); } catch { /* not a text field */ } }
  return true;
}
// After a change of screen the focus goes to its heading (a keyboard user then continues from the top of the new content, a reader says where it is);
// the focused detail view (a narrow window) takes the panel title.
const focusHeading = () => { const h = state.view === 'card' ? $('#ptitle') : $('#main h1'); if (h) { h.tabIndex = -1; h.focus({ preventScroll: true }); } };

// ---- the sidebar: sections, tools, settings (docs/redesign.md). A button leaves the screen through `leave()`, which runs the exits of the current view. ----
const railMq = matchMedia('(max-width: 1099px)'), wideMq = matchMedia('(min-width: 800px)');
const wide = () => wideMq.matches;
const NAV_SECTIONS = [['programs', 'tabPrograms', '\uE71D'], ['startup', 'tabStartup', '\uE7E8'], ['browser', 'tabBrowser', '\uEA86'], ['history', 'tabHistory', '\uE81C']];
// Screens that wait for something or hold a running step cannot be left (the same rule as the back key); on the review, outcome and result of a
// batch member "back" means the batch summary, so the sidebar waits there too.
function canLeave() {
  const v = state.view;
  if (state.busy || state.sbusy || ['loading', 'running', 'working'].includes(v)) return false;
  if (v === 'trace' && !['pick', 'done'].includes(state.trace?.phase)) return false;
  if (v === 'force' && state.force?.phase === 'checking') return false;
  if (v === 'finder' && ['waiting', 'mapping'].includes(state.finder?.phase)) return false;
  if (v === 'batch' && state.batch?.phase === 'running') return false;
  return true;
}
const canNav = () => canLeave() && !(inBatch() && ['outcome', 'review', 'result'].includes(state.view));
// The exit side effects of the current view and the state patch that ends it; who and orphans keep their report on purpose.
function leaveCurrent() {
  switch (state.view) {
    case 'result': return { fromHistory: null, rsel: null, rlinks: null, checking: null };
    case 'trace':
      if (state.trace?.phase !== 'done') invoke('trace_cancel').catch(() => {});
      return { trace: null };
    case 'snapshots': return { snapshots: null };
    case 'diagnostics': return diagnosticsTool.discard();
    case 'startupHistory': return startupHistory.discard();
    case 'force': return { force: null };
    case 'finder': return { finder: null, busy: false };
    case 'batch': return state.batch?.phase === 'confirm' ? { batch: null } : state.batch?.phase === 'done' ? { batch: null, pick: null } : {};
    default: return {};
  }
}
// Leave the current screen for a tool or a section: false (nothing done) while it cannot be left; the target sets its own state in the `set` that follows.
function leave() {
  if (!canNav()) return false;
  Object.assign(state, leaveCurrent(), { popover: false, menu: false });
  return true;
}
const navCurrent = () => (['trace', 'force', 'orphans', 'finder'].includes(state.view) ? state.view : ['who', 'snapshots', 'diagnostics', 'epic'].includes(state.view) ? 'more' : state.tab);
function renderSidebar() {
  const rail = railMq.matches, off = !canNav(), cur = navCurrent();
  const btn = (act, glyph, label, key, attrs = '') => {
    const t = off ? S.navWait : rail ? label : '';
    return `<button class="navbtn" data-act="${act}" ${attrs} ${key === cur ? 'aria-current="page"' : ''} ${off ? 'aria-disabled="true"' : ''} ${rail ? `aria-label="${esc(label)}"` : ''} ${t ? `title="${esc(t)}"` : ''}>${ic(glyph)}<span class="navlbl">${esc(label)}</span></button>`;
  };
  const open = state.menu === 'tools';
  const mi = (act, glyph, label, off2 = '') => `<button role="menuitem" class="menuitem" data-act="${act}" ${off2}>${ic(glyph)} ${label}</button>`;
  const noList = state.apps ? '' : 'disabled';
  const menu = open ? `<div class="menu" id="toolsmenu" role="menu" aria-label="${S.menuLabel}" data-rove="button[role=menuitem]:not(:disabled)">
    ${mi('who-open', '\uE721', S.whoStart)}${mi('finder-list', '\uE8A1', S.finderMenuList)}${mi('snapshots-open', '\uE722', S.snapshots.title)}
    ${mi('epic-open', '\uE7FC', S.epic.title)}${mi('diagnostic-open', '\uE9D9', S.diagnostics.title)}
    ${mi('export-csv', '\uE74E', S.exportCsv, noList)}${mi('export-html', '\uE74E', S.exportHtml, noList)}</div>` : '';
  const more = `<div class="navmenu"><button class="navbtn ${open ? 'menu-open' : ''}" id="moremenu" data-act="more-menu" aria-haspopup="menu" aria-expanded="${open}" ${cur === 'more' ? 'aria-current="page"' : ''} ${off ? 'aria-disabled="true"' : ''} ${rail ? `aria-label="${S.toolMore}"` : ''} ${off ? `title="${S.navWait}"` : rail ? `title="${S.toolMore}"` : ''}>${ic('\uE712')}<span class="navlbl">${S.toolMore}</span></button>${menu}</div>`;
  const html = `<nav class="snav" aria-label="${S.navSections}">${NAV_SECTIONS.map(([id, k, g]) => btn('tab', g, S[k], id, `data-tab="${id}"`)).join('')}</nav>
    <div class="navlabel" id="navtools">${S.navTools}</div>
    <nav class="snav" aria-labelledby="navtools">${btn('finder-pick', '\uE81D', S.finderMenuPick, 'finder')}${btn('orph-open', '\uE74C', S.orphStart, 'orphans')}${btn('trace-open', '\uE8E5', S.traceStart, 'trace')}${btn('force-open', '\uE74D', S.forceStart, 'force')}${more}</nav>
    <div class="navgap"></div><div class="navdiv"></div>
    <button class="navbtn" data-act="settings" aria-haspopup="dialog" aria-expanded="${state.popover === 'settings'}" ${rail ? `aria-label="${S.settings}" title="${S.settings}"` : ''}>${ic('\uE713')}<span class="navlbl">${S.settings}</span></button>`;
  setHtml($('#sidenav'), html);
  const m = $('#toolsmenu'), b = $('#moremenu');
  if (m && b) {
    const r = b.getBoundingClientRect();
    m.style.left = `${r.right + 4}px`;
    m.style.bottom = `${Math.max(8, Math.min(innerHeight - r.bottom, innerHeight - m.offsetHeight - 8))}px`;
  }
}
railMq.addEventListener('change', () => renderSidebar());
wideMq.addEventListener('change', () => render());

let shownScreen, lastView;
function render() {
  stopHistoryBatch();
  mentionsGuard();
  // A package size can arrive while a different tab or an inert dialog hides the selected row.
  if (state.appId && state.tab === 'programs' && state.filters.size === 'unknown') dropStale();
  // A failed apply returns to the same selection. All other departures can release the index and its old plan rows.
  if (state.review && state.view !== 'review' && state.view !== 'working') {
    state.review = null;
    state.selected.clear();
  }
  // one list-and-panel screen: a program that is opened lands on Programs, side by side when the window is wide, as the focused view below 800 px
  if (state.view === 'card') { state.tab = 'programs'; if (wide()) state.view = 'list'; }
  const fromCard = lastView === 'card' && state.view === 'list';
  lastView = state.view;
  const v = views[state.view]();
  const main = $('#main');
  const fk = focusKey(document.activeElement);
  const onHeading = !!document.activeElement?.matches?.('#main h1, #ptitle'); // the heading has no id or data to key on: an answer that redraws the same screen must not drop it
  // the scroll position is kept while the same screen is redrawn; another screen starts at the top
  const screen = [state.view, state.tab, state.trace?.phase, state.force?.phase, state.batch?.phase, state.finder?.phase].join();
  const same = screen === shownScreen, first = shownScreen === undefined;
  const top = same ? main.scrollTop : 0;
  shownScreen = screen;
  const restoreHistory = top > 0 || !!document.activeElement?.closest?.('#hlist');
  const l0 = document.getElementById('list');
  if (l0) listTop = l0.scrollTop;
  const diagTop = ['diagnostics', 'startupHistory'].includes(state.view) && $('#diag-json')?.scrollTop;
  main.className = v.cls || '';
  main.innerHTML = v.html;
  if (diagTop && $('#diag-json')) $('#diag-json').scrollTop = diagTop;
  // Keep the live row cache across changes to the panel, theme and lazy metadata.
  if (l0) main.querySelector('#list')?.replaceWith(l0);
  main.scrollTop = top;
  const bar = $('#bar');
  bar.hidden = !v.bar;
  bar.innerHTML = v.bar;
  document.querySelectorAll('[data-indet]').forEach((el) => { el.indeterminate = true; });
  $('#modepill').innerHTML = state.info?.sandbox ? `<span class="pill warn">${S.sandboxPill}</span>`
    : state.info?.elevated ? `<span class="pill muted">${S.adminPill}</span>`
    : helperOn() ? `<span class="pill muted">${S.helperPill}</span>` : '';
  if (['list', 'card'].includes(state.view)) {
    renderList(false);
    if (state.tab === 'history') { renderHistoryList(restoreHistory); main.scrollTop = top; }
    if (state.tab === 'startup') renderStartupList();
    if (state.tab === 'browser') renderBrowserList();
  }
  const ps = $('#panel .pscroll');
  if (ps) ps.scrollTop = panelTops[state.appId] || 0;
  roveAll();
  renderSidebar(); renderPopover(); renderToast(); renderBanner(); renderDrop();
  if (state.view === 'result') iwAfterEnsure();
  shEnsure();
  const back = renderModal(fk);
  loadIcons();
  if (state.modal) return;
  if (back) { if (!refocus(back)) { if (state.popover === 'settings') bkFocusFallback(); else focusHeading(); } return; }
  if (fk && fk.root === '#sidebar' && !state.popover) { refocus(fk); return; }
  if (fromCard) { const row = $(`#list [data-act="open"][data-id="${CSS.escape(state.appId || '')}"]`); if (row) { row.scrollIntoView({ block: 'nearest' }); row.focus({ preventScroll: true }); return; } }
  if (!same && !first) { if (!state.popover) focusHeading(); return; }
  if (same && onHeading && !state.popover) { focusHeading(); return; }
  if (fk && fk.root !== '#modal' && fk.root !== '#popover' && !(fk.root === '#sidebar' && state.popover)) refocus(fk);
}

// ---------- actions ----------
// F5 can overlap another refresh with the same filter. Only the newest request owns the list and its extra reads.
const readKey = (seq) => ({ page: state.info.readPage, seq });
let listRequest = 0;
async function loadApps() {
  const hidden = state.showHidden, request = ++listRequest;
  set({ apps: null, appsError: null, packagesError: null, deadEntries: {}, deadRead: 'pending', sizing: false });
  try {
    const { apps, packagesError } = await invoke('list_apps', { includeHidden: hidden, read: readKey(request) });
    if (request !== listRequest || hidden !== state.showHidden) return;
    Object.assign(state, { apps, packagesError, sizing: apps.some((a) => a.package && sizeBytes(a) == null) });
    dropStale();
    render();
    loadPackageExtras(apps, request);
  } catch (e) {
    if (request !== listRequest || hidden !== state.showHidden) return;
    state.appsError = String(e);
    dropStale();
    render();
  }
}

// Read missing uninstaller markers and installed sizes only after showing the rows.
async function loadPackageExtras(apps, request) {
  const read = readKey(request);
  // Late list metadata must not replace a focused control on an unrelated screen.
  const redraw = () => { if (state.tab === 'programs' && ['list', 'card'].includes(state.view)) render(); };
  invoke('dead_entries', { read }).catch(() => null).then((got) => {
    if (request !== listRequest) return;
    state.deadRead = got ? '' : 'failed';
    state.deadEntries = Object.fromEntries(got || []);
    if (got?.length || state.filters.missing || state.modal === 'views') redraw();
  });
  const pending = new Map(apps.filter((a) => a.package && sizeBytes(a) == null).map((a) => [a.id, a.package]));
  if (!pending.size) return;
  const batches = sizeBatches(pending, [state.appId, ...visiblePrograms($('#list'))], state.sort.key === 'size');
  let updates = {};
  for (const ids of batches) {
    const got = await invoke('package_sizes', { ids, read }).catch(() => []); // missing sizes stay unknown
    if (request !== listRequest) return;
    for (const [id, bytes] of got || []) {
      const pkg = pending.get(id);
      if (pkg) updates[id] = { fullName: pkg.fullName, installedPath: pkg.installedPath, bytes };
    }
    // The user can change sort order during the first walk. Avoid two reshuffles of the list.
    if (ids !== batches.at(-1) && state.sort.key === 'size') continue;
    state.sizing = ids !== batches.at(-1);
    if (Object.keys(updates).length) {
      state.pkgSizes = { ...state.pkgSizes, ...updates };
      updates = {};
      redraw();
    } else if (!state.sizing && (state.filters.size !== 'any' || state.modal === 'views')) redraw();
  }
}

// The card of a package: who runs it now and how big its data folder is (read only).
async function loadPkgCard(id) {
  const card = state.details;
  const current = () => state.appId === id && state.details === card;
  try {
    const [running, data] = await Promise.all([invoke('package_running', { id }), invoke('package_data', { id })]);
    if (!current()) return;
    const prov = await invoke('provision_info', { appId: id }).catch(() => null); // registry only: whether Windows no longer installs it for new users
    if (current()) set({ pkg: { id, running: running || [], data: data || null, prov } });
  } catch (e) { if (current()) set({ pkg: { id, running: [], data: null } }); }
}

// winget's data for the list (docs/package-managers.md): read on demand, or at start when the setting says so. A refusal or a failure is a code the
// list shows beside a retry; the programs are listed either way.
async function loadWinget() {
  if (state.wingetBusy) return;
  set({ wingetBusy: true, wingetErr: null });
  try { set({ winget: await invoke('winget_info'), wingetBusy: false }); }
  catch (e) { set({ winget: null, wingetBusy: false, wingetErr: String(e) }); }
}

// The upgrade dialog shows exactly what is bound: the program, the versions the user saw and the command. The core reads winget again and refuses a change.
function upgradeOpen() {
  const a = state.details?.app, w = a && wingetOf(a);
  if (!w?.upgrade) return;
  set({ modal: 'upgrade', upg: { appId: a.id, name: a.displayName, wingetId: w.id, from: w.installed || a.displayVersion || '', to: w.upgrade, cmd: upgradeCmd(w) } });
}
async function upgradeRun() {
  const u = state.upg;
  set({ modal: null, view: 'running', busy: true, elapsed: 0, procs: [], runName: u.name, runLauncher: false, runPkg: null, runQuiet: true, runMgr: 'winget' });
  timer = setInterval(tickElapsed, 1000);
  let up;
  try { up = await invoke('winget_upgrade', { appId: u.appId, wingetId: u.wingetId, from: u.from, to: u.to }); }
  catch (e) {
    clearInterval(timer);
    set({ view: 'card', busy: false, runQuiet: false, runMgr: null, error: errText(e), upg: null });
    loadWinget();
    return;
  }
  clearInterval(timer);
  set({ busy: false, runQuiet: false, runMgr: null, upg: null });
  upgradeOutcome(up);
  loadWinget(); loadApps(); loadHistory();
}
// The result of an upgrade (a fresh one or a History record): status, versions, exit code, the tool's output. Nothing here can be undone.
function upgradeOutcome(up) {
  const n = up.run || {}, t = n.tool;
  set({ view: 'outcome', op: null, busy: false, outcome: {
    name: up.name, title: S.upgradeStatus[up.status] || up.status, sub: [S.upgradeFromTo(up.fromVersion, up.toVersion), S.upgradeAfter(up.afterVersion)].filter(Boolean).join(' · '),
    detail: [n.exitCode != null ? S.exitHex(n.exitCode) : '', detailText(n.launchError)].filter(Boolean).join('\n'),
    output: t?.output || '', outputName: S.mgrOutput(S.mgrName.winget), dropped: t?.dropped || 0, next: ['home'],
  } });
}

let historySeq = 0, historyPending = false;
const inHistory = () => state.view === 'list' && state.tab === 'history';
const fromHistory = (op) => !inBatch() && state.fromHistory?.id === op.id && state.fromHistory.protected === !!op.protected;
async function loadHistory() {
  const request = ++historySeq;
  historyPending = true;
  const anchor = state.fromHistory;
  if (inHistory()) { ++openSeq; bkReload(); }
  set({ history: null, historyError: null });
  try {
    const history = await invoke('history', { read: readKey(request) });
    if (request !== historySeq) return;
    set({ history });
    if (anchor && inHistory() && anchor === state.fromHistory) {
      state.fromHistory = null;
      const row = [...document.querySelectorAll('#hlist [data-act="open-op"]')].find((el) => el.dataset.id === anchor.id && el.dataset.protected === String(anchor.protected));
      $('#main').scrollTop = anchor.top;
      (row || $('#hq'))?.focus({ preventScroll: true });
      row?.scrollIntoView({ block: 'nearest' });
    }
  } catch (e) { if (request === historySeq) set({ historyError: String(e) }); }
  finally { if (request === historySeq) historyPending = false; }
}

// F5 removes the list and search during the read. Carry the original key across repeated F5s, never across a change of focus or screen.
let refreshFocus = null;
async function refreshListFromKeyboard() {
  const tab = state.tab, el = document.activeElement;
  const { list, controls, load, sequence } = {
    programs: { list: '#list', controls: '#q, #viewfilters', load: loadApps, sequence: () => listRequest },
    history: { list: '#hlist', controls: '#hq, #hfilter, #hstore', load: loadHistory, sequence: () => historySeq },
    startup: { list: '#slist', controls: '#sq, [data-act=show-system]', load: loadStartup, sequence: () => startupSeq },
    browser: { list: '#blist', controls: '#bq', load: loadBrowser, sequence: () => browserSeq },
  }[tab];
  const row = !!el.closest(list), box = tab === 'programs' ? '#list' : '#main';
  const saved = row || el.matches(controls)
    ? { key: focusKey(el), top: $(box)?.scrollTop, row }
    : el === document.body && refreshFocus?.tab === tab ? refreshFocus.saved : null;
  const job = refreshFocus = { tab, saved };
  const read = load(), request = sequence();
  await read;
  if (job !== refreshFocus) return;
  refreshFocus = null;
  if (!saved || request !== sequence() || state.view !== 'list' || state.tab !== tab
    || state.modal || state.popover || document.activeElement !== document.body) return;
  if (tab === 'history' && historyBatch) {
    const missing = saved.row && saved.key && !$(`#hlist ${saved.key.sel}`);
    if (saved.top || missing) appendHistory(historyBatch, true);
  }
  const viewport = $(box);
  if (viewport) viewport.scrollTop = saved.top;
  if (!refocus(saved.key)) searchBox()?.focus({ preventScroll: true });
  else if (saved.row) document.activeElement.scrollIntoView({ block: 'nearest' });
}

let cardRequest = 0;
// Provisioning can also be requested from the result of a package operation.
function programTransition(id) {
  const pending = beginTransition(), card = cardRequest, list = listRequest;
  const op = state.view === 'result' ? state.op : null;
  return () => pending() && (op
    ? state.view === 'result' && state.op === op && op.app.id === id
    : state.tab === 'programs' && (state.view === 'card' || (state.view === 'list' && wide() && !state.pick)) &&
      card === cardRequest && list === listRequest && state.appId === id);
}

// Select a program into the panel. `reveal` is for a program found elsewhere (a window answer, a trace, a forced removal): the filters that would
// hide it are cleared, and a hidden entry turns the hidden toggle on after its details arrive. A slow answer for a program that is no longer the
// selected one is dropped (side by side with the list the selection changes fast).
async function openCard(id, via = null, reveal = false) {
  const name = (state.apps || []).find((x) => x.id === id)?.displayName;
  if (!via && !reveal && state.appId === id && state.details?.app.id === id && !state.detailsError) { set({ view: 'card' }); return; }
  const request = ++cardRequest;
  if (reveal) revealInList();
  if (name) announce(S.selectedAnnounce(name));
  set({ view: 'card', appId: id, details: null, detailsError: null, pkg: null, keepFailed: null, cardFinder: via });
  try {
    const details = await invoke('describe_app', { id });
    if (state.appId !== id || request !== cardRequest) return;
    state.details = details;
    if (!reveal && !via && details.app.package && dropStale()) {
      // A Store update can land between a click and the live description. Never act on that replacement from the old row.
      state.toast = { text: S.packageListChanged };
      await loadApps();
      return;
    }
    render();
    // Running processes, data and provisioning belong to a family, not to one of its framework builds.
    if (details.app.package && !exactFramework(details.app)) loadPkgCard(id);
    if (reveal && details.app.hidden && !state.showHidden) { state.showHidden = true; await loadApps(); }
    $('#list [aria-current="true"]')?.scrollIntoView({ block: 'nearest' });
  } catch (e) { if (state.appId === id && request === cardRequest) set({ detailsError: errText(e) }); }
}

let reviewRequest = 0;
function cancelPreview() {
  const job = state.previewJob;
  if (!job || state.view !== 'loading') return;
  ++reviewRequest;
  invoke('preview_cancel', { read: job.read }).catch(() => {}); // Never wait on Windows to leave the read-only preview.
  set({ previewJob: null, view: job.back, busy: false, loading: null });
  if (job.focus) refocus(job.focus);
}
async function doPreview() {
  if (state.busy) return;
  const id = state.appId;
  const job = { read: readKey(++reviewRequest), back: state.view, focus: focusKey(document.activeElement) };
  const current = () => state.previewJob === job && reviewRequest === job.read.seq && state.view === 'loading' && state.appId === id;
  set({ view: 'loading', previewJob: job, loading: S.previewLoading(state.details?.app.displayName || state.op?.app.displayName || ''), busy: true });
  try {
    const plan = await invoke('preview_plan', { id, read: job.read });
    if (!current()) return;
    set({ view: 'review', plan, preview: true, previewJob: null, op: null, busy: false, loading: null, ...newReview(plan, null) });
    loadBrowserUsage(plan);
  } catch (e) {
    if (current()) set({ view: job.back, previewJob: null, busy: false, loading: null, error: errText(e) });
  }
}

let timer;
// One second of a wait; a quiet run that is still going after 10 minutes says so (UI only, nothing is stopped).
function tickElapsed() {
  const before = state.elapsed;
  const batch = state.batch?.phase === 'running' ? state.batch : null;
  state.elapsed = batch ? batchElapsed(batch.itemStarted) : before + 1;
  const total = $('#batchtotal');
  if (total && batch) total.textContent = fmtElapsed(batchElapsed(batch.started));
  const el = $('#elapsed');
  if (el) el.textContent = fmtElapsed(state.elapsed);
  if (before < QUIET_SLOW_S && state.elapsed >= QUIET_SLOW_S && (state.runQuiet || batch)) render();
}
// Asks Windows for the restore point before anything is begun. A point that was made, or that Windows answered with its earlier one, lets the flow go on; anything
// else asks first (`pointfail`: "Удалить без точки" calls `proceed`, Cancel leaves everything as it was, nothing has begun).
async function ensurePoint(ids, name, back, proceed, batch = false) {
  set({ modal: null, view: 'running', busy: true, runPhase: 'point', runName: name, elapsed: 0, procs: [] });
  timer = setInterval(() => { state.elapsed++; const el = $('#elapsed'); if (el) el.textContent = fmtElapsed(state.elapsed); }, 1000);
  let point = null, error = null;
  try { point = await invoke('restore_point_create', { ids }); } catch (e) { error = errText(e); }
  clearInterval(timer);
  if (point && ['created', 'skipped'].includes(point.outcome)) { set({ runPhase: null }); return true; }
  set({ runPhase: null, view: back, busy: false, modal: 'pointfail', pointFail: { point, error, proceed, batch } });
  return false;
}
async function loadRpStatus() {
  try { set({ rpStatus: await invoke('restore_point_status') }); } catch { set({ rpStatus: null }); }
}

async function startUninstall(noPoint = false) {
  const pkg = !!state.details?.app.package, keep = state.keepData && !state.keepFailed;
  if (!pkg && !noPoint && rpAvail()) {
    rpSave(!!state.rpWant);
    if (state.rpWant && !await ensurePoint([state.appId], state.details.app.displayName, 'card', () => startUninstall(true))) return;
  }
  // the exact quiet command the dialog showed; the core refuses unless the operation stored the same one
  // the package manager's command the dialog showed, when it is the way (a manager's program, or the radio on "through Chocolatey")
  const via = !pkg && mgrRoute() ? state.details.launch.manager.display : null;
  const quiet = !pkg && via == null && state.quietOn && state.details?.launch?.quiet ? state.details.launch.quiet.args : null;
  set({ modal: null, view: 'running', busy: true, elapsed: 0, procs: [], runName: state.details?.app.displayName, runLauncher: !!state.details?.launch?.launcher, runPkg: pkg ? { percent: null, local: !helperOn() } : null, runQuiet: quiet != null || via != null, runMgr: via != null ? state.details.launch.manager.kind : null });
  timer = setInterval(tickElapsed, 1000);
  let op;
  try { op = await invoke('uninstall', pkg ? { id: state.appId, hiddenOk: state.hiddenOk, keepData: keep } : { id: state.appId, hiddenOk: state.hiddenOk, quiet, via }); } catch (e) {
    clearInterval(timer);
    // a program of the folder started meanwhile (a manager's command): back to the dialog with the list
    if (via != null && quietNames(e) != null) { set({ view: 'card', busy: false, runQuiet: false, runMgr: null, modal: 'uninstall', quietRun: quietNames(e).split(', ').filter(Boolean) }); return; }
    // a program of the folder started meanwhile: back to the dialog, which names it and waits for a re-check
    if (quiet != null && quietNames(e) != null) { set({ view: 'card', busy: false, runQuiet: false, modal: 'uninstall', quietOn: true, quietRun: quietNames(e).split(', ').filter(Boolean) }); return; }
    const error = errText(e);
    // a refused keep moved nothing: the next dialog says the data cannot be kept; a running app is looked at again on the card
    set({ view: 'card', busy: false, error, runPkg: null, keepFailed: pkg && /^PKG_KEEP_FAILED/.test(String(e)) ? detailText(String(e).replace(/^PKG_KEEP_FAILED:\s*/, '')) : null });
    if (pkg && /^PKG_RUNNING/.test(String(e))) loadPkgCard(state.appId);
    return;
  }
  clearInterval(timer);
  state.busy = false;
  state.runPkg = null;
  state.runQuiet = false;
  state.runMgr = null;
  await afterNative(op);
}

// The program's uninstaller file is gone: no uninstaller runs; the core makes the operation and the scan looks for what is left (docs/force.md).
async function startLeftovers() {
  const shown = state.details?.uninstallerGone;
  if (!shown) return;
  set({ modal: null, busy: true });
  let op;
  try { op = await invoke('leftovers_only', { id: state.appId, hiddenOk: state.hiddenOk, shown }); } catch (e) { set({ view: 'card', busy: false, error: errText(e) }); return; }
  state.busy = false;
  state.op = op;
  return scanOp(op.id);
}

async function afterNative(op) {
  state.op = op;
  const n = op.native || {};
  // A forced removal's uninstaller was found by path: go on to the leftovers by itself only after a clean exit (spec 3.2).
  const forcedDoubt = !!op.forced && !!op.native && (n.exitCode !== 0 || n.timedOut || n.stoppedByUser);
  if (op.status === 'awaitingReview' && !forcedDoubt) return scanOp(op.id);
  // an exit code of 0 is not news; the failure texts stay as they are
  const o = { next: ['home'], detail: [n.exitCode ? S.exitCode(n.exitCode) + (op.launch?.kind === 'msi' && S.msiCode[n.exitCode] ? ` — ${S.msiCode[n.exitCode]}` : '') : '', detailText(n.launchError), detailText(op.statusDetail)].filter(Boolean).join('\n'),
    raw: [n.launchError, op.statusDetail].map((t) => rawOf(detailText(t))).filter(Boolean).join('\n') };
  if (n.tool?.output) Object.assign(o, { output: n.tool.output, outputName: S.mgrOutput(S.mgrName[n.tool.kind] || ''), dropped: n.tool.dropped });
  const broken = !op.forced; // the program is still installed: a leftover preview and a removal by path are the ways on
  if (isPkgOp(op)) return set({ view: 'outcome', outcome: pkgOutcome(op), op, busy: false });
  if (n.launchError && op.recovery?.native === 'unknown') { o.title = S.batchReason.untracked; o.sub = S.outUntrackedSub; }
  else if (n.launchError && n.stoppedByUser) { o.title = S.batchReason.stoppedBeforeLaunch; }
  else if (n.launchError) { o.title = S.outNotStarted; o.sub = S.outNotStartedSub; if (broken) o.next = ['force', 'preview', 'home']; }
  else if (op.status === 'pendingReboot') { o.title = S.outReboot; o.sub = S.outRebootSub; }
  else if (forcedDoubt) { o.title = n.timedOut ? S.outTimeout : n.stoppedByUser ? S.outRunning : S.forceUnFailed(n.exitCode); o.sub = S.forceUnFailedSub; o.next = ['scan', 'home']; }
  else if (op.launch?.launcher && (op.status === 'running' || !op.native)) { o.title = S.outSteamWait; o.sub = S.outSteamWaitSub; o.next = ['launcherRecheck', 'home']; }
  else if (op.status === 'running') { o.title = n.timedOut ? S.outTimeout : S.outRunning; o.next = ['scan', 'home']; }
  else if (op.status === 'failed') { o.title = S.outStillInstalled; o.sub = S.outStillInstalledSub; if (broken) o.next = ['force', 'preview', 'home']; }
  else o.title = S.opStatus[op.status] || op.status;
  if (!n.launchError && op.status !== 'pendingReboot' && restartStrip(op)) o.sub = [o.sub, S.rebootFinishes(n.restartFinishes)].filter(Boolean).join(' ');
  set({ view: 'outcome', outcome: o, op, busy: false });
}

// The outcome of a package removal that did not end in leftovers to review. Windows' own error text, its code and its log id stay visible; an
// unknown outcome (we stopped waiting, or the process died) is settled by reconcile.
function pkgOutcome(op) {
  const n = op.native || {}, pr = n.package || {};
  const o = { next: ['home'], title: S.opStatus[op.status] || op.status };
  const hex = n.exitCode != null && n.exitCode !== 0 ? `0x${(n.exitCode >>> 0).toString(16).toUpperCase().padStart(8, '0')}` : '';
  if (pkgUnsettled(op) || op.status === 'running') {
    o.title = S.outPkgUnknown; o.sub = S.pkgUnsettled(detailText(op.statusDetail)); o.next = ['recheck', 'home'];
    return o;
  }
  if (op.status === 'pendingReboot') { o.title = S.outReboot; o.sub = S.outRebootSub; return o; }
  if (op.status === 'failed') {
    o.title = S.outPkgFailed; o.sub = S.outPkgFailedSub;
    o.detail = [n.launchError, hex && S.hresult(hex), pr.activityId && S.pkgLog(pr.activityId), detailText(op.statusDetail)].filter(Boolean).join('\n');
  }
  return o;
}

async function scanOp(opId, stay = false, previous = null) {
  const seq = ++reviewRequest;
  // Loading releases the old review. Preserve only explicit vetoes by stable target ID within this review.
  const excluded = state.view === 'review' && state.op?.id === opId && previous === state.plan ? state.review.excluded : undefined;
  set({ view: 'loading', loading: S.scanLoading(state.op?.app.displayName || ''), busy: true });
  try {
    const op = await invoke('scan_leftovers', { opId, ...(previous ? { previousMs: previous.createdMs } : {}) });
    if (seq !== reviewRequest || state.view !== 'loading') return;
    if (op.id !== opId || !op.plan || (previous && (op.plan.appId !== previous.appId || op.plan.createdMs <= previous.createdMs))) throw S.reviewStale;
    set({ view: 'review', op, plan: op.plan, preview: false, busy: false, loading: null, ...newReview(op.plan, op, previous, excluded) });
    loadBrowserUsage(op.plan);
    startMentions(op);
  } catch (e) {
    if (seq !== reviewRequest || state.view !== 'loading') return;
    const still = stay && /^(the program is still installed|the uninstaller has not run yet)$/.test(String(e));
    set({ view: stay ? 'outcome' : state.op ? 'result' : 'list', busy: false, loading: null, error: still ? S.steamStillListed : errText(e) });
  }
}

async function runOp(cmd, args, kind) {
  const prev = state.view, name = state.op.app.displayName;
  set({ busy: true, view: 'working', working: { title: S.workTitle[kind], sub: S.workSub(name, args.ids.length) } });
  try {
    const op = await invoke(cmd, args);
    set({ op, view: 'result', busy: false, closeInfo: null, working: null });
    loadLocks(op);
  } catch (e) { set({ view: prev, busy: false, working: null, error: errText(e) }); }
}

// Restore goes through the items as they were shown (`seen`): the core refuses when the operation changed since, or when a needed folder or key
// is missing from the request. After a refusal the operation is read again so the screen shows what is true, and the error stays.
async function restoreRun(ids) {
  const opId = state.op.id, wasProtected = !!state.op.protected, prev = state.view, items = seen(ids);
  set({ modal: null, rlinks: null, busy: true, view: 'working', working: { title: S.workTitle.restore, sub: S.workSub(state.op.app.displayName, items.length) } });
  try {
    const op = await invoke('restore', { opId, protected: wasProtected, items });
    set({ op, plan: op.plan, view: 'result', busy: false, closeInfo: null, working: null, rsel: null });
    loadLocks(op);
  } catch (e) {
    const error = errText(e);
    try {
      const op = await invoke('load_op', { opId });
      if (op.id !== opId || !!op.protected !== wasProtected) return set({ view: prev, busy: false, working: null, rsel: null, error: S.checkChanged });
      set({ op, plan: op.plan, view: 'result', busy: false, working: null, error });
      loadLocks(op);
    }
    catch { set({ view: prev, busy: false, working: null, error }); }
  }
}
// A preview never calls restore. A requested restore also checks first. Any new dependency needs fresh consent.
async function restoreAsk(ids, preview = false, declined = []) {
  const op = state.op;
  if (state.view !== 'result' || state.busy || state.checking || !ids.length) return;
  const eligible = new Set(restorableNow(op).map((i) => i.candidateId));
  if (ids.some((id) => !eligible.has(id))) return set({ error: S.checkChanged, modal: null, rlinks: null });
  const items = seen(ids), checking = {};
  set({ checking, modal: null, rlinks: null });
  try {
    const result = await invoke('restore_check', { opId: op.id, protected: !!op.protected, items });
    if (state.checking !== checking || state.op !== op) return;
    const check = checkedSelection(op, ids, result);
    if (!check) return set({ checking: null, error: S.checkChanged });
    if (preview || check.rows.some((r) => r.state !== 'ready')) return set({ checking: null, modal: 'restore-check', rlinks: check });
    if (check.needs.length || check.uses.some((l) => !declined.includes(l.to))) return set({ checking: null, modal: 'restore-links', rlinks: check });
    state.checking = null;
    return restoreRun(ids);
  } catch (e) {
    if (state.checking === checking) set({ checking: null, error: errText(e) });
  }
}
function restoreWithLinks(withUses) {
  const { op, ids, needs, uses } = state.rlinks;
  if (state.op !== op) return set({ modal: null, rlinks: null, error: S.checkChanged });
  const optional = uses.map((l) => l.to);
  const all = new Set([...ids, ...needs.map((l) => l.to), ...(withUses ? optional : [])]);
  restoreAsk([...all], false, withUses ? [] : optional);
}
function checkedAction(preview) {
  const c = state.rlinks;
  if (!c || state.op !== c.op) return set({ modal: null, rlinks: null, error: S.checkChanged });
  restoreAsk(preview ? c.ids : c.ready, preview);
}
// Registers the removed package again while Windows still stores it; with the data, the kept folder comes back by swap (docs/store-apps.md, D10).
async function pkgReinstall(withData) {
  const opId = state.op.id;
  set({ modal: null, busy: true, view: 'working', working: { title: S.reinstall, sub: state.op.app.displayName } });
  try {
    const op = await invoke('package_reinstall', { opId, withData });
    set({ op, plan: op.plan, view: 'result', busy: false, working: null, closeInfo: null });
    loadLocks(op);
  } catch (e) {
    const error = errText(e);
    try { const op = await invoke('load_op', { opId }); set({ op, plan: op.plan, view: 'result', busy: false, working: null, error }); loadLocks(op); }
    catch { set({ view: 'result', busy: false, working: null, error }); }
  }
}
const setRsel = (ids, on) => { const s = rselOf(state.op); ids.forEach((id) => (on ? s.add(id) : s.delete(id))); set({ rsel: { opId: state.op.id, protected: !!state.op.protected, items: seen([...s]) } }); };
const restorableIn = (g) => restorableNow(state.op).filter((i) => itemGroup(state.op, i) === g).map((i) => i.candidateId);

// Who holds the files of the locked items. An answer (or an error) that is not the latest request, or is for another operation, is dropped.
let locksSeq = 0;
// An operation of the other store is not looked at: the core refuses while the rights do not match its store (see rightsStrips). One made with
// rights is looked at through the helper once rights are granted.
const otherStore = (op) => (op.protected ? !state.info.elevated && !helperOn() : state.info.elevated && !state.info.sandbox);
// What Windows says about a package operation's family now: whether it is registered again, whether the package is still stored, a Store page, a folder left.
async function loadPkgOp(op) {
  if (!isPkgOp(op)) { if (state.pkgop) set({ pkgop: null }); return; }
  let live = { opId: op.id, options: null, left: null };
  try { live = { opId: op.id, options: await invoke('reinstall_options', { opId: op.id }), left: await invoke('package_left', { opId: op.id }) }; } catch { /* unknown: the strips that need it stay away */ }
  try { live.prov = await invoke('provision_info', { appId: op.app.id }); } catch { /* unknown: no strip */ }
  if (state.op?.id === op.id) set({ pkgop: live });
}
function loadLocks(op) {
  const seq = ++locksSeq;
  loadPkgOp(op);
  if (!op || op.backupDeleted || restoreDone(op) || !op.items.some(lockedPath) || otherStore(op)) { set({ locks: null }); return; }
  set({ locks: { opId: op.id, loading: true } });
  const keep = () => seq === locksSeq && state.op?.id === op.id;
  invoke('lock_holders', { opId: op.id }).then(
    (items) => { if (keep()) set({ locks: { opId: op.id, items } }); },
    (e) => { if (keep()) set({ locks: { opId: op.id, error: errText(e) } }); },
  );
}

// The modal froze the list it showed; the core closes exactly those PIDs, or refuses.
async function closeRetry() {
  const pids = (state.closeList || []).map((h) => h.pid);
  set({ modal: null, view: 'loading', loading: S.closing, busy: true });
  try {
    const r = await invoke('close_and_retry', { opId: state.op.id, pids });
    set({ op: r.op, plan: r.op.plan, view: 'result', busy: false, loading: null, closeInfo: r });
    loadLocks(r.op);
  } catch (e) {
    set({ view: 'result', busy: false, loading: null, error: errText(e) });
    loadLocks(state.op);
  }
}

async function remind(on) {
  try { set({ op: await invoke('remind_after_reboot', { opId: state.op.id, on }) }); } catch (e) { fail(e); }
}

// `unblock` is every ticked row the scan blocked (members of a Chocolatey record are ticked together): the core lifts exactly the blocks shown, bound to this plan.
function applySelected() {
  if (state.view !== 'review' || state.preview || state.busy) return;
  if (state.plan !== state.op?.plan || state.review.index.rows !== state.plan.candidates) return set({ error: S.reviewStale });
  const { ids, unblock, hidden } = reviewNow();
  if (!ids.length || hidden) return;
  return runOp('apply', { opId: state.op.id, ids, planMs: state.plan.createdMs, unblock }, 'apply');
}
// The questions before "Удалить выбранное", in this order: rows that are blocked or deleted without a copy, services and tasks, values put back.
const needsRisky = () => selectedCands().some((c) => isBlocked(c) || c.noCopy);
function afterRisky() {
  const sel = selectedCands();
  if (sel.some((c) => isSystem(c.target))) set({ modal: 'system' });
  else if (sel.some(isRevert)) set({ modal: 'revert' });
  else { set({ modal: null }); applySelected(); }
}

async function traceOpen() {
  invoke('trace_cancel').catch(() => {});
  set({ view: 'trace', trace: { phase: 'pick', picked: null }, popover: false });
}

async function tracePick() {
  set({ busy: true });
  try {
    const picked = await invoke('pick_installer', { title: S.tracePickTitle, filter: S.traceFilter });
    set({ busy: false, trace: { ...state.trace, picked } });
  } catch (e) { traceFail(e); }
}

function traceFail(e) {
  clearInterval(timer);
  invoke('trace_cancel').catch(() => {});
  set({ view: 'trace', trace: { phase: 'pick', picked: null }, busy: false, error: errText(e) });
}

async function traceBegin() {
  set({ busy: true, trace: { ...state.trace, phase: 'before' } });
  try { await invoke('trace_begin'); } catch (e) { return traceFail(e); }
  set({ elapsed: 0, procs: [], trace: { ...state.trace, phase: 'running' } });
  timer = setInterval(() => { state.elapsed++; const el = $('#elapsed'); if (el) el.textContent = fmtElapsed(state.elapsed); }, 1000);
  let run;
  try { run = await invoke('trace_install'); } catch (e) { return traceFail(e); }
  clearInterval(timer);
  set({ busy: false, trace: { ...state.trace, phase: 'launch', run } });
}

async function traceDone() {
  set({ busy: true, trace: { ...state.trace, phase: 'after' } });
  let summary;
  try { summary = await invoke('trace_finish'); } catch (e) { return traceFail(e); }
  set({ busy: false, trace: { ...state.trace, phase: 'done', summary } });
  loadApps();
}

// The path is read from the field: UI Automation may set its value without an input event.
async function whoFind() {
  const w = state.who;
  const path = $('#whopath')?.value ?? w.path;
  set({ who: { ...w, path, busy: true, error: null } });
  try {
    const report = await invoke('who_find', { path });
    set({ who: { ...state.who, path, report, error: null, busy: false } });
  } catch (e) { set({ who: { ...state.who, path, report: null, error: e, busy: false } }); }
}

async function whoCopy() {
  const hash = state.who?.report?.facts?.sha256;
  if (!hash) return;
  try {
    await navigator.clipboard.writeText(hash);
    set({ toast: { text: S.whoCopied } });
  } catch {
    set({ toast: { text: S.whoCopyManual } });
    const el = $('#whohash');
    if (el) { el.focus(); el.select(); }
  }
}

async function whoExport() {
  try { const path = await invoke('who_export'); set({ toast: { text: path, path } }); } catch (e) { fail(e); }
}

// The program list as it is shown (filter, search, hidden entries only when shown). CSV: `;` (the separator Excel expects with Russian regional
// settings), every cell quoted, a cell that starts like a formula (= + - @ tab CR) gets a leading apostrophe. HTML: one self-contained escaped table.
function exportRows() {
  const src = (a) => a.hidden ? S.exportSource.hidden : a.package ? (a.package.signature === 'store' ? S.exportSource.store : S.exportSource.msix) : S.exportSource.program;
  return filtered().map((a) => [a.displayName, a.publisher, a.displayVersion, src(a), longYmd(a.installDate), sizeBytes(a), a.perUser ? S.onlyMe : S.forAll,
    a.package ? a.package.installedPath : a.installLocation].map((v) => (v == null ? '' : String(v))));
}
const csvCell = (v) => `"${(/^[=+\-@\t\r]/.test(v) ? `'${v}` : v).replace(/"/g, '""')}"`;
const exportCsvText = (rows) => [S.exportCols, ...rows].map((r) => r.map(csvCell).join(';')).join('\r\n') + '\r\n';
function exportHtmlText(rows) {
  const title = esc(S.exportTitle(rows.length, new Date().toLocaleString('ru-RU')));
  const tr = (r, tag) => `<tr>${r.map((v) => `<${tag}>${esc(v)}</${tag}>`).join('')}</tr>`;
  return `<!DOCTYPE html><html lang="ru"><head><meta charset="utf-8"><title>${title}</title><style>body{font:14px "Segoe UI",sans-serif;margin:24px}`
    + 'table{border-collapse:collapse}th,td{border:1px solid #ccc;padding:4px 8px;text-align:left;vertical-align:top}th{background:#f3f3f3}</style></head>'
    + `<body><h1>${title}</h1><table>${tr(S.exportCols, 'th')}${rows.map((r) => tr(r, 'td')).join('')}</table></body></html>\n`;
}
async function exportList(format) {
  const rows = exportRows();
  try {
    const path = await invoke('export_list', { format, text: format === 'csv' ? exportCsvText(rows) : exportHtmlText(rows) });
    set({ menu: false, toast: { text: path, path } });
  } catch (e) { fail(e); }
}

// An explicit export can finish after navigation. Never start the same export twice or redirect a later screen on error.
const exporting = new WeakSet();
async function exportJson() {
  const screen = state.view, preview = screen === 'review' && state.preview, snapshot = preview ? state.plan : state.op;
  if (!snapshot || exporting.has(snapshot)) return;
  exporting.add(snapshot);
  const current = () => state.view === screen && (preview ? state.preview && state.plan === snapshot : state.op === snapshot);
  try {
    const path = preview ? await invoke('export_plan', { id: state.appId }) : await invoke('export_report', { opId: snapshot.id });
    if (current()) set({ toast: { text: path, path } });
  } catch (e) { if (current()) fail(e); }
  finally { exporting.delete(snapshot); }
}

function reviewTick(choice, yes) {
  for (const { id } of choice) {
    if (yes) {
      state.review.excluded.delete(id);
      state.selected.add(id);
    } else {
      state.review.excluded.add(id);
      state.selected.delete(id);
    }
  }
}
function redrawChoice() {
  const old = document.activeElement?.closest?.('#revlist .card')?.querySelector('.group-toggle')?.dataset.group;
  render();
  // An unchecked row may have left the filtered set. Keep keyboard focus in the review.
  if (old && document.activeElement === document.body) {
    ($(`#revlist .group-toggle[data-group="${CSS.escape(old)}"]`) || $('#revlist .group-toggle') || $('#rfilter'))?.focus();
  }
  announce([$('#bar .tot')?.textContent, $('#bar .risk')?.textContent].filter(Boolean).join('. '));
}
function toggleGroup(g, select = false) {
  if (state.preview || !GROUPS.includes(g)) return;
  const choices = inReviewGroup(reviewNow().visible, g).filter(groupable);
  const yes = select || !choices.every(choiceChecked);
  for (const choice of choices) reviewTick(choice, yes);
  redrawChoice();
}
function reviewFilter(query, filter, focus = false) {
  Object.assign(state.review, { query, filter, collapsed: new Set() });
  render();
  if (focus) {
    const field = filter === 'selected' ? $('#rfilter') : $('#rq');
    field?.focus({ preventScroll: true });
    $('#review-tools')?.scrollIntoView({ block: 'start' });
  }
  announce($('#review-found')?.textContent || S.reviewTotal(state.review.index.choices.length));
}

let openSeq = 0; // only the latest open of an operation is shown
function historyTransition() {
  const pending = beginTransition(), seq = ++openSeq;
  return () => pending() && seq === openSeq && inHistory();
}
const snapshotsTool = createSnapshotTool({ state, set, leave, $, invoke, esc, ic, errText, strip, dialogHtml, S });
const programViews = createProgramViews({ state, set, $, esc, ic, S, sizeBytes, apply: applyFilters });
let reportSequence = 0;
const reportTools = { state, set, leave, invoke, readKey: () => readKey(++reportSequence), $, esc, ic, strip, loadingBlock, S };
const diagnosticsTool = createDiagnosticTool(reportTools);
const epicReport = createEpicReport({ state, set, leave, invoke, readKey, $, esc, ic, loadingBlock, S });
const startupHistory = createStartupHistory({ ...reportTools, loadStartup, fmtDate, dialogHtml, helperOn, grantBtn, visRaw, savePreview: diagnosticsTool.savePreview });
views.startupHistory = startupHistory.view;
views.diagnostics = diagnosticsTool.view;
views.epic = epicReport.view;
views.snapshots = snapshotsTool.view;

const actions = {
  ...snapshotsTool.actions,
  ...programViews.actions,
  ...diagnosticsTool.actions,
  ...epicReport.actions,
  ...startupHistory.actions,
  'win-min': () => appWindow.minimize(),
  'win-max': () => appWindow.toggleMaximize(),
  'win-close': () => appWindow.close(),
  settings: () => { state.menuError = ''; set({ popover: state.popover === 'settings' ? false : 'settings', menu: false }); if (state.popover === 'settings') bkOpened(); },
  look: () => set({ popover: state.popover === 'look' ? false : 'look', menu: false }),
  'look-close': () => set({ popover: false }),
  'look-from-settings': () => set({ popover: 'look' }),
  'bk-save': () => { if (state.bk) bkAskOrRun({ autoDelete: bkCurrent().autoDelete, days: bkCurrent().days }, bkTargets(state.bk)); },
  // the other store takes this window's own stored value (the protected file is the one that kept it longer)
  'bk-sync': () => { const v = bkValue(state.bk.own); bkAskOrRun({ autoDelete: v.autoDelete, days: v.days }, ['other']); },
  'bk-history': () => { if (!leave()) return; set({ tab: 'history', view: 'list' }); loadHistory(); },
  'menu-fix': () => menuSet(true),
  'menu-off': () => menuSet(false),
  'bk-confirm-go': () => { const a = state.bkAsk; set({ modal: null, bkAsk: null }); if (a) bkRun(a.want, a.targets, true); },
  reload: loadApps,
  source: (el) => { state.filters.source = el.dataset.source; topList(); dropStale(); set({ menu: false }); $('#srcmenu')?.focus(); },
  'pkg-recheck': () => loadPkgCard(state.appId),
  'pkg-reconcile': async () => {
    set({ busy: true });
    try {
      const op = await invoke('package_reconcile', { opId: state.op.id });
      set({ busy: false });
      if (state.view === 'outcome') await afterNative(op); else { set({ op, plan: op.plan }); loadLocks(op); }
    } catch (e) { fail(e); }
  },
  'pkg-reinstall-ask': () => set({ modal: 'reinstall' }),
  'prov-ask': (el) => provAsk(el.dataset.id),
  'prov-ask-op': () => provAsk(state.op.app.id),
  'prov-go': () => provRun(),
  'prov-loss-ok': (el) => { state.prov.lossOk = el.checked; $('#mrun').disabled = provGoOff(); },
  'prov-hidden-ok': (el) => { state.prov.hiddenOk = el.checked; $('#mrun').disabled = provGoOff(); },
  'prov-undo-ask': () => set({ modal: 'prov-undo' }),
  'prov-undo-go': () => provUndo(),
  'prov-reconcile': async () => {
    set({ busy: true });
    try { await showProv(await invoke('provision_reconcile', { opId: state.op.id })); } catch (e) { fail(e); }
  },
  'pkg-reinstall-data': () => pkgReinstall(true),
  'pkg-reinstall-only': () => pkgReinstall(false),
  'pkg-restore-data': () => { const i = state.op.items.find((x) => pkgDataItem(state.op, x) && !x.restore); if (i) restoreAsk([i.candidateId]); },
  'pkg-open-store': () => invoke('open_store_page', { opId: state.op.id }).catch(fail),
  'pkg-copy-uri': async () => {
    const u = (state.view === 'result' ? state.op : state.details)?.app.package?.installerUri;
    if (!u) return;
    try { await navigator.clipboard.writeText(u); set({ toast: { text: S.copied } }); } catch { set({ toast: { text: S.copyManual } }); }
  },
  home: () => state.view === 'result' && fromHistory(state.op) ? actions['history-back']()
    : set({ ...leaveCurrent(), view: 'list', tab: 'programs', popover: false, fromHistory: null }),
  tab: (el) => {
    const tab = el.dataset.tab;
    if (!leave()) return;
    set({ tab, view: 'list' });
    if (tab === 'history') loadHistory(); if (tab === 'startup') loadStartup(); if (tab === 'browser') loadBrowser();
  },
  stoggle: (el) => startupToggle(el.dataset.id),
  sro: () => {},
  bro: () => {},
  bgroup: (el) => { const g = el.dataset.group, c = new Set(state.bclosed); if (c.has(g)) c.delete(g); else c.add(g); set({ bclosed: c }); },
  'browser-reload': () => loadBrowser(),
  'browser-open': (el) => browserOpen(el.dataset.browser, el.dataset.profile, el.dataset.id, el.dataset.name),
  'browser-sources': (el) => {
    const breport = bReports[Number(el.dataset.index)];
    if (breport && breport.x.id === el.dataset.id) set({ modal: 'browser-sources', breport });
  },
  'browser-del-ask': (el) => bDelOpen(el.dataset.id),
  'browser-del-go': () => browserDelete(),
  'bdel-tick': (el) => { const n = new Set(state.bdel); if (el.checked) n.add(el.dataset.id); else n.delete(el.dataset.id); set({ bdel: n }); },
  sgroup: (el) => { const g = el.dataset.group, c = new Set(state.sclosed); if (c.has(g)) c.delete(g); else c.add(g); set({ sclosed: c }); },
  'show-system': (el) => set({ sshowSystem: el.checked }),
  'startup-reload': () => loadStartup(),
  'startup-del-ask': () => sDelOpen(),
  'startup-del-go': () => startupDelete(),
  'sdel-tick': (el) => { const n = new Set(state.sdel); if (el.checked) n.add(el.dataset.id); else n.delete(el.dataset.id); set({ sdel: n }); },
  'startup-svc-go': () => { const a = state.sask; set({ modal: null, sask: null }); startupBound(a, false, true); },
  'startup-undo': () => startupBound(state.toast?.undo),
  'startup-retry': () => startupBound(state.sdenied, true),
  open: (el) => openCard(el.dataset.id),
  'winget-load': () => loadWinget(),
  'upgrade-open': () => upgradeOpen(),
  'upgrade-go': () => upgradeRun(),
  'via-set': (el) => { set({ viaMgr: el.dataset.via === 'mgr', quietOn: false, quietRun: null }); if (el.dataset.via === 'mgr') quietCheck(); },
  'open-upgrade': async (el) => {
    const current = historyTransition();
    try {
      const up = await invoke('upgrade_record', { id: el.dataset.id });
      if (current()) upgradeOutcome(up);
    } catch (e) { if (current()) fail(e); }
  },
  'history-date': () => {
    const { id, protected: protectedStore } = state.op;
    if (!leave()) return;
    set({ view: 'list', tab: 'history', hquery: id, hfilter: 'all', hstore: protectedStore ? 'protected' : 'user' });
    loadHistory();
  },
  'history-program': () => {
    const query = state.op.app.displayName;
    if (!leave()) return;
    topList();
    set({ view: 'list', tab: 'programs', filters: { ...defaultFilters(), query }, fromHistory: null, rsel: null, rlinks: null });
    loadApps();
  },
  'history-refresh': () => loadHistory(),
  'history-reset': () => { ++openSeq; set({ hquery: '', hfilter: 'all', hstore: 'all' }); $('#hq')?.focus(); },
  'history-back': () => { set({ view: 'list', tab: 'history', rsel: null, rlinks: null, menu: false }); loadHistory(); },
  'open-op': async (el) => {
    const current = historyTransition(), id = el.dataset.id, expected = el.dataset.protected === 'true';
    try {
      const op = await invoke('load_op', { opId: id });
      if (!current()) return;
      if (op.id !== id || !!op.protected !== expected) return set({ error: S.checkChanged });
      if (isProvOp(op)) await showProv(op, current);
      else {
        const fromHistory = { id, protected: expected, top: $('#main').scrollTop, snapshot: op };
        set({ op, plan: op.plan, view: 'result', fromHistory, closeInfo: null, rsel: null, rlinks: null, locks: null });
        loadLocks(op);
      }
    } catch (e) { if (current()) fail(e); }
  },
  folder: (el) => invoke('open_in_explorer', { path: el.dataset.path }).catch(() => {}),
  grant: async () => {
    set({ helper: { state: 'starting' } });
    try { set({ helper: await invoke('helper_start') }); } catch (e) { set({ helper: { state: 'failed', error: String(e) } }); }
    // the dialog of a provisioned package needs the helper's facts (who has the app): read them again once the rights are there
    if (state.modal === 'provision' && helperOn()) { try { set({ prov: { ...state.prov, facts: await invoke('provision_info', { appId: state.prov.appId }), lossOk: false } }); } catch { /* the dialog keeps its facts and the go button stays off */ } }
  },
  drop: () => invoke('helper_stop').then((h) => set({ helper: h })).catch(fail),
  preview: () => doPreview(),
  'preview-cancel': () => cancelPreview(),
  'trace-open': () => { if (leave()) traceOpen(); },
  'export-csv': () => exportList('csv'),
  'export-html': () => exportList('html'),
  'trace-pick': () => tracePick(),
  'trace-begin': () => traceBegin(),
  'trace-done': () => traceDone(),
  'trace-cancel': () => set({ ...leaveCurrent(), view: 'list', tab: 'programs' }),
  'trace-open-app': (el) => openCard(el.dataset.id, null, true),
  'force-open': () => { if (leave()) set({ view: 'force', force: { phase: 'pick' } }); },
  // a new window search ends the note of the previous answer on the selected program
  'finder-pick': () => { if (leave()) { state.cardFinder = null; finderPick(); } },
  'finder-list': () => { if (leave()) { state.cardFinder = null; finderList(); } },
  'finder-cancel': () => finderIdle(),
  'finder-file': () => finderMap('finder_file', '', { title: S.finderFileTitle, filter: S.forceFilter }),
  'finder-review': () => {
    const reply = state.finder?.reply;
    if (state.busy || reply?.answer.type !== 'unlisted') return;
    set({ busy: true });
    finderUnlisted(reply);
  },
  'finder-row': async (el) => {
    const row = state.finder?.rows?.find((r) => String(r.index) === el.dataset.id && String(r.generation) === el.dataset.generation);
    if (!row || state.busy) return;
    set({ busy: true });
    try { await invoke('finder_window', { index: row.index, generation: row.generation }); } catch (e) { finderError(e); return; }
    await finderMap('finder_resolve', row.name);
  },
  'finder-app': (el) => {
    const a = state.finder?.reply?.answer, app = a?.apps?.find((x) => x.id === el.dataset.id);
    if (!app || state.busy) return;
    state.finder = null;
    openCard(app.id, { ...app, facts: a.facts, several: true }, true);
  },
  'finder-who': () => { const exe = state.finder.reply.answer.facts.exe; set({ view: 'who', finder: null, who: { path: exe || '', report: null, error: null, busy: false } }); },
  'finder-search': () => { const stem = finderStem(state.finder.reply.answer.facts); revealInList(); state.filters.query = stem; set({ view: 'list', tab: 'programs', finder: null }); },
  'force-pick-file': () => forcePick(false),
  'force-pick-folder': () => forcePick(true),
  'force-un': (el) => { state.force.un = Number(el.dataset.i); render(); },
  'force-go': () => forceRun(),
  'force-other': () => set({ force: { phase: 'pick' } }),
  'force-open-app': (el) => openCard(el.dataset.id, null, true),
  'force-cancel': () => set({ ...leaveCurrent(), view: 'list', tab: 'programs' }),
  'who-open': () => { if (leave()) set({ view: 'who', who: state.who || { path: '', report: null, error: null, busy: false } }); },
  'orph-open': () => { if (!leave()) return; const fresh = !state.orph; set({ view: 'orphans', orph: state.orph || orphIdle() }); if (fresh) orphFind(); },
  'orph-again': () => { if (!state.orph?.busy) orphFind(); },
  'orph-cancel': () => orphCancel(),
  'orph-export': () => orphExport(),
  'orph-group': (el) => { const c = new Set(state.orph.closed); if (c.has(el.dataset.group)) c.delete(el.dataset.group); else c.add(el.dataset.group); set({ orph: { ...state.orph, closed: c } }); },
  'orph-reason': (el) => { const c = new Set(state.orph.reasons); if (c.has(el.dataset.reason)) c.delete(el.dataset.reason); else c.add(el.dataset.reason); set({ orph: { ...state.orph, reasons: c } }); },
  'orph-who': (el) => set({ view: 'who', who: { path: el.dataset.path || '', report: null, error: null, busy: false } }),
  'who-find': () => whoFind(),
  'who-copy': () => whoCopy(),
  'who-export': () => whoExport(),
  'preview-run': () => { set({ view: 'card', preview: false }); openUninstall(); },
  'back-card': () => (state.details?.app.id === state.appId ? set({ view: 'card', preview: false }) : openCard(state.appId)),
  'card-retry': () => openCard(state.appId, state.cardFinder),
  'tech-toggle': () => set({ techOpen: !state.techOpen }),
  'reset-filters': () => { applyFilters(defaultFilters()); $('#q')?.focus(); },
  'outcome-preview': () => { state.appId = state.op.app.id; doPreview(); },
  'outcome-force': (el) => forceFromOp(el.dataset.op || state.op.id),
  confirm: () => openUninstall(),
  'show-hidden': (el) => { state.showHidden = el.checked; return loadApps(); },
  'hidden-ok': (el) => { state.hiddenOk = el.checked; $('#mrun').disabled = state.details?.app.package ? pkgGoOff(state.details) : runOff(state.details); },
  'quiet-on': (el) => { set({ quietOn: el.checked, quietRun: null }); if (el.checked) quietCheck(); },
  'quiet-recheck': () => quietCheck(),
  'keep-data': (el) => { state.keepData = el.checked; const w = $('#keepoff'); if (w) w.hidden = el.checked; },
  'keep-ack': (el) => { state.keepAck = el.checked; $('#mrun').disabled = pkgGoOff(state.details); },
  'shared-import': () => sharedImport(false),
  'shared-import-replace': () => { set({ shAsk: null }); sharedImport(true); },
  'shared-ask-no': () => set({ shAsk: null }),
  'shared-remove': (el) => { invoke('shared_remove', { id: el.dataset.id }).then(() => { state.sh = null; set({ toast: { text: S.sharedRemoved } }); }).catch((e) => set({ error: sharedErr(e) })); },
  'shared-export-open': (el) => sharedExportOpen(el.dataset.id),
  'shx-tick': (el) => { const n = new Set(state.shx.ticked); if (el.checked) n.add(el.dataset.id); else n.delete(el.dataset.id); set({ shx: { ...state.shx, ticked: n } }); },
  'shared-export-go': () => sharedExportGo(),
  'modal-cancel': () => set({ modal: null, rlinks: null }),
  'modal-cancel-overlay': (el, e) => { if (e.target === el) set({ modal: null, rlinks: null }); },
  'modal-run': () => startUninstall(),
  'modal-leftovers': () => startLeftovers(),
  'iw-tick': (el) => {
    const w = state.iw, t = new Set(w?.ticked);
    if (!w) return;
    if (el.checked) t.add(el.dataset.id); else t.delete(el.dataset.id);
    set({ iw: { ...w, ticked: (w.data?.mates || []).map((m) => m.appId).filter((id) => t.has(id)) } });
  },
  // the target first, then the ticked programs: the batch confirmation shows every command, the order, the quiet and restore-point choices
  'iw-go': () => { const ids = [state.appId, ...state.iw.ticked]; state.modal = null; batchPrepare(ids); },
  'iw-after-go': () => { const ids = state.iw.ticked.slice(); if (ids.length) batchPrepare(ids); },
  'rp-want': (el) => { state.rpWant = el.checked; },
  'batch-rp-want': (el) => { state.batch.rpWant = el.checked; },
  'point-go': () => { const f = state.pointFail; set({ modal: null, pointFail: null }); f?.proceed(); },
  'stop-wait': () => state.batch?.phase === 'running' ? requestBatchStop(false) : invoke('stop_waiting'),
  expand: (el, e) => {
    if (e.target.closest('input')) return;
    const g = el.dataset.group;
    const flags = GROUPS.includes(g) && state.view === 'review' && filteringReview() ? state.review.collapsed : state.expanded;
    if (flags.has(g)) flags.delete(g); else flags.add(g);
    render();
  },
  'mention-group': (el) => { const id = el.dataset.id; if (state.mopen.has(id)) state.mopen.delete(id); else state.mopen.add(id); render(); },
  'mention-row': (el) => { const id = el.dataset.id; if (state.mopen.has(id)) state.mopen.delete(id); else state.mopen.add(id); render(); },
  'mention-again': () => startMentions(state.op, true),
  'mention-export': () => saveMentions(),
  toggle: (el) => {
    const choice = state.review.index.byId.get(el.dataset.id);
    if (!choice || state.preview || !choice.every(tickable)) return;
    reviewTick(choice, el.checked);
    redrawChoice();
  },
  reason: (el) => {
    const id = el.dataset.id, open = state.review.reasons;
    if (open.has(id)) open.delete(id); else open.add(id);
    render();
  },
  'summary-info': () => { state.review.summaryOpen = !state.review.summaryOpen; render(); },
  'review-changes': () => { state.review.changesOpen = !state.review.changesOpen; render(); },
  'review-reset': () => reviewFilter('', 'all', true),
  'selected-only': () => reviewFilter('', 'selected', true),
  'toggle-group': (el) => toggleGroup(el.dataset.group),
  'export-json': () => exportJson(),
  'export-report': () => exportJson(),
  'scan-op': () => scanOp(state.op.id, false, ['review', 'result'].includes(state.view) ? state.op.plan : null),
  // Steam may still be deleting: the same search as "scan-op", but a game still in the library keeps this screen and says so (the core refuses the search).
  'launcher-recheck': () => scanOp(state.op.id, true),
  apply: () => {
    if (reviewNow().hidden) return actions['selected-only']();
    if (needsRisky()) set({ modal: 'risky' }); else afterRisky();
  },
  'modal-risky-go': () => afterRisky(),
  'modal-system-go': () => { if (selectedCands().some(isRevert)) set({ modal: 'revert' }); else { set({ modal: null }); applySelected(); } },
  'modal-revert-go': () => { set({ modal: null }); applySelected(); },
  'close-ask': () => set({ modal: 'close', closeList: uniqueHolders(state.locks.items) }),
  'modal-close-go': () => closeRetry(),
  'purge-ask': () => set({ modal: 'purge' }),
  // A failed purge leaves the operation marked: read it again so the unfinished state shows, and keep the error.
  'modal-purge-go': async () => {
    const opId = state.op.id;
    set({ modal: null, busy: true, error: null });
    try {
      const op = await invoke('purge_backup', { opId });
      set({ op, plan: op.plan, view: 'result', busy: false, closeInfo: null }); loadLocks(op);
    } catch (e) {
      const error = errText(e);
      try { const op = await invoke('load_op', { opId }); set({ op, plan: op.plan, view: 'result', busy: false, error }); loadLocks(op); }
      catch { set({ busy: false, error }); }
    }
  },
  'remind-on': () => remind(true),
  'remind-off': () => remind(false),
  'continue-later': () => set({ contHidden: true }),
  'continue-off': () => {
    const first = state.continuations[0];
    invoke('remind_after_reboot', { opId: first.id, on: false }).then(() => set({ continuations: state.continuations.slice(1) })).catch(fail);
  },
  'continue-op': () => {
    const [op, ...rest] = state.continuations;
    if (op.status === 'pendingReboot' && !op.items.length) { set({ continuations: rest, op }); scanOp(op.id); }
    else { set({ continuations: rest, op, plan: op.plan, view: 'result', closeInfo: null }); loadLocks(op); }
  },
  restore: () => restoreAsk(restorableNow(state.op).map((i) => i.candidateId)),
  'restore-check': () => {
    const sel = rselOf(state.op);
    restoreAsk(sel.size ? [...sel] : restorableNow(state.op).map((i) => i.candidateId), true);
  },
  'restore-recheck': () => checkedAction(true),
  'restore-checked': () => checkedAction(false),
  'restore-sel': () => restoreAsk([...rselOf(state.op)]),
  'restore-resume': () => restoreAsk(interrupted(state.op).filter((i) => !pkgWaits(state.op, i)).map((i) => i.candidateId)),
  'rlinks-all': () => restoreWithLinks(true),
  'rlinks-only': () => restoreWithLinks(false),
  rtoggle: (el) => setRsel([el.dataset.id], el.checked),
  'rtoggle-group': (el) => { const ids = restorableIn(el.dataset.group), all = ids.every((id) => rselOf(state.op).has(id)); setRsel(ids, !all); },
  retry: () => runOp('apply', { opId: state.op.id, ids: retryable(state.op).map((i) => i.candidateId), planMs: state.op.plan.createdMs, unblock: [] }, 'retry'), // the record carries a lift of this plan
  sort: (el) => {
    const key = el.dataset.key;
    const dir = state.sort.key === key ? (state.sort.dir === 'asc' ? 'desc' : 'asc') : key === 'name' ? 'asc' : 'desc';
    try { localStorage.setItem(SORT_KEY, JSON.stringify({ key, dir })); } catch { /* the order lasts until the window closes */ }
    topList();
    set({ sort: { key, dir }, menu: false });
    $('#sortmenu')?.focus();
  },
  'dismiss-error': () => set({ error: null }),
  'toast-close': () => set({ toast: null }),
  'retention-ok': () => set({ retention: null }),
  'check-update': () => checkUpdate('settings'),
  'update-refresh': () => checkUpdate('retry'),
  'update-later': () => {
    if (state.updating || state.modal) return;
    cancelUpdate(state.update?.read || pendingUpdate?.read);
    set({ update: null, updateNotice: '' });
    focusHeading();
  },
  'update-review': (el) => {
    if (!state.update || state.updating || state.modal || state.busy || el !== $('[data-act=update-review]')) return;
    el.focus();
    set({ modal: 'update-offer', updateReview: state.update, updateNotice: '', popover: false });
  },
  'update-confirm': (el) => installUpdate(el),
  'pick-start': () => {
    set({ pick: new Set() });
    ($('#list [tabindex="0"]') || $('#q'))?.focus();
  },
  'more-menu': () => { if (!canNav()) return; set({ menu: state.menu === 'tools' ? false : 'tools' }); (state.menu ? $('#toolsmenu .menuitem:not(:disabled)') : $('#moremenu'))?.focus(); },
  'res-menu': () => { set({ menu: state.menu === 'result' ? false : 'result' }); (state.menu ? $('#resmenu .menuitem') : $('[data-act="res-menu"]'))?.focus(); },
  'source-menu': () => { set({ menu: state.menu === 'source' ? false : 'source' }); (state.menu ? $('#srcmenulist [aria-checked=true]') || $('#srcmenulist .menuitem') : $('#srcmenu'))?.focus(); },
  'sort-menu': () => { set({ menu: state.menu === 'sort' ? false : 'sort' }); (state.menu ? $('#sortmenulist [aria-checked=true]') || $('#sortmenulist .menuitem') : $('#sortmenu'))?.focus(); },
  'pick-cancel': () => {
    const id = document.activeElement?.closest('#list [data-id]')?.dataset.id;
    set({ pick: null });
    if (document.activeElement === document.body) {
      const row = id && $(`#list [data-act="open"][data-id="${CSS.escape(id)}"]`);
      (row || $('[data-act="pick-start"]'))?.focus();
    }
  },
  pick: (el) => { if (el.checked) state.pick.add(el.dataset.id); else state.pick.delete(el.dataset.id); render(); },
  'batch-prepare': () => batchPrepare([...state.pick]),
  'batch-move': (el) => batchMove(el.dataset.id, +el.dataset.dir),
  'batch-back': () => {
    if (state.busy) return;
    if (state.batch?.origin) showBatchSummary(state.batch.origin);
    else set({ ...leaveCurrent(), view: 'list', tab: 'programs' });
  },
  'batch-refresh': () => batchPrepare(state.batch.entries.map((e) => e.appId), state.batch.managers, state.batch),
  'batch-hidden-ok': (el) => { state.batch.hiddenOk = el.checked; render(); },
  'batch-quiet': (el) => { state.batch.quiet = el.checked; render(); },
  'batch-mgr': (el) => batchPrepare(state.batch.entries.map((e) => e.appId), el.checked, state.batch),
  'batch-keep-data': (el) => { state.batch.keepData = el.checked; render(); },
  'batch-run': () => batchRun(),
  'batch-stop-after': () => requestBatchStop(true),
  'batch-show': () => showBatchSummary(state.batch.record),
  'batch-recheck': () => showBatchSummary(state.batch.record),
  'batch-home': () => { if (!state.busy) set({ ...leaveCurrent(), view: 'list', tab: 'programs' }); },
  'batch-open': async (el) => {
    const b = state.batch, opId = el.dataset.id;
    if (state.busy || !b?.summary?.items.some((it) => it.opId === opId && it.canOpen)) return;
    const seq = ++openSeq, current = () => seq === openSeq && state.view === 'batch' && state.batch === b;
    let op;
    try { op = await invoke('batch_operation', { id: b.record.id, opId }); }
    catch { if (current()) showBatchSummary(b.record, S.batchOpMissing); return; }
    if (!current()) return;
    if (op?.id !== opId) { showBatchSummary(b.record, S.batchOpMissing); return; }
    if (op.items.length && op.status !== 'awaitingReview') { set({ op, plan: op.plan, view: 'result', closeInfo: null }); loadLocks(op); } else afterNative(op);
  },
  'batch-continue': () => {
    const b = state.batch;
    if (!b?.summary?.canContinue || state.busy) return;
    const ids = b.summary.items.filter((i) => i.state === 'notStarted').map((i) => i.appId);
    batchPrepare(ids, false, null, b.record);
  },
  'batch-int-show': () => { if (state.batchInterrupted.length && !state.busy) showBatchSummary(state.batchInterrupted[0]); },
  'batch-int-close': async () => {
    const first = state.batchInterrupted[0];
    if (!first || state.busy) return;
    ++interruptedRequest;
    set({ busy: true });
    try {
      await invoke('batch_close', { id: first.id });
      set({ busy: false, batchInterrupted: state.batchInterrupted.filter((r) => r.id !== first.id) });
    } catch (e) { fail(e); }
  },
};

let updateRequest = 0, pendingUpdate = null;
const currentUpdateRead = read => read.page === state.info.readPage && read.seq === updateRequest;

function cancelUpdate(read) {
  if (!read || !currentUpdateRead(read)) return;
  ++updateRequest;
  pendingUpdate = null;
  invoke('update_cancel', { read }).catch(() => {});
}

function updateBlocker() {
  if (state.info.portable) return 'portable';
  if (helperOn() || state.helper.state === 'starting') return 'helper';
  if (state.runPhase === 'point') return 'restorePoint';
  if (state.batch?.phase === 'running') return 'batch';
  if (state.view === 'trace' && !['pick', 'done'].includes(state.trace?.phase)) return 'trace';
  if ((state.busy && !state.updating) || state.sbusy || state.bbusy || state.bkBusy || state.menuBusy || state.previewJob || state.op?.status === 'running') return 'operation';
  return null;
}

function updateView() {
  return reviewUpdateOffer(state.updateReview, state.update, readKey(updateRequest), updateBlocker());
}

async function checkUpdate(source) {
  const manual = source === 'settings', retry = source === 'retry';
  if (state.updating || state.updateLocked || state.modal || state.info.portable || (retry && pendingUpdate)) return;
  const read = readKey(++updateRequest);
  pendingUpdate = { read, source };
  if (manual) set({ update: null, updateNotice: '', updateMessage: S.updateChecking });
  else if (retry) set({ update: null, updateNotice: state.updateNotice || S.updateChecking });
  let data, failed = false;
  try {
    data = await invoke('update_check', { read });
  } catch {
    failed = true;
  } finally {
    // Successful manual checks close Settings below. Only an abandoned request needs cancellation.
    if (pendingUpdate?.read === read) pendingUpdate = null;
  }
  if (!currentUpdateRead(read)) return;
  if (failed) {
    if (manual) set({ updateMessage: S.updateCheckFailed });
    else if (retry) set({ updateNotice: S.updateCheckFailed });
    return;
  }
  const update = prepareUpdateOffer(data, read);
  if (!update) {
    if (manual) set({ updateMessage: S.upToDate });
    else if (retry) set({ updateNotice: S.errors.UPDATE_WITHDRAWN });
    return;
  }
  const focus = manual || document.activeElement?.dataset.act === 'update-refresh';
  const updateNotice = state.updateNotice === S.errors.UPDATE_CHANGED ? state.updateNotice : '';
  set({ update, updateNotice, ...(manual ? { updateMessage: '', popover: false } : {}) });
  if (focus) $('[data-act=update-review]')?.focus();
}

function paintUpdate(progress) {
  const panel = $('.update-progress');
  if (panel.dataset.phase !== progress.phase) {
    panel.dataset.phase = progress.phase;
    $('#update-phase').textContent = progress.errorCode ? S.updateReason(progress.errorCode) : S.updatePhase[progress.phase];
  }
  const meter = $('#update-meter'), bytes = $('#update-bytes');
  meter.hidden = !!progress.errorCode;
  if (progress.percent === null) meter.removeAttribute('value');
  else meter.value = progress.percent;
  const { received, total, percent } = progress;
  bytes.hidden = progress.phase !== 'download';
  if (!bytes.hidden) bytes.textContent = S.updateBytes(nf.format(received), total === null ? null : nf.format(total), percent);
  else bytes.textContent = '';
}

async function installUpdate(el) {
  if (state.modal !== 'update-offer' || state.updating || state.updateLocked || el !== $('#update-confirm') || el.disabled) return;
  const view = updateView();
  if (!view?.canInstall) return render();
  const { offered: version, read } = view;
  let progress = startUpdateProgress(read);
  if (!progress) return;
  set({ modal: null, update: null, updating: read, busy: true, menu: false, popover: false });
  paintUpdate(progress);
  $('.update-progress').focus({ preventScroll: true });

  let unlisten, timer, requested = false, legacyBusy = false;
  const current = () => state.updating === read && currentUpdateRead(read);
  const draw = () => {
    clearTimeout(timer);
    timer = null;
    if (current()) paintUpdate(progress);
  };
  const receive = ({ payload }) => {
    if (!requested || !current()) return;
    const next = advanceUpdate(progress, payload);
    if (next === progress) return;
    const changed = next.phase !== progress.phase;
    progress = next;
    // Keep the lock across pagehide and a possible restoration of this document from the browser cache.
    if (progress.phase === 'installing' || progress.errorCode === 'UPDATE_INSTALL') state.updateLocked = S.updateHandoff;
    if (changed) draw();
    else timer ??= setTimeout(draw, 50);
  };
  const dispose = () => {
    window.removeEventListener('pagehide', leave);
    clearTimeout(timer);
    const off = unlisten;
    unlisten = null;
    if (typeof off === 'function') {
      try { Promise.resolve(off()).catch(() => {}); } catch { /* the WebView can already be closing */ }
    }
  };
  const leave = () => {
    dispose();
    cancelUpdate(read);
    if (state.updating === read) set({ updating: false, busy: false });
  };
  window.addEventListener('pagehide', leave);
  try {
    const target = { kind: 'WebviewWindow', label: appWindow.label };
    unlisten = await T.event.listen('update-progress', receive, { target });
    if (!current()) return;
    const blocker = updateBlocker();
    if (blocker || typeof unlisten !== 'function') progress = refuseUpdate(progress, blocker);
    else {
      requested = true;
      await invoke('update_install', { version, read });
    }
  } catch (e) {
    if (!current()) return;
    legacyBusy = e === 'operation in progress';
    if (e === 'UPDATE_INSTALL') state.updateLocked = S.updateHandoff;
    progress = refuseUpdate(progress, legacyBusy ? 'operation' : e);
  } finally {
    dispose();
    if (state.updating === read && !current()) set({ updating: false, busy: false });
  }
  if (!current()) return;
  if (!requested) cancelUpdate(read);
  // A normal Windows hand-off exits the app. A returned command alone cannot prove installation.
  const code = progress.errorCode;
  const updateLocked = code === 'portable' ? S.updateOffer.wait.portable : state.updateLocked || (progress.retry ? '' : S.updateHandoff);
  const updateNotice = updateLocked && code !== 'UPDATE_INSTALL' && (code === 'unknown' || !Object.hasOwn(S.updateOffer.wait, code))
    ? updateLocked : S.updateReason(code);
  set({ updating: false, busy: false, updateLocked, updateNotice });
  ($('[data-act=update-refresh]') || $('[data-act=update-later]'))?.focus();
  // Preserve the earlier replacement check. Only a new review can authorize another install.
  if (!updateLocked && (code === 'UPDATE_CHANGED' || (legacyBusy && code === 'operation'))) checkUpdate('retry');
}

const MENU_ACTS = ['more-menu', 'res-menu', 'source-menu', 'sort-menu'];
const updateWindowButtons = '#titlebar button:enabled:is([data-act=win-min], [data-act=win-max], [data-act=win-close])';
document.addEventListener('click', (e) => {
  const el = e.target.closest('[data-act]');
  if (!el || el.disabled || (state.updating && !el.matches(updateWindowButtons))) return;
  const fn = actions[el.dataset.act];
  if (state.menu && !MENU_ACTS.includes(el.dataset.act)) state.menu = false;
  if (fn) fn(el, e);
});
document.addEventListener('click', (e) => {
  // the path is taken at dispatch: a button inside the popover may be gone after its own re-render
  // a click inside a dialog that is open over the popover (its buttons are in `#modal`) leaves the popover where it is
  if (state.popover && !e.composedPath().some((n) => n.id === 'popover' || ['settings', 'look', 'look-from-settings'].includes(n.dataset?.act) || n.classList?.contains('overlay'))) set({ popover: false });
  if (state.menu && !e.composedPath().some((n) => n.classList?.contains('menu') || MENU_ACTS.includes(n.dataset?.act))) set({ menu: false });
});

// the choice of the theme is live and kept; the "Клавиши" disclosure keeps its state over a redraw of the popover
document.addEventListener('toggle', (e) => snapshotsTool.toggle(e.target), true);
document.addEventListener('change', (e) => {
  if (state.modal === 'views') return programViews.change(e.target);
  if (state.view === 'snapshots') snapshotsTool.change(e.target);
  if (['hfilter', 'hstore'].includes(e.target.id)) {
    ++openSeq;
    state[e.target.id] = e.target.value;
    renderHistoryList();
    $('#main').scrollTop = 0;
  }
  if (e.target.id === 'rfilter') reviewFilter(state.review.query, e.target.value);
  if (e.target.name === 'theme') { setThemePref(e.target.value); renderPopover(); } // the page behind keeps its selection, scroll and work: only the panel is redrawn
  if (e.target.id === 'glassr') setGlassPct(e.target.value, true);
  if (e.target.id === 'menuon') menuSet(e.target.checked);
  if (e.target.id === 'wingetauto') wingetAutoSet(e.target.checked);
  if (e.target.id === 'bkauto' || e.target.name === 'bkdays') {
    // the draft is only in the DOM and in `state.bkDraft`: no redraw, so focus and the arrow keys stay where they are
    const r = document.querySelector('#popover input[name=bkdays]:checked');
    state.bkDraft = { autoDelete: $('#bkauto').checked, days: r ? +r.value : bkBase().days };
    bkSyncDom();
  }
});
document.addEventListener('toggle', (e) => { if (e.target.id === 'keysd') state.keysOpen = e.target.open; }, true);

document.addEventListener('input', (e) => {
  if (e.target.id === 'snapq' && !e.isComposing) snapshotsTool.search(e.target.value);
  if (e.target.id === 'rq' && !e.isComposing) reviewFilter(e.target.value, state.review.filter);
  if (e.target.id === 'glassr') { setGlassPct(e.target.value, false); const t = S.glassPct(e.target.value); $('#glassv').textContent = t; e.target.setAttribute('aria-valuetext', t); }
  if (state.modal === 'views') return programViews.input(e.target);
  if (e.target.id === 'q') { ++transitionSeq; state.filters.query = e.target.value; topList(); if (dropStale()) render(); else renderList(); }
  if (e.target.id === 'hq') { ++openSeq; state.hquery = e.target.value; renderHistoryList(); }
  if (e.target.id === 'sq') { state.squery = e.target.value; renderStartupList(); }
  if (e.target.id === 'bq') { state.bquery = e.target.value; renderBrowserList(); }
  if (e.target.id === 'whopath' && state.who) state.who.path = e.target.value;
  if (e.target.id === 'fname' || e.target.id === 'fpub') {
    state.force[e.target.id === 'fname' ? 'name' : 'publisher'] = e.target.value;
    const run = $('#frun');
    if (run) run.disabled = !forceReady() || state.busy;
  }
});

// ---------- keyboard ----------
// A list is one Tab stop (roving tabindex): the arrows, Home, End and PageUp/PageDown move inside it. `data-rove` holds the selector of its
// items, `data-before` the field above it (the arrow up from the first item goes there, the arrow down from the field comes back).
const roveCur = {};
const roveKey = (el) => `${el.dataset.act}:${el.dataset.id ?? el.dataset.group ?? el.dataset.path ?? ''}`;
// Programs and History only contain matching rows. Reading offsetParent there would force layout of every block.
const roveItems = (box) => [...box.querySelectorAll(box.dataset.rove)].filter((el) =>
  !el.disabled && (box.id === 'list' || box.id === 'hlist' || el.offsetParent !== null));
function roveApply(box) {
  const items = roveItems(box);
  const cur = items.find((el) => roveKey(el) === roveCur[box.id]) || items[0];
  items.forEach((el) => {
    const index = el === cur ? 0 : -1;
    if (index === 0 || el.tabIndex !== index) el.tabIndex = index;
  });
}
const roveAll = () => document.querySelectorAll('[data-rove]').forEach(roveApply);
document.addEventListener('focusin', (e) => {
  const box = e.target.closest?.('[data-rove]');
  if (box && roveItems(box).includes(e.target)) { roveCur[box.id] = roveKey(e.target); roveApply(box); }
});
function roveKeydown(e) {
  const box = e.target.closest?.('[data-rove]');
  if (!box) return false;
  let items = roveItems(box);
  const i = items.indexOf(e.target);
  if (i < 0) return false;
  const page = Math.max(1, Math.floor($('#main').clientHeight / (e.target.offsetHeight + 8)) - 1);
  const to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: Infinity, PageDown: i + page, PageUp: i - page }[e.key];
  if (to === undefined) return false;
  e.preventDefault();
  // Only a jump past the rendered portion needs the rest of the history synchronously.
  if (to >= items.length && historyBatch?.list === box) {
    appendHistory(historyBatch, true);
    items = roveItems(box);
  }
  if (to < 0 && box.dataset.before && e.key === 'ArrowUp') $(box.dataset.before)?.focus();
  else items[Math.min(Math.max(to, 0), items.length - 1)].focus();
  return true;
}

// Tab stays inside an open dialog or the settings popover.
function trapTab(e) {
  const box = state.modal ? $('#modal .dialog') : state.popover && $('#popover').contains(document.activeElement) ? $('#popover .card') : null;
  if (!box) return false;
  const items = [...box.querySelectorAll('button, input, [href], [tabindex]')].filter((x) => !x.disabled && x.tabIndex >= 0 && x.offsetParent !== null);
  if (!items.length) return false;
  const i = items.indexOf(document.activeElement), next = items[(i + (e.shiftKey ? items.length - 1 : 1)) % items.length];
  if (i === -1 || (e.shiftKey ? i === 0 : i === items.length - 1)) { e.preventDefault(); next.focus(); return true; }
  return false;
}

const editable = (el) => !!el?.matches?.('input:not([type=checkbox]):not([type=radio]):not([type=button]), textarea, select, [contenteditable]');
const searchBox = () => (state.view === 'list' ? (state.tab === 'history' ? $('#hq') : state.tab === 'startup' ? $('#sq') : state.tab === 'browser' ? $('#bq') : $('#q')) : state.view === 'review' ? $('#rq') : state.view === 'snapshots' ? $('#snapq') : null);
const setSearch = (box, v) => { box.value = v; box.dispatchEvent(new Event('input', { bubbles: true })); };

// One step back: what the "back" link of the screen does. Screens that are waiting for something or hold unsaved work do not go back by key.
function goBack() {
  const v = state.view;
  if (v === 'list' || !canLeave()) return false;
  if (inBatch() && ['outcome', 'review', 'result'].includes(v)) actions['batch-show']();
  else if (v === 'result' && fromHistory(state.op)) actions['history-back']();
  else if (v === 'batch') actions[state.batch.phase === 'confirm' ? 'batch-back' : 'batch-home']();
  else if (v === 'force') actions['force-cancel']();
  else if (v === 'finder') actions['finder-cancel']();
  else if (v === 'startupHistory') startupHistory.back();
  else if (v === 'trace') actions[state.trace.phase === 'pick' ? 'trace-cancel' : 'home']();
  else actions.home();
  return true;
}

function escapeKey(e) {
  if (state.previewJob) return cancelPreview();
  if (state.checking) return set({ checking: null });
  if (state.modal) return set({ modal: null, rlinks: null });
  if (state.menu) { const k = state.menu; set({ menu: false }); return $({ tools: '#moremenu', source: '#srcmenu', sort: '#sortmenu', result: '[data-act="res-menu"]' }[k])?.focus(); }
  if (state.popover) return set({ popover: false });
  if (state.view === 'result' && rselOf(state.op).size) return set({ rsel: null });
  const box = searchBox();
  if (box?.value) {
    const key = focusKey(document.activeElement);
    setSearch(box, '');
    // Clearing the filter can detach the active row and move it outside the viewport.
    if (key && document.activeElement === document.body) {
      if (refocus(key)) document.activeElement.scrollIntoView({ block: 'nearest' });
      else searchBox()?.focus();
    }
    return;
  }
  if (inHistory() && historyFiltered()) return actions['history-reset']();
  if (state.view === 'review' && filteringReview()) return actions['review-reset']();
  if (state.view === 'list' && state.pick) return actions['pick-cancel']();
  if (editable(e.target)) return e.target.blur(); // a form field is only left, the typed text is not thrown away by the next Escape
  return goBack();
}

// Delete on a program of the list asks for the same confirmation as the card does.
// The uninstall dialog starts with its choices at the safe defaults: the data of a package is kept, nothing is confirmed yet.
const openUninstall = () => { set({ modal: 'uninstall', iw: null, hiddenOk: false, keepData: true, keepAck: false, rpWant: rpStored(), quietOn: false, quietRun: null, viaMgr: false }); loadRpStatus(); if (mgrRoute()) quietCheck(); if (!state.details?.app.package) iwLoad(iwKeyApp(), 'installed_with', { id: state.appId }); };
async function uninstallFromList(id) {
  const card = openCard(id), current = programTransition(id);
  await card;
  if (!current()) return;
  const d = state.details;
  if (state.appId === id && d?.app.id === id && !state.detailsError && (!d.launchError || d.uninstallerGone)) openUninstall();
}

// Only the progress group and the three window controls remain available during an update.
function updateKeys(e) {
  const plain = !e.altKey && !e.ctrlKey && !e.metaKey;
  // Let the browser generate one native button click for Enter or Space.
  if (plain && !e.shiftKey && !e.repeat && (e.key === 'Enter' || e.key === ' ')
      && e.target === document.activeElement && e.target.matches(updateWindowButtons)) return;
  e.preventDefault();
  if (!plain || e.key !== 'Tab') return;
  const items = [$('#modal .update-progress'), ...document.querySelectorAll(updateWindowButtons)];
  const i = items.indexOf(document.activeElement);
  const next = i < 0 ? 0 : (i + (e.shiftKey ? -1 : 1) + items.length) % items.length;
  items[next].focus({ preventScroll: true });
}

document.addEventListener('keydown', (e) => {
  if (state.updating) return updateKeys(e);
  if (e.key === 'Tab') { trapTab(e); return; }
  if (e.key === 'Escape') { escapeKey(e); return; }
  // the page must never reload (that would drop the state of a running operation) or open the browser's find bar
  if (e.key === 'F5' || (e.ctrlKey && !e.altKey && ['r', 'f'].includes(e.key.toLowerCase()))) {
    e.preventDefault();
    const box = searchBox();
    if (e.key === 'F5' && !state.modal && !state.busy && state.view === 'list') refreshListFromKeyboard();
    else if (e.key === 'F5' && !e.repeat && !state.modal && !state.busy && !state.popover && state.view === 'snapshots') snapshotsTool.refresh();
    else if (e.key === 'F5' && !e.repeat && !state.modal && !state.busy && !state.popover && state.view === 'diagnostics') diagnosticsTool.refresh();
    else if (e.key === 'F5' && !e.repeat && !state.menu && state.view === 'epic') epicReport.refresh();
    else if (e.key === 'F5' && !e.repeat && !state.modal && !state.busy && !state.popover && state.view === 'startupHistory') startupHistory.refresh();
    else if (e.key === 'F5' && !e.repeat && !state.modal && !state.busy && !state.popover && state.view === 'review' && !state.preview) actions['scan-op']();
    else if (e.key === 'F5' && !state.modal && !state.busy && state.view === 'finder' && state.finder?.phase === 'list') finderList(state.finder.note);
    else if (e.key !== 'F5' && e.key.toLowerCase() === 'f' && box && !state.modal) { box.focus(); box.select(); }
    return;
  }
  if (e.altKey && e.key === 'ArrowLeft') { e.preventDefault(); if (!state.modal) goBack(); return; }
  if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown') && state.view === 'batch' && state.batch?.phase === 'confirm' && !state.modal) {
    const row = e.target.closest?.('[data-act=brow]');
    if (row) { e.preventDefault(); batchMove(row.dataset.id, e.key === 'ArrowUp' ? -1 : 1); }
    return;
  }
  if (state.modal) return;
  if (e.key === 'Enter' && e.target.id === 'whopath' && state.who && !state.who.busy) { e.preventDefault(); whoFind(); return; }
  const box = searchBox();
  if (box && e.target === box && e.key === 'ArrowDown') {
    const list = $({ q: '#list', sq: '#slist', bq: '#blist', rq: '#revlist' }[box.id] || '#hlist');
    const first = list && (roveItems(list).find((el) => el.tabIndex === 0) || roveItems(list)[0]);
    if (first) { e.preventDefault(); first.focus(); }
    return;
  }
  if (editable(e.target) || e.altKey || e.metaKey) return;
  if (roveKeydown(e)) return;
  const t = e.target;
  // review: Right opens a group and Left closes it, Ctrl+A ticks the group selection, Enter on a row shows its file
  if (state.view === 'review') {
    if (t.matches?.('.group-toggle, .reason-toggle') && ((e.key === 'ArrowRight' && t.getAttribute('aria-expanded') === 'false') || (e.key === 'ArrowLeft' && t.getAttribute('aria-expanded') === 'true'))) { e.preventDefault(); t.click(); return; }
    if (t.matches?.('.child input[data-act=toggle], .child[data-act=row]') && ['ArrowRight', 'ArrowLeft'].includes(e.key)) {
      const why = t.closest('.child').querySelector('.reason-toggle');
      if (why && (why.getAttribute('aria-expanded') === 'true') === (e.key === 'ArrowLeft')) { e.preventDefault(); why.click(); }
      return;
    }
    if (e.ctrlKey && e.key.toLowerCase() === 'a' && !state.preview) {
      const g = t.closest?.('.card')?.querySelector('.group-toggle')?.dataset.group;
      if (g) { e.preventDefault(); toggleGroup(g, true); }
      return;
    }
    if (e.key === 'Enter' && t.matches?.('.child input[data-act=toggle], .child[data-act=row]')) { e.preventDefault(); t.closest('.child').querySelector('[data-act=folder]')?.click(); return; }
  }
  // result: Ctrl+A ticks every restorable row of the group the focus is in
  if (state.view === 'result' && e.ctrlKey && e.key.toLowerCase() === 'a' && t.closest?.('#reslist')) {
    e.preventDefault();
    setRsel([...t.closest('.card').querySelectorAll('input[data-act=rtoggle]')].map((x) => x.dataset.id), true);
    return;
  }
  if (state.view === 'list' && state.tab === 'startup' && !state.modal) {
    const g = t.matches?.('.group-toggle') && t;
    if (g && ((e.key === 'ArrowRight' && g.getAttribute('aria-expanded') === 'false') || (e.key === 'ArrowLeft' && g.getAttribute('aria-expanded') === 'true'))) { e.preventDefault(); g.click(); return; }
    const row = e.key === 'Delete' && t.closest?.('.srow');
    const en = row && sEntry(row.dataset.id);
    if (en?.deletable) { e.preventDefault(); sDelOpen(en.id); return; }
  }
  if (state.view === 'list' && state.tab === 'browser' && !state.modal) {
    const g = t.matches?.('.group-toggle') && t;
    if (g && ((e.key === 'ArrowRight' && g.getAttribute('aria-expanded') === 'false') || (e.key === 'ArrowLeft' && g.getAttribute('aria-expanded') === 'true'))) { e.preventDefault(); g.click(); return; }
    const row = e.key === 'Delete' && t.closest?.('.brow[data-id]');
    const en = row && bEntry(row.dataset.id);
    if (bCanDelete(en)) { e.preventDefault(); bDelOpen(en.id); return; }
  }
  if (state.view === 'list' && e.key === 'Delete' && !state.pick && t.matches?.('button[data-act=open]')) { e.preventDefault(); uninstallFromList(t.dataset.id); return; }
  // any letter on the list or the history goes to the search field (type to search)
  if (box && e.key.length === 1 && e.key !== ' ' && !e.ctrlKey && !state.popover) { e.preventDefault(); box.focus(); setSearch(box, box.value + e.key); }
});

T.event.listen('native-progress', (ev) => {
  if (state.batch?.phase === 'running') return;
  state.procs = ev.payload;
  const el = $('#procs');
  if (el) el.innerHTML = state.procs.map((p) => esc(p.image)).join('<br>') || '…';
});

T.event.listen('package-progress', (ev) => {
  const r = state.runPkg;
  if (!r) return;
  const had = r.percent != null;
  r.percent = Math.max(0, Math.min(100, Number(ev.payload) || 0));
  const bar = $('#pkgbar');
  if (!had || !bar) { render(); return; }
  bar.style.setProperty('--p', `${r.percent}%`);
  bar.setAttribute('aria-valuenow', r.percent);
  const el = $('#pkgpct');
  if (el) el.textContent = S.pkgPercent(r.percent);
});

T.event.listen('tauri://drag-enter', () => { if (dropOk()) set({ drop: true }); });
T.event.listen('tauri://drag-leave', () => { if (state.drop) set({ drop: false }); });
// the paths wait in the core; the page only learns that a drop happened and where it may go
T.event.listen('finder-drop', () => {
  if (state.drop) state.drop = false;
  if (dropOk()) finderMap('finder_dropped', '');
  else { set({ toast: { text: S.finderDropElsewhere } }); invoke('finder_forget').catch(() => {}); }
});
T.event.listen('finder-drop-busy', () => set({ drop: false, toast: { text: S.finderBusy } }));
// the Explorer menu handed a path to this window (or started it): it is mapped like a drop, but only on a screen that can take it and never over a confirmation
const openListening = T.event.listen('finder-open', () => {
  if (takesPath()) finderMap('finder_dropped', '');
  else { set({ toast: { text: S.menuOpenElsewhere } }); invoke('finder_forget').catch(() => {}); }
});

T.event.listen('helper-state', (ev) => { set({ helper: ev.payload }); if (ev.payload.state === 'on') { bkReload(); if (state.view === 'list' && state.tab === 'startup') loadStartup(); if (state.view === 'list' && state.tab === 'browser') loadBrowser(); } });

function activeBatch(read) {
  const b = state.batch;
  return b?.phase === 'running' && read && read.page === b.read.page && read.seq === b.read.seq ? b : null;
}
async function requestBatchStop(after) {
  const b = state.batch, key = after ? 'stopAfter' : 'stopRequested';
  if (b?.phase !== 'running' || b[key] || b.stopRequested) return;
  b[key] = true;
  render();
  try { await invoke(after ? 'batch_stop_after' : 'batch_stop_wait', { read: b.read }); }
  catch (e) {
    if (activeBatch(b.read)) { state.batch[key] = false; set({ error: errText(e) }); }
  }
}
T.event.listen('batch-progress', (ev) => {
  const { read, current, previous } = ev.payload, b = activeBatch(read);
  if (!b || !Number.isInteger(current) || current <= b.current || current >= b.record.items.length) return;
  if (previous?.appId === b.record.items[current - 1].appId) b.record.items[current - 1] = previous;
  const prev = b.current, oldWait = b.wait;
  Object.assign(b, { current, itemStarted: performance.now(), wait: 'checking', percent: null });
  state.elapsed = 0;
  state.procs = [];
  refreshBatchActivity(b, prev, oldWait);
});
T.event.listen('batch-wait', (ev) => {
  const { read, appId, phase, images, percent } = ev.payload, b = activeBatch(read);
  if (!b || b.record.items[b.current].appId !== appId) return;
  const pct = Number.isFinite(percent) ? Math.min(100, Math.max(0, percent)) : null;
  const oldWait = b.wait;
  Object.assign(b, { wait: phase, percent: pct });
  state.procs = (images || []).map((image) => ({ image }));
  refreshBatchActivity(b, b.current, oldWait);
});

// Windows can maximize before the page loads or outside the title bar (e.g. Win+Up).
let zoomRead = 0, lastMaximized;
async function syncMaximizeButton() {
  const read = ++zoomRead;
  const maximized = await appWindow.isMaximized().catch(() => null);
  if (read !== zoomRead || maximized === null || maximized === lastMaximized) return;
  lastMaximized = maximized;
  const button = $('#titlebar [data-act="win-max"]');
  button.title = maximized ? S.winRestore : S.winMaximize;
  button.setAttribute('aria-label', button.title);
  $('#maxglyph').textContent = maximized ? '\uE923' : '\uE922';
}
appWindow.onResized?.(syncMaximizeButton).then(syncMaximizeButton, syncMaximizeButton);

(async function init() {
  // Set the native palette before app_info enables the system backdrop.
  await invoke('window_theme', { theme: themePreference.get() }).catch(() => {});
  state.info = await invoke('app_info');
  backdropOn = !!state.info.backdrop;
  applyTheme(false);
  state.helper = await invoke('helper_state').catch(() => state.helper);
  state.bk = await invoke('backup_settings').catch(() => null);
  state.wingetAuto = await invoke('winget_auto').catch(() => false);
  render();
  loadApps();
  if (state.wingetAuto) loadWinget();
  await openListening;
  if (await invoke('finder_ready')) {
    if (takesPath()) finderMap('finder_dropped', '');
    else invoke('finder_forget').catch(() => {});
  }
  if (!state.info.portable && !updateRequest) checkUpdate('startup'); // a late startup cannot supersede a manual check
  invoke('reboot_continuations').then((c) => set({ continuations: c })).catch(() => {});
  refreshInterrupted();
  // the sweep of backups unchanged for 90 days: a background call, so the window never waits for it (docs/backups.md "Retention")
  invoke('retention_run').then((r) => {
    bkReload();
    if (!r.purged.length && !r.failed.length) return;
    set({ retention: r });
    if (state.view === 'list' && state.tab === 'history') loadHistory();
    // the open result screen shows a purged operation the way the purge action leaves it
    const shown = state.view === 'result' ? state.op : null;
    if (shown && [...r.purged, ...r.failed].some((s) => s.id === shown.id)) {
      invoke('load_op', { opId: shown.id }).then((op) => {
        // A rescan keeps the operation ID but owns a newer plan and a different set of choices.
        if (state.view !== 'result' || state.op !== shown) return;
        set({ op, plan: op.plan });
        loadLocks(op);
      }).catch(() => {});
    }
  }).catch(() => {});
})();
