// The page can display these events. Only the native updater decides whether to install.
const phases = ['checking', 'download', 'verifying', 'preparingInstall', 'installing'];
const reasons = new Set([
  'UPDATE_CHANGED', 'UPDATE_WITHDRAWN', 'UPDATE_CHECK', 'UPDATE_DOWNLOAD', 'UPDATE_VERIFY',
  'UPDATE_INSTALL', 'UPDATE_CANCELLED', 'portable', 'helper', 'operation', 'trace', 'batch',
  'restorePoint', 'otherInstance',
]);
const positive = n => Number.isSafeInteger(n) && n > 0;
const stopped = phase => phase === 'blocked' || phase === 'failed';

export function startUpdateProgress(read) {
  if (!positive(read?.page) || !positive(read.seq)) return null;
  return { page: read.page, attempt: read.seq, seq: 0, phase: 'checking', errorCode: null,
    received: 0, total: null, percent: null, retry: false };
}

// A rejected command may arrive without a final event. Preserve any earlier terminal reason.
export function refuseUpdate(current, code) {
  if (!current || stopped(current.phase)) return current;
  const errorCode = reasons.has(code) ? code : 'unknown';
  const retry = current.phase !== 'installing' && errorCode !== 'UPDATE_INSTALL' && errorCode !== 'portable';
  return { ...current, phase: 'failed', errorCode, retry, percent: null };
}

export function advanceUpdate(current, event) {
  if (!current || !event || stopped(current.phase) || current.page !== event.page ||
      current.attempt !== event.attempt || !positive(event.seq) || event.seq <= current.seq) return current;

  const { phase, seq } = event;
  if (stopped(phase)) return { ...refuseUpdate(current, event.errorCode), phase, seq };
  if (phases.indexOf(phase) < phases.indexOf(current.phase) || event.errorCode != null) return current;
  if (phase !== 'download') return { ...current, phase, seq, percent: null };

  const valid = Number.isSafeInteger(event.received) && event.received >= current.received;
  const received = valid ? event.received : current.received;
  // A contradictory size invalidates the percentage for the rest of this attempt.
  const total = valid && positive(event.total) && received <= event.total &&
    (current.phase !== 'download' || current.total === event.total) ? event.total : null;
  // Both operands have passed the safe integer checks. Integer division floors even at a percent boundary.
  const percent = total === null ? null : Number(BigInt(received) * 100n / BigInt(total));
  return { ...current, phase, seq, received, total, percent };
}

// Keep the live region separate from frequently changing counters. Use textContent for all labels.
export const progressMarkup = `<div class="overlay update-screen">
  <div class="dialog update-progress" role="group" tabindex="-1" aria-labelledby="update-phase">
    <span id="update-phase" role="status" aria-atomic="true"></span>
    <progress id="update-meter" aria-labelledby="update-phase" aria-describedby="update-bytes" max="100"></progress>
    <span id="update-bytes" class="num muted"></span>
  </div>
</div>`;
