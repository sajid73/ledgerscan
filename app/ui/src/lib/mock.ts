// In-browser stand-in for the Rust backend: lets every screen be previewed and
// tested without Tauri, a scanner or the Gemini API. Pick an extraction
// behaviour with ?scenario=ok|server_error|daily_limit|all_failed|no_internet|
// all_unavailable|model_not_found|bad_answer|invalid_key|empty
import type { Api } from './api';
import type {
  ExtractEvent, ExtractResult, KeyChip, KeyView, OpenInfo, Page, PartGroup, Settings, SortKey, Tx, TxInput,
} from './types';

const PASSWORD = 'change-me-now';
const params = new URLSearchParams(typeof location !== 'undefined' ? location.search : '');
const scenario = params.get('scenario') ?? 'ok';
const waitSeconds = Number(params.get('wait') ?? 10);

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const now = () => new Date().toISOString();
const fail = (message: string, blockers?: unknown): never => { throw { message, blockers }; };

function natural(a: string, b: string) {
  return a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' });
}
function fileFor(part: string, used: string[]) {
  const base = 'PN ' + part.replace(/[\\/:*?"<>|]/g, '_');
  const taken = new Set(used.map((u) => u.toLowerCase()));
  let name = `${base}.jpg`;
  for (let n = 1; taken.has(name.toLowerCase()); n++) name = `${base} (${n}).jpg`;
  return name;
}
function fakeImage(label: string) {
  const rows = Array.from({ length: 14 }, (_, i) => `<line x1="40" x2="760" y1="${150 + i * 34}" y2="${150 + i * 34}" stroke="#9aa" stroke-width="1"/><text x="60" y="${142 + i * 34}" font-family="cursive" font-size="17" fill="#223">${i % 3 === 0 ? 'SC-14' + i + '  IR-' + (190 + i) : 'Azam / Rahim  0' + (i % 4 + 1)}</text>`).join('');
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="800" height="1100"><rect width="800" height="1100" fill="#f6f1e3"/><text x="400" y="60" text-anchor="middle" font-size="22" font-family="serif" fill="#333">দ্রব্য সামগ্রীর মজুদ সীট</text><text x="60" y="110" font-size="18" font-family="serif" fill="#333">${label}</text>${rows}<text x="400" y="1040" text-anchor="middle" font-size="20" font-family="monospace" fill="#222">P/N 144000478</text></svg>`;
  return 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg);
}

interface MockBook { pages: Page[]; txs: Map<number, Tx[]> }
const books = new Map<string, MockBook>();
let current: string | null = null;
let nextId = 1;
let unlockedUntil = 0;
let pendingScan: string | null = null;
let scanCounter = 0;
let tryNow = false;
let cancelled = false;

let settings: Settings = {
  root_folder: 'C:\\Register Books', quantity_mode: 'whole', model: 'gemini-3.5-flash-lite',
  required_fields: ['equipment_no', 'issue_slip_no', 'approved_date', 'quantity', 'issued_to'],
  retry_attempts: 5, retry_wait_seconds: waitSeconds, unlock_minutes: 10,
};
let keys: (KeyView & { secret: string })[] = [
  { number: 1, label: 'Key 1', state: 'available', available_at: null, last_used: now(), last_error: null, has_secret: true, hint: 'a1B2', secret: 'x' },
  { number: 2, label: 'Key 2', state: 'daily_limit', available_at: new Date(Date.now() + 5 * 3600e3).toISOString(), last_used: null, last_error: 'Daily quota reached', has_secret: true, hint: 'c3D4', secret: 'x' },
  { number: 3, label: 'Key 3', state: 'invalid', available_at: null, last_used: null, last_error: 'API key not valid', has_secret: true, hint: 'e5F6', secret: 'x' },
];
let instructionText = '# ROLE\nYou read handwritten CPA stock register pages...\n\nKnown equipment numbers:\n{{EQUIPMENT_LIST}}\n';
let instructionVersion: number | null = null;
let equipmentCount = 0;

function mkPage(b: MockBook, pageNo: string, partNo: string): Page {
  const p: Page = {
    id: nextId++, page_no: pageNo, part_no: partNo, image_file: fileFor(partNo, b.pages.map((x) => x.image_file)),
    scanned_at: now(), extract_state: 'none', extract_model: null, extract_key_label: null, extract_ms: null,
    extracted_at: null, is_empty: false, verify_state: 'not_verified', verified_by: null, verified_at: null,
    tx_count: 0, duplicate_page_no: false,
  };
  b.pages.push(p);
  b.txs.set(p.id, []);
  markDuplicates(b);
  return p;
}
function markDuplicates(b: MockBook) {
  for (const p of b.pages) p.duplicate_page_no = b.pages.filter((q) => q.page_no.toLowerCase() === p.page_no.toLowerCase()).length > 1;
}
function seed() {
  const a: MockBook = { pages: [], txs: new Map() };
  books.set('Register Book 01', a);
  const specs: [string, string][] = [['1', '101'], ['2', '101'], ['3', '4590'], ['17A', '4590'], ['5', '007']];
  for (const [pg, pn] of specs) mkPage(a, pg, pn);
  a.pages[0].verify_state = 'verified'; a.pages[0].extract_state = 'done'; a.pages[0].tx_count = 2;
  a.pages[0].verified_by = 'operator'; a.pages[0].verified_at = now();
  a.pages[1].is_empty = true;
  books.set('Register Book 02', { pages: [], txs: new Map() });
}
seed();

function cur(): MockBook { return books.get(current ?? '') ?? fail('No book is open'); }
function page(id: number): Page { return cur().pages.find((p) => p.id === id) ?? fail('Page not found'); }
const sorted = (ps: Page[], sort: SortKey) => [...ps].sort((a, b) => sort === 'part_no' ? natural(a.part_no, b.part_no) || natural(a.page_no, b.page_no) : natural(a.page_no, b.page_no));
const requireUnlock = () => { if (Date.now() > unlockedUntil) fail('Settings are locked. Enter the password first.'); };

function mkTx(pageId: number, i: number, over: Partial<Tx> = {}): Tx {
  return {
    id: nextId++, page_id: pageId, row_order: i, equipment: [{ equipment_no: 'SC-145', in_list: true }],
    issue_slip_no: 'IR-19' + i, requested_date: null, approved_date: '2025-04-2' + i, quantity: i + 1,
    balance_before: 10 - i, remaining_balance: 9 - i - (i === 1 ? 1 : 0), issued_to: 'Azam', remark: null,
    source: 'extracted', uncertain: [], ...over,
  };
}

function chips(active: number | null, state: Record<number, KeyChip['status']> = {}): KeyChip[] {
  return keys.map((k) => ({
    number: k.number, label: k.label,
    status: state[k.number] ?? (k.state === 'daily_limit' ? 'daily_limit' : k.state === 'invalid' ? 'invalid' : k.number === active ? 'in_use' : 'ready'),
    note: k.state === 'daily_limit' ? 'until ' + new Date(k.available_at!).toLocaleTimeString() : null,
  }));
}

async function pause(ms: number): Promise<'ok' | 'cancel'> {
  for (let t = 0; t < ms; t += 100) {
    if (cancelled) return 'cancel';
    await sleep(100);
  }
  return 'ok';
}

async function countdown(emit: (e: ExtractEvent) => void, attempt: number, max: number, reason: string, secs: number, keyNo: number): Promise<'ok' | 'cancel'> {
  for (let s = secs; s >= 1; s--) {
    emit({ state: 'waiting', key_number: keyNo, key_label: `Key ${keyNo}`, attempt, max_attempts: max, seconds_left: s, wait_seconds: secs, reason, key_change_in_seconds: s + (max - attempt - 1) * secs, worst_case_seconds: s + (max - attempt - 1) * secs + max * secs });
    for (let t = 0; t < 10; t++) {
      if (cancelled) return 'cancel';
      if (tryNow) { tryNow = false; return 'ok'; }
      await sleep(100);
    }
  }
  return 'ok';
}

function result(outcome: ExtractResult['outcome'], message: string | null = null, rows: Tx[] = [], extra: Partial<ExtractResult> = {}): ExtractResult {
  return { outcome, message, next_available: null, key_label: null, ms: null, rows, ...extra };
}

export const mockApi: Api = {
  async overview() {
    return {
      scanner: { state: 'ready', name: 'Demo flatbed scanner (mock)', message: null },
      root: settings.root_folder, root_warnings: [],
      books: [...books.entries()].map(([name, b]) => ({ name, pages: b.pages.length, verified: b.pages.filter((p) => p.verify_state === 'verified').length, empty_pages: b.pages.filter((p) => p.is_empty).length, error: null })),
    };
  },
  async scannerRefresh() { await sleep(400); return { state: 'ready', name: 'Demo flatbed scanner (mock)', message: null }; },
  async createBook(name) {
    const n = name.trim();
    if (!n) fail('Enter a name for the book');
    if ([...books.keys()].some((k) => k.toLowerCase() === n.toLowerCase())) fail(`A book named "${n}" already exists`);
    books.set(n, { pages: [], txs: new Map() });
  },
  async renameBook(o, n) {
    const b = books.get(o) ?? fail('Book not found');
    if (books.has(n)) fail(`A book named "${n}" already exists`);
    books.delete(o); books.set(n, b);
  },
  async openBook(name): Promise<OpenInfo> {
    if (!books.has(name)) fail('Book not found');
    current = name;
    const b = cur();
    await sleep(300);
    return { name, stats: { pages: b.pages.length, verified: b.pages.filter((p) => p.verify_state === 'verified').length, empty_pages: b.pages.filter((p) => p.is_empty).length, with_transactions: b.pages.filter((p) => p.tx_count > 0).length }, missing_files: [], completed_renames: 0 };
  },
  async closeBook() { current = null; },
  async pages(sort) { return sorted(cur().pages, sort).map((p) => ({ ...p })); },
  async groups(): Promise<PartGroup[]> {
    const map = new Map<string, Page[]>();
    for (const p of sorted(cur().pages, 'part_no')) map.set(p.part_no, [...(map.get(p.part_no) ?? []), { ...p }]);
    return [...map.entries()].map(([part_no, pages]) => ({ part_no, pages: pages.sort((a, b) => natural(a.page_no, b.page_no)) }));
  },
  async pageImage(id) { const p = page(id); return fakeImage(`${p.image_file} · page ${p.page_no}`); },
  async planName(partNo) { return fileFor(partNo.trim(), cur().pages.map((p) => p.image_file)); },
  async suggest(query) {
    const q = query.trim().toLowerCase();
    const counts = new Map<string, number>();
    for (const p of cur().pages) counts.set(p.part_no, (counts.get(p.part_no) ?? 0) + 1);
    const last = cur().pages[cur().pages.length - 1]?.part_no;
    const all = [...counts.entries()].map(([part_no, pages]) => ({ part_no, pages, is_previous: part_no === last }));
    const starts = all.filter((s) => s.part_no.toLowerCase().startsWith(q));
    const contains = all.filter((s) => !s.part_no.toLowerCase().startsWith(q) && s.part_no.toLowerCase().includes(q));
    const order = (a: typeof all[number], b: typeof all[number]) => Number(b.is_previous) - Number(a.is_previous) || natural(a.part_no, b.part_no);
    return [...starts.sort(order), ...contains.sort(order)].slice(0, 8);
  },
  async scanPreview() {
    await sleep(1200);
    if (scenario === 'scan_fail' && scanCounter === 0) { scanCounter++; fail('The scanner is switched off or not connected.'); }
    scanCounter++;
    pendingScan = fakeImage(`Scan ${scanCounter}`);
    return pendingScan;
  },
  async discardScan() { pendingScan = null; },
  async saveScan(pageNo, partNo) {
    if (!pendingScan) fail('Scan a page first');
    if (!pageNo.trim() || !partNo.trim()) fail('Page no and Part no are both required');
    const p = mkPage(cur(), pageNo.trim(), partNo.trim());
    pendingScan = null;
    return { ...p };
  },
  async getPage(id) { return { ...page(id) }; },
  async transactions(id) { return (cur().txs.get(id) ?? []).map((t) => ({ ...t })); },
  async saveRows(id, rows: TxInput[]) {
    const p = page(id);
    const out: Tx[] = rows.map((r, i) => ({
      id: r.id ?? nextId++, page_id: id, row_order: i,
      equipment: r.equipment.map((e) => ({ equipment_no: e, in_list: /^(SC|RST)-?\d+$/i.test(e) })),
      issue_slip_no: r.issue_slip_no, requested_date: r.requested_date, approved_date: r.approved_date, quantity: r.quantity,
      balance_before: r.balance_before, remaining_balance: r.remaining_balance, issued_to: r.issued_to, remark: r.remark,
      source: r.id ? 'edited' : 'manual', uncertain: r.uncertain,
    }));
    cur().txs.set(id, out);
    p.tx_count = out.length;
    p.verify_state = 'not_verified'; p.verified_at = null; p.verified_by = null;
    if (out.length) p.is_empty = false;
    if (p.extract_state === 'none' || p.extract_state === 'pending') p.extract_state = 'manual';
    return out.map((t) => ({ ...t }));
  },
  async markEmpty(id, empty) {
    const p = page(id);
    if (empty && p.tx_count > 0) fail('Remove the transactions first');
    p.is_empty = empty; p.verify_state = 'not_verified';
    return { ...p };
  },
  async markVerified(id) {
    const p = page(id);
    const txs = cur().txs.get(id) ?? [];
    if (!txs.length && !p.is_empty) fail("This page can't be verified yet", [{ kind: 'no_transactions' }]);
    const blockers = txs.flatMap((t, i) => {
      const missing = settings.required_fields.filter((f) => {
        if (t.uncertain.includes(f)) return true;
        const v = f === 'equipment_no' ? (t.equipment.length ? 'x' : null) : (t as unknown as Record<string, unknown>)[f];
        return v === null || v === undefined || v === '';
      });
      return missing.length ? [{ kind: 'unresolved' as const, row: i + 1, fields: missing }] : [];
    });
    if (blockers.length) fail("This page can't be verified yet", blockers);
    p.verify_state = 'verified'; p.verified_by = 'operator'; p.verified_at = now();
    return { ...p };
  },
  async markUnverified(id) { const p = page(id); p.verify_state = 'not_verified'; return { ...p }; },
  async nextUnverified(after, sort) {
    const list = sorted(cur().pages, sort).filter((p) => p.verify_state !== 'verified');
    const i = after === null ? -1 : sorted(cur().pages, sort).findIndex((p) => p.id === after);
    const ordered = sorted(cur().pages, sort);
    const next = ordered.slice(i + 1).find((p) => p.verify_state !== 'verified') ?? list[0];
    return next && next.id !== after ? { ...next } : null;
  },
  async updateTags(id, pageNo, partNo) {
    const p = page(id);
    if (!pageNo.trim() || !partNo.trim()) fail('Page no and Part no are both required');
    if (p.part_no !== partNo.trim()) p.image_file = fileFor(partNo.trim(), cur().pages.filter((x) => x.id !== id).map((x) => x.image_file));
    p.page_no = pageNo.trim(); p.part_no = partNo.trim();
    markDuplicates(cur());
    return { ...p };
  },
  async rescanPage(id) {
    await sleep(1200);
    const p = page(id);
    cur().txs.set(id, []);
    Object.assign(p, { tx_count: 0, extract_state: 'none', is_empty: false, verify_state: 'not_verified', verified_at: null, verified_by: null });
    return { ...p };
  },
  async extractPage(id, emit): Promise<ExtractResult> {
    cancelled = false; tryNow = false;
    const p = page(id);
    p.extract_state = 'running';
    emit({ state: 'preparing' });
    if (await pause(700) === 'cancel') { p.extract_state = 'pending'; return result('cancelled'); }
    const finishOk = async (key: number): Promise<ExtractResult> => {
      emit({ state: 'calling', key_number: key, key_label: `Key ${key}`, attempt: 1 });
      emit({ state: 'keys', chips: chips(key) });
      if (await pause(1500) === 'cancel') { p.extract_state = 'pending'; return result('cancelled'); }
      if (scenario === 'empty') { cur().txs.set(id, []); p.extract_state = 'done'; p.tx_count = 0; return result('done', null, [], { key_label: `Key ${key}`, ms: 1500 }); }
      const rows = [mkTx(id, 0, { uncertain: ['approved_date'], approved_date: null }), mkTx(id, 1, { equipment: [{ equipment_no: 'ZZ-9', in_list: false }] })];
      cur().txs.set(id, rows); p.tx_count = rows.length; p.extract_state = 'done';
      p.extract_key_label = `Key ${key}`; p.extract_model = settings.model; p.extract_ms = 1500;
      return result('done', null, rows, { key_label: `Key ${key}`, ms: 1500 });
    };
    const giveUp = (r: ExtractResult) => { p.extract_state = 'pending'; return r; };
    const waitLoop = async (reason: string, keyNo: number, attempts: number): Promise<'ok' | 'cancel'> => {
      for (let a = 1; a <= attempts; a++) {
        emit({ state: 'calling', key_number: keyNo, key_label: `Key ${keyNo}`, attempt: a });
        if (await pause(500) === 'cancel') return 'cancel';
        if (a === attempts) break;
        if (await countdown(emit, a, attempts, reason, waitSeconds, keyNo) === 'cancel') return 'cancel';
      }
      return 'ok';
    };
    switch (scenario) {
      case 'server_error': {
        if (await waitLoop('Server error (503)', 1, 3) === 'cancel') return giveUp(result('cancelled'));
        emit({ state: 'switching', from_key_number: 1, from_label: 'Key 1', reason: 'gave_up', resets_at: null, to_key_number: 2, to_label: 'Key 2' });
        await pause(900);
        return finishOk(1);
      }
      case 'daily_limit':
        emit({ state: 'calling', key_number: 1, key_label: 'Key 1', attempt: 1 });
        await pause(600);
        emit({ state: 'switching', from_key_number: 1, from_label: 'Key 1', reason: 'daily_limit', resets_at: new Date(Date.now() + 5 * 3600e3).toISOString(), to_key_number: 3, to_label: 'Key 3' });
        emit({ state: 'keys', chips: chips(null, { 1: 'daily_limit', 3: 'in_use' }) });
        await pause(1200);
        return finishOk(1);
      case 'bad_answer':
        emit({ state: 'calling', key_number: 1, key_label: 'Key 1', attempt: 1 });
        await pause(600);
        emit({ state: 'bad_answer_retry', key_number: 1, key_label: 'Key 1', retry: 1, of: 1 });
        await pause(1200);
        return finishOk(1);
      case 'invalid_key':
        emit({ state: 'calling', key_number: 3, key_label: 'Key 3', attempt: 1 });
        await pause(500);
        emit({ state: 'invalid_key', key_number: 3, key_label: 'Key 3' });
        await pause(1200);
        return finishOk(1);
      case 'all_failed': {
        for (const k of [1, 2]) if (await waitLoop('Server error (503)', k, 3) === 'cancel') return giveUp(result('cancelled'));
        return giveUp(result('all_failed', 'Extraction failed on all 2 keys after 3 attempts each. Last error: Server error 503'));
      }
      case 'no_internet':
        if (await waitLoop('No connection', 1, 3) === 'cancel') return giveUp(result('cancelled'));
        return giveUp(result('no_internet', 'No internet connection. Other keys were not tried.'));
      case 'all_unavailable':
        emit({ state: 'keys', chips: chips(null, { 1: 'daily_limit', 2: 'daily_limit', 3: 'invalid' }) });
        await pause(500);
        return giveUp(result('all_unavailable', null, [], { next_available: new Date(Date.now() + 5 * 3600e3 + 20 * 60e3).toISOString() }));
      case 'model_not_found':
        await pause(500);
        return giveUp(result('model_not_found', `models/${settings.model} is not found`));
      default:
        return finishOk(1);
    }
  },
  async extractTryNow() { tryNow = true; },
  async extractCancel() { cancelled = true; },
  async recentLog(pageId) {
    return [
      { at: now(), book: current, page_id: pageId, key_label: 'Key 1', event: 'extract_failed', details: 'Server error 503' },
      { at: now(), book: current, page_id: pageId, key_label: 'Key 1', event: 'extracted', details: '2 rows in 4200 ms' },
    ];
  },
  async unlock(pw) {
    if (pw !== PASSWORD) fail('Wrong password.');
    unlockedUntil = Date.now() + settings.unlock_minutes * 60e3;
  },
  async lock() { unlockedUntil = 0; },
  async unlockState() { return Date.now() < unlockedUntil; },
  async getSettings() { return { ...settings }; },
  async saveSettings(s) {
    requireUnlock();
    if (s.retry_attempts < 1) fail('Attempts per key must be between 1 and 50');
    settings = { ...s };
  },
  async keys() { return keys.map(({ secret: _s, ...k }) => k); },
  async addKey(label, secret) {
    requireUnlock();
    if (!secret.trim()) fail('Paste the API key');
    const number = Math.max(0, ...keys.map((k) => k.number)) + 1;
    keys.push({ number, label: label.trim() || `Key ${number}`, state: 'available', available_at: null, last_used: null, last_error: null, has_secret: true, hint: secret.trim().slice(-4), secret });
    return number;
  },
  async updateKey(number, label, secret) {
    requireUnlock();
    const k = keys.find((x) => x.number === number) ?? fail('That key does not exist');
    k.label = label;
    if (secret?.trim()) { k.secret = secret; k.hint = secret.trim().slice(-4); k.state = 'available'; k.available_at = null; k.last_error = null; }
  },
  async deleteKey(number) { requireUnlock(); keys = keys.filter((k) => k.number !== number); },
  async instruction() { return { version: instructionVersion, text: instructionText }; },
  async saveInstruction(text) { requireUnlock(); if (!text.trim()) fail('The instruction cannot be empty'); instructionText = text; instructionVersion = (instructionVersion ?? 0) + 1; return instructionVersion; },
  async resetInstruction() { requireUnlock(); instructionText = '# ROLE\nYou read handwritten CPA stock register pages...\n\nKnown equipment numbers:\n{{EQUIPMENT_LIST}}\n'; instructionVersion = (instructionVersion ?? 0) + 1; return instructionVersion; },
  async equipmentCount() { return equipmentCount; },
  async equipmentPreview() {
    await sleep(500);
    return { sheet: 'Sheet1', headers: ['SL', 'Equipment No', 'Equipment Name', 'Load Capacity'], rows: [['1', 'RST-4527', 'KONECRANES REACHSTACKER', '45 TON'], ['2', 'SC-145', 'TEREX STRADDLE CARRIER', '40 TON'], ['3', 'SC-146', 'TEREX STRADDLE CARRIER', '40 TON']] };
  },
  async equipmentImport() { requireUnlock(); await sleep(600); equipmentCount = 53; return { imported: 53, skipped: [[14, 'no equipment number']], duplicates: ['rst4527'] }; },
  async exportAll(_path, onProgress) {
    for (let i = 1; i <= 3; i++) { onProgress({ step: i, total: 3, message: ['Writing Pages', 'Writing Transactions', 'Writing Overview'][i - 1] }); await sleep(500); }
  },
  async pickFolder() { return 'D:\\CPA\\Register Books'; },
  async pickOpenFile() { return 'D:\\CPA\\equipment.xlsx'; },
  async pickSaveFile(name) { return 'D:\\CPA\\Register Books\\' + name; },
};
