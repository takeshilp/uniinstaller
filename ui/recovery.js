// Pure projections of the core's journal facts. Never turn a display hint into authorization to write.
export function backupWindow(op, bk, ownProtected, now) {
  if (!op.hasBackup || op.backupDeleted) return null;
  const mine = !!op.protected === !!ownProtected;
  const rule = (mine ? bk?.own : bk?.other)?.effective;
  if (!rule || !Number.isSafeInteger(rule.days) || rule.days < 1) return { mine, unknown: true };
  if (!rule.autoDelete) return { mine, off: true };
  const days = rule.days;
  if (op.retentionFromMs == null) return { mine, days };
  const at = op.retentionFromMs + days * 86400000;
  if (!Number.isSafeInteger(at) || !Number.isFinite(new Date(at).getTime())) return { mine, days };
  return { mine, days, at, due: now > at, soon: at - now <= 7 * 86400000 };
}

export function historyMatches(h, q, store, filter, window) {
  const { op, up } = h;
  if (store !== 'all' && !!(op?.protected ?? h.protected) !== (store === 'protected')) return false;
  if (q && ![op?.appName, op?.id, up?.name, up?.id, h.id].some((s) => s?.toLowerCase().includes(q))) return false;
  if (filter === 'all') return true;
  if (filter === 'unreadable') return h.type === 'broken' || h.type === 'unavailable' || h.duplicate;
  if (filter === 'expiring') return !!window?.soon;
  return !!op?.recovery?.[filter];
}

export const hasBackup = (i) => !!(i.quarantine || i.volumeBackup || i.regBackup);

// Validate both ends of a dependency against the operation the user saw. Never accept a stale stamp supplied by a fresh preview.
export function checkedSelection(op, ids, result) {
  if (!result || ![result.rows, result.needs, result.uses].every(Array.isArray) || !ids.length) return null;
  const { rows, needs, uses } = result;
  const records = new Map(op.items.filter((i) => hasBackup(i) && i.restore !== 'restored' && !i.noCopy).map((i) => [i.candidateId, i]));
  const requested = new Set(ids);
  const added = new Set(needs.map((l) => l.to));
  const checked = new Map(rows.map((r) => [r.id, r]));
  if (checked.size !== rows.length || ids.some((id) => !checked.has(id))) return null;
  for (const r of rows) {
    if ((!requested.has(r.id) && !added.has(r.id)) || !records.has(r.id) || !Number.isSafeInteger(r.atMs) || records.get(r.id).atMs !== r.atMs
      || !['ready', 'conflict', 'unavailable', 'unknown'].includes(r.state)) return null;
  }
  if (needs.some((l) => !checked.has(l.from) || !checked.has(l.to)) || uses.some((l) => !checked.has(l.from) || !records.has(l.to))) return null;
  const ready = ids.filter((id) => checked.get(id).state === 'ready');
  // Required parents are not separate choices. If a child is unavailable do not restore its parent as a side effect.
  return { op, ids, rows, ready, needs, uses };
}
