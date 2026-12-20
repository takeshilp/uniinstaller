// One choice can cover several plan IDs. Keep plan order for apply, including interleaved records.
export function reviewChoices(rows) {
  const choices = [], records = new Map(), byId = new Map();
  for (const row of rows) {
    let choice = row.together && records.get(row.together);
    if (!choice) {
      choice = [];
      choices.push(choice);
      if (row.together) records.set(row.together, choice);
    }
    choice.push(row);
    byId.set(row.id, choice);
  }
  return { rows, choices, byId };
}

export function recoveryMethod(c) {
  return c.noCopy ? 'permanent' : c.target.type === 'path' ? 'quarantine' : 'backup';
}

export function reviewSize(rows) {
  let bytes = 0, unknown = 0;
  for (const c of rows) {
    if (c.target.type !== 'path') continue;
    if (!Number.isSafeInteger(c.size) || c.size < 0 || !c.ident || c.ident.type === 'none' ||
        c.blocks?.some((b) => b.code === 'tooLarge' || b.code === 'unverifiable')) unknown++;
    else bytes += c.size;
  }
  return { bytes, unknown };
}

// Filters affect only the visible subset. Rights, manual overrides and selection are checked on the whole choice.
export function reviewSelection(index, selected, flags, show = () => true) {
  const counts = { quarantine: 0, backup: 0, permanent: 0, data: 0, rights: 0, lifted: 0, system: 0, revert: 0 };
  const chosen = [], visible = [], included = new Set();
  let hidden = 0;
  for (const choice of index.choices) {
    const checked = choice.every((c) => selected.has(c.id) && flags.tickable(c));
    const shown = show(choice, checked);
    if (shown) visible.push(choice);
    if (!checked) continue;
    if (!shown) hidden++;
    chosen.push(choice);
    for (const c of choice) included.add(c.id);
    // The highest-risk member determines the one recovery category for this record.
    const method = choice.some((c) => c.noCopy) ? 'permanent' : recoveryMethod(choice[0]);
    counts[method]++;
    for (const key of ['data', 'rights', 'lifted', 'system', 'revert']) {
      if (choice.some(flags[key])) counts[key]++;
    }
  }
  const rows = index.rows.filter((c) => included.has(c.id));
  const ids = rows.map((c) => c.id), unblock = rows.filter(flags.lifted).map((c) => c.id);
  return { chosen, visible, hidden, counts, size: reviewSize(rows), rows, ids, unblock };
}
