// A check owns one immutable offer. A second check can return the same version for a different package.
const updateWaitReasons = ['portable', 'helper', 'operation', 'trace', 'batch', 'restorePoint', 'otherInstance'];
const updateWait = code => code === null || updateWaitReasons.includes(code) ? code : 'unknown';

export function prepareUpdateOffer(data, read) {
  if (data === null) return null;
  const format = /^\d+\.\d+\.\d+(?:-[\da-z-]+(?:\.[\da-z-]+)*)?(?:\+[\da-z-]+(?:\.[\da-z-]+)*)?$/i;
  const version = v => typeof v === 'string' && format.test(v) ? v : null;
  const current = version(data?.current), offered = version(data?.offered);
  const key = [read?.page, read?.seq].every(n => Number.isSafeInteger(n) && n > 0)
    ? Object.freeze({ page: read.page, seq: read.seq }) : null;
  const restart = ['app', 'system', 'unknown'].includes(data?.restart) ? data.restart : 'unknown';
  const text = typeof data?.notes === 'string' ? data.notes : '';
  // Mirror the native display limit by Unicode scalar, including when a fixture bypasses the adapter.
  let notes = '', length = 0;
  for (const c of text.replace(/\r\n?|[\u0085\u2028\u2029]/g, '\n').replace(/\t/g, ' ')) {
    if (/[\x00-\x09\x0b-\x1f\x7f-\x9f\u061c\u200e\u200f\u202a-\u202e\u2066-\u206f\ufeff]/.test(c)) continue;
    if (!notes && !c.trim()) continue;
    if (++length > 2000) break;
    notes += c;
  }
  const valid = key && current && offered && current !== offered && restart === data.restart &&
    (data.notes === null || typeof data.notes === 'string') && typeof data.notesTruncated === 'boolean' &&
    (!data.notesTruncated || !!notes);
  return Object.freeze({ read: key, current, offered, restart, notes,
    notesTruncated: length > 2000 || data?.notesTruncated === true,
    waitReason: valid ? updateWait(data.waitReason) : 'invalid' });
}

// Re-evaluate on every render and on the explicit confirmation click. Never replace the reviewed object.
export function reviewUpdateOffer(shown, latest, read, blocked = null) {
  if (!shown) return null;
  const stale = shown !== latest || (shown.read && (shown.read.page !== read?.page || shown.read.seq !== read?.seq));
  const local = blocked === 'offline' ? blocked : updateWait(blocked);
  const reason = stale ? 'changed' : local ?? shown.waitReason;
  return { ...shown, reason, canInstall: reason === null };
}

export function updateOfferHtml(view, { S, esc }) {
  if (!view) return '';
  const t = S.updateOffer;
  const version = (label, value) => `<div><dt>${esc(label)}</dt><dd style="font-size:clamp(1em,5vw,var(--fs-l))"><bdi>${esc(value || S.unknown)}</bdi></dd></div>`;
  const reason = view.reason ? `<div class="strip warn" id="update-reason" role="status" style="margin:12px 0 0;flex-wrap:nowrap"><span>${esc(t.wait[view.reason])}</span></div>` : '';
  return `<div class="overlay" data-act="modal-cancel-overlay">
    <div class="dialog update-offer" role="dialog" aria-modal="true" aria-labelledby="mt"
      aria-describedby="update-versions update-restart${reason ? ' update-reason' : ''}" style="display:flex;flex-direction:column;width:calc(100% - 24px)">
      <h2 id="mt">${esc(t.title)}</h2>
      <dl id="update-versions" class="sh-states num" style="grid-template-columns:repeat(2,minmax(0,1fr));margin:0">
        ${version(t.current, view.current)}${version(t.offered, view.offered)}
      </dl>
      <section id="update-notes" class="check-list check-group" tabindex="0" aria-labelledby="update-notes-title" style="min-height:84px">
        <h3 id="update-notes-title">${esc(view.notesTruncated ? t.shortNotes : t.notes)}</h3>
        <div class="check-record pre" style="font-size:inherit"><bdi>${esc(view.notes || t.noNotes)}</bdi></div>
      </section>
      <div id="update-restart" style="margin-top:12px">${esc(t.restart[view.restart])}</div>
      ${reason}
      <div class="acts">
        <button type="button" class="btn secondary" id="mcancel" data-act="modal-cancel">${esc(S.later)}</button>
        <button type="button" class="btn primary" style="padding-inline:clamp(12px,4vw,20px)" id="update-confirm" data-act="update-confirm"${view.canInstall ? '' : ' disabled'}>${esc(t.install)}</button>
      </div>
    </div>
  </div>`;
}
