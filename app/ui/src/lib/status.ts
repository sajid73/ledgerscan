// Turns what the backend reports into the plain-language state shown in the
// extraction panel. Pure, so every state can be checked without a window.
import type { ExtractEvent, ExtractResult, KeyChip, Page } from './types';

export type Tone = 'info' | 'ok' | 'warn' | 'bad' | 'idle';
export type Action = 'cancel' | 'try_now' | 'enter_manually' | 'extract_again' | 'add_row' | 'mark_empty' | 'open_settings' | 'try_extraction_again';
export interface PanelState {
  tone: Tone;
  icon: string;
  title: string;
  detail: string;
  /** progress: none, indeterminate, or a countdown value. */
  progress: { kind: 'none' } | { kind: 'indeterminate' } | { kind: 'countdown'; value: number; max: number };
  next: string;
  actions: Action[];
  working: boolean;
}

export const dhaka = (iso: string | null | undefined, withDate = false) => {
  if (!iso) return '';
  const d = new Date(iso);
  const t = d.toLocaleTimeString('en-GB', { timeZone: 'Asia/Dhaka', hour: '2-digit', minute: '2-digit' });
  return withDate ? d.toLocaleDateString('en-GB', { timeZone: 'Asia/Dhaka', day: '2-digit', month: 'short' }) + ' ' + t : t;
};

export function untilText(iso: string | null | undefined, from = new Date()): string {
  if (!iso) return '';
  const mins = Math.max(0, Math.round((new Date(iso).getTime() - from.getTime()) / 60000));
  const h = Math.floor(mins / 60), m = mins % 60;
  return h ? `${h} h ${m} min` : `${m} min`;
}

export function approx(seconds: number): string {
  if (seconds < 60) return `about ${seconds} s`;
  const m = Math.floor(seconds / 60), s = seconds % 60;
  return s ? `about ${m} min ${s} s` : `about ${m} min`;
}

export interface Input {
  running: boolean;
  event: ExtractEvent | null;
  elapsed: number;
  result: ExtractResult | null;
  page: Page;
  rowCount: number;
  model: string;
  reviewCount: number;
  balanceWarnings: number;
  maxAttempts: number;
}

const base = (): PanelState => ({ tone: 'info', icon: 'i', title: '', detail: '', progress: { kind: 'none' }, next: '', actions: [], working: false });

