// An inventory reply and its rows are immutable. F5 replaces the array, including when ids remain the same.
const orders = new WeakMap();
export function programOrder(apps, sort, sizes, order) {
  const extra = sort.key === 'size' ? sizes : sort.key === 'date' ? new Date().toDateString() : null;
  const last = orders.get(apps);
  if (last && last.key === sort.key && last.dir === sort.dir && last.extra === extra) return last.rows;
  const rows = order(apps);
  orders.set(apps, { key: sort.key, dir: sort.dir, extra, rows });
  return rows;
}

export const sameInstallation = (a, b) => a?.fullName === b?.fullName && a?.installedPath === b?.installedPath;

// Keep aliases in one request so the core walks each folder once. A size sort needs one complete reply.
export function sizeBatches(pending, priority, bySize) {
  const first = [], rest = [];
  const near = bySize ? [] : priority.map((id) => pending.get(id)).filter(Boolean);
  for (const [id, pkg] of pending) {
    const batch = near.some((p) => sameInstallation(p, pkg)) ? first : rest;
    batch.push(id);
  }
  return [first, rest].filter((batch) => batch.length);
}

// Keep every matching control in tab/reading order. WebView2 can defer layout of off-screen blocks.
// The cache belongs to one list element. It holds no plan, actions, or permission to operate on an app.
const lists = new WeakMap();
const BLOCK = 40;

export function programRows(list, apps, state, sizeBytes, row) {
  let slot = lists.get(list);
  if (!slot) {
    slot = { cache: new WeakMap(), shown: [] };
    lists.set(list, slot);
  }
  const picked = state.pick && new Map([...state.pick].map((id, i) => [id, i + 1]));
  const fields = state.filters?.age + ':' + state.filters?.multiple;
  const changed = [];
  const next = apps.map((app) => {
    const id = app.id, old = slot.cache.get(app);
    // A boolean marks the selected card. A number is the checkbox order, including 0 for an unchecked row.
    const active = picked ? picked.get(id) || 0 : id === state.appId;
    const size = sizeBytes(app), dead = state.deadEntries[id], winget = state.winget?.byApp?.[id];
    if (old && old.active === active && old.size === size && old.dead === dead && old.winget === winget && old.fields === fields) return old;
    const entry = { app, active, size, dead, winget, fields };
    changed.push(entry);
    slot.cache.set(app, entry);
    return entry;
  });
  if (changed.length) {
    const template = document.createElement('template');
    template.innerHTML = changed.map((entry) => row(entry.app, entry.active)).join('');
    const elements = [...template.content.children];
    changed.forEach((entry, i) => { entry.el = elements[i]; });
  }

  const prior = slot.shown;
  slot.shown = next;
  if (prior.length === next.length && next.every((entry, i) => entry.app === prior[i].app)) {
    next.forEach((entry, i) => { if (entry !== prior[i]) prior[i].el.replaceWith(entry.el); });
    return;
  }
  list.replaceChildren();
  const fragment = document.createDocumentFragment();
  for (let i = 0; i < next.length; i += BLOCK) {
    const slice = next.slice(i, i + BLOCK), block = document.createElement('div');
    block.className = 'program-block';
    block.style.setProperty('--rows', slice.length);
    block.append(...slice.map((entry) => entry.el));
    fragment.append(block);
  }
  list.append(fragment);
}

// shortcut: the viewport estimate assumes equal heights. Measure blocks if program rows ever wrap to multiple lines.
export function visiblePrograms(list) {
  const shown = lists.get(list)?.shown;
  if (!shown?.length || !list.clientHeight) return [];
  const unit = list.scrollHeight / shown.length;
  const from = Math.floor(list.scrollTop / unit), to = Math.ceil((list.scrollTop + list.clientHeight) / unit);
  return shown.slice(from, to).map((entry) => entry.app.id);
}