export function describe(i: Input): PanelState {
  if (i.running) {
    const e = i.event;
    const s = base();
    s.working = true;
    s.actions = ['cancel'];
    s.progress = { kind: 'indeterminate' };
    if (!e || e.state === 'preparing') {
      return { ...s, title: 'Preparing the page image', detail: 'Reading the saved image and the equipment list.', next: 'Then the image is sent for extraction.' };
    }
    switch (e.state) {
      case 'calling':
        return { ...s, title: 'Extracting transactions', detail: `${e.key_label} · ${i.model} · ${i.elapsed} s${e.attempt > 1 ? ` · attempt ${e.attempt}` : ''}`, next: 'The rows appear below when the answer arrives.' };
      case 'waiting':
        return {
          ...s, tone: 'warn', title: `${e.reason} on ${e.key_label}`,
          detail: `Attempt ${e.attempt} of ${e.max_attempts} failed. Next try in ${e.seconds_left} s.`,
          progress: { kind: 'countdown', value: e.wait_seconds - e.seconds_left + 1, max: e.wait_seconds },
          next: e.attempt >= e.max_attempts - 1 && e.key_change_in_seconds <= e.wait_seconds
            ? `If it fails again the app moves to the next key. Worst case ${approx(e.worst_case_seconds)}.`
            : `Moves to the next key in ${approx(e.key_change_in_seconds)}. Worst case across all keys ${approx(e.worst_case_seconds)}.`,
          actions: ['try_now', 'cancel'],
        };
      case 'switching': {
        const to = e.to_label ? `Switching to ${e.to_label}.` : 'No other key is ready.';
        if (e.reason === 'daily_limit') return { ...s, tone: 'warn', title: `${e.from_label} reached its daily limit`, detail: `Skipping it until about ${dhaka(e.resets_at)} (Dhaka). ${to}`, next: 'The key is set aside automatically and returns by itself.' };
        if (e.reason === 'other_limit') return { ...s, tone: 'warn', title: `${e.from_label} is busy (request limit)`, detail: to, next: 'The key stays available for later.' };
        return { ...s, tone: 'warn', title: `${e.from_label} did not work after all attempts`, detail: to, next: 'The key is not marked as bad.' };
      }
      case 'bad_answer_retry':
        return { ...s, tone: 'warn', title: 'Gemini sent an unreadable answer', detail: `Asking again (retry ${e.retry} of ${e.of}) on ${e.key_label}.`, next: 'If it happens again the next key is used.' };
      case 'invalid_key':
        return { ...s, tone: 'bad', title: `${e.key_label} is not valid`, detail: 'It is skipped until it is fixed in Settings.', next: 'Trying the next key.' };
      case 'keys':
        return { ...s, title: 'Extracting transactions', detail: `${i.model} · ${i.elapsed} s`, next: 'The rows appear below when the answer arrives.' };
    }
  }

  const r = i.result;
  const s = base();
  if (r) {
    switch (r.outcome) {
      case 'done':
        if (i.rowCount === 0) return { ...s, tone: 'warn', icon: '!', title: 'No consumption entries found', detail: 'The page was not marked empty automatically.', next: 'Add a row yourself, or mark the page as empty if it really has none.', actions: ['add_row', 'mark_empty', 'extract_again'] };
        return { ...s, tone: 'ok', icon: '✓', title: `Extracted ${i.rowCount} transaction${i.rowCount === 1 ? '' : 's'}`, detail: `${((r.ms ?? 0) / 1000).toFixed(1)} s · ${r.key_label ?? ''} · ${i.model}`, next: i.reviewCount ? 'Check the highlighted fields, then Mark Verified.' : 'Check the rows against the image, then Mark Verified.', actions: ['extract_again'] };
      case 'cancelled':
        return { ...s, tone: 'idle', icon: '✎', title: 'Manual entry', detail: 'Extraction was cancelled. No key was marked bad.', next: 'Add the transactions from the image, then verify. You can try extraction again at any time.', actions: ['try_extraction_again', 'add_row'] };
      case 'no_internet':
        return { ...s, tone: 'bad', icon: '!', title: 'No internet connection', detail: `Checked at ${new Date().toLocaleTimeString('en-GB', { timeZone: 'Asia/Dhaka' })}. The other keys were not tried.`, next: 'Reconnect and try again, or enter the transactions by hand.', actions: ['try_now', 'enter_manually'] };
      case 'all_failed':
        return { ...s, tone: 'bad', icon: '!', title: 'Extraction failed on all keys', detail: r.message ?? 'Every key failed.', next: 'Try again now, or enter the transactions by hand. The page stays pending.', actions: ['try_now', 'enter_manually'] };
      case 'all_unavailable':
        return { ...s, tone: 'bad', icon: '!', title: 'No key is available right now', detail: r.next_available ? `Next key about ${dhaka(r.next_available)} (in ${untilText(r.next_available)}).` : 'All keys are invalid or missing.', next: r.next_available ? 'Wait, or enter the transactions by hand.' : 'Fix the keys in Settings, or enter by hand.', actions: ['try_now', 'enter_manually', 'open_settings'] };
      case 'no_keys':
        return { ...s, tone: 'bad', icon: '!', title: 'No API key is set up', detail: 'Add at least one key in Settings.', next: 'Until then, enter the transactions by hand.', actions: ['open_settings', 'enter_manually'] };
      case 'model_not_found':
        return { ...s, tone: 'bad', icon: '!', title: 'The model is not available', detail: `${r.message ?? ''} The page was not marked failed.`, next: 'Change the model name in Settings, or enter by hand.', actions: ['open_settings', 'enter_manually'] };
      case 'rejected':
        return { ...s, tone: 'bad', icon: '!', title: 'The request was rejected', detail: r.message ?? '', next: 'Check the instruction and model in Settings, or enter by hand.', actions: ['open_settings', 'enter_manually'] };
    }
  }

  // idle, opened an already-processed page
  const p = i.page;
  if (p.is_empty) return { ...s, tone: 'idle', icon: '∅', title: 'Marked as empty', detail: 'This page has no consumption transactions.', next: 'Click Mark Verified to confirm.', actions: [] };
  if (p.extract_state === 'pending' && i.rowCount === 0) return { ...s, tone: 'warn', icon: '!', title: 'Extraction is pending', detail: 'An earlier attempt failed or was cancelled.', next: 'Try extraction again, or enter the transactions by hand.', actions: ['try_extraction_again', 'add_row', 'mark_empty'] };
  const parts = [p.extract_key_label, p.extract_model].filter(Boolean).join(' · ');
  const flags: string[] = [];
  if (i.reviewCount) flags.push(`${i.reviewCount} field${i.reviewCount === 1 ? '' : 's'} to review`);
  if (i.balanceWarnings) flags.push(`${i.balanceWarnings} balance warning${i.balanceWarnings === 1 ? '' : 's'}`);
  const src = p.extract_state === 'manual' ? 'Entered by hand' : p.extract_state === 'done' ? 'Extracted' : 'Not extracted yet';
  return { ...s, tone: p.verify_state === 'verified' ? 'ok' : 'idle', icon: p.verify_state === 'verified' ? '✓' : '•', title: `${src}: ${i.rowCount} transaction${i.rowCount === 1 ? '' : 's'}`, detail: [parts, ...flags].filter(Boolean).join(' · '), next: p.verify_state === 'verified' ? 'Verified. Editing a row removes the verified mark.' : 'Check the rows against the image, then Mark Verified.', actions: ['extract_again'] };
}

export function chipText(c: KeyChip): string {
  const label: Record<KeyChip['status'], string> = {
    ready: 'ready', in_use: 'in use', retrying: 'retrying', daily_limit: 'daily limit', invalid: 'invalid', failed: 'failed', not_tried: 'not tried', used: 'used',
  };
  return `${c.label}: ${label[c.status]}${c.note ? ' (' + c.note + ')' : ''}`;
}
export function chipTone(c: KeyChip): string {
  return c.status === 'in_use' || c.status === 'used' ? 'info' : c.status === 'ready' ? 'ok' : c.status === 'retrying' || c.status === 'daily_limit' || c.status === 'not_tried' ? 'warn' : 'bad';
}
