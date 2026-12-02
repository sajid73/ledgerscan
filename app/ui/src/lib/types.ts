export type Field =
  | 'equipment_no' | 'issue_slip_no' | 'requested_date' | 'approved_date' | 'quantity'
  | 'issued_to' | 'remark' | 'balance_before' | 'remaining_balance';

export const FIELD_LABELS: Record<Field, string> = {
  equipment_no: 'Equipment no',
  issue_slip_no: 'Issue slip no',
  requested_date: 'Requested date',
  approved_date: 'Approved date',
  quantity: 'Quantity',
  issued_to: 'Issued to',
  remark: 'Remark',
  balance_before: 'Balance before',
  remaining_balance: 'Remaining balance',
};
export const ALL_FIELDS = Object.keys(FIELD_LABELS) as Field[];

export type ExtractState = 'none' | 'running' | 'pending' | 'done' | 'manual';
export type VerifyState = 'not_verified' | 'verified';
export type SortKey = 'page_no' | 'part_no';

export interface Page {
  id: number;
  page_no: string;
  part_no: string;
  image_file: string;
  scanned_at: string;
  extract_state: ExtractState;
  extract_model: string | null;
  extract_key_label: string | null;
  extract_ms: number | null;
  extracted_at: string | null;
  is_empty: boolean;
  verify_state: VerifyState;
  verified_by: string | null;
  verified_at: string | null;
  tx_count: number;
  duplicate_page_no: boolean;
}

export interface PartGroup { part_no: string; pages: Page[] }
export interface EquipmentRef { equipment_no: string; in_list: boolean }

export interface Tx {
  id: number;
  page_id: number;
  row_order: number;
  equipment: EquipmentRef[];
  issue_slip_no: string | null;
  requested_date: string | null;
  approved_date: string | null;
  quantity: number | null;
  balance_before: number | null;
  remaining_balance: number | null;
  issued_to: string | null;
  remark: string | null;
  source: 'extracted' | 'manual' | 'edited';
  uncertain: Field[];
}

/** What the table edits. Equipment is a list of typed numbers. */
export interface TxInput {
  id: number | null;
  equipment: string[];
  issue_slip_no: string | null;
  requested_date: string | null;
  approved_date: string | null;
  quantity: number | null;
  balance_before: number | null;
  remaining_balance: number | null;
  issued_to: string | null;
  remark: string | null;
  uncertain: Field[];
}

export interface BookSummary { name: string; pages: number; verified: number; empty_pages: number; error: string | null }
export interface BookStats { pages: number; verified: number; empty_pages: number; with_transactions: number }
export interface OpenInfo { name: string; stats: BookStats; missing_files: string[]; completed_renames: number }
export interface Suggestion { part_no: string; pages: number; is_previous: boolean }

export interface ScannerStatus { state: 'ready' | 'none' | 'error'; name: string | null; message: string | null }
export interface Overview {
  scanner: ScannerStatus;
  root: string | null;
  root_warnings: string[];
  books: BookSummary[];
}

export type Blocker = { kind: 'no_transactions' } | { kind: 'unresolved'; row: number; fields: Field[] };
export interface ApiError { message: string; blockers?: Blocker[] }

export type KeyState = 'available' | 'daily_limit' | 'invalid';
export interface KeyView {
  number: number; label: string; state: KeyState; available_at: string | null;
  last_used: string | null; last_error: string | null; has_secret: boolean; hint: string;
}

export interface Settings {
  root_folder: string | null;
  quantity_mode: 'whole' | 'fractional';
  model: string;
  required_fields: Field[];
  retry_attempts: number;
  retry_wait_seconds: number;
  unlock_minutes: number;
}

export type ChipStatus = 'ready' | 'in_use' | 'retrying' | 'daily_limit' | 'invalid' | 'failed' | 'not_tried' | 'used';
export interface KeyChip { number: number; label: string; status: ChipStatus; note: string | null }

export type ExtractEvent =
  | { state: 'preparing' }
  | { state: 'calling'; key_number: number; key_label: string; attempt: number }
  | { state: 'waiting'; key_number: number; key_label: string; attempt: number; max_attempts: number; seconds_left: number; wait_seconds: number; reason: string; key_change_in_seconds: number; worst_case_seconds: number }
  | { state: 'switching'; from_key_number: number; from_label: string; reason: 'daily_limit' | 'other_limit' | 'gave_up'; resets_at: string | null; to_key_number: number | null; to_label: string | null }
  | { state: 'bad_answer_retry'; key_number: number; key_label: string; retry: number; of: number }
  | { state: 'invalid_key'; key_number: number; key_label: string }
  | { state: 'keys'; chips: KeyChip[] };

export type OutcomeKind = 'done' | 'cancelled' | 'no_internet' | 'no_keys' | 'all_failed' | 'all_unavailable' | 'model_not_found' | 'rejected';
export interface ExtractResult {
  outcome: OutcomeKind;
  message: string | null;
  next_available: string | null;
  key_label: string | null;
  ms: number | null;
  rows: Tx[];
}

export interface LogRow { at: string; book: string | null; page_id: number | null; key_label: string | null; event: string; details: string | null }

export interface SheetPreview { sheet: string; headers: string[]; rows: string[][] }
export interface ImportReport { imported: number; skipped: [number, string][]; duplicates: string[] }
export interface ExportProgress { step: number; total: number; message: string }

export const emptyTxInput = (): TxInput => ({
  id: null, equipment: [], issue_slip_no: null, requested_date: null, approved_date: null,
  quantity: null, balance_before: null, remaining_balance: null, issued_to: null, remark: null, uncertain: [],
});
export const toInput = (t: Tx): TxInput => ({
  id: t.id, equipment: t.equipment.map((e) => e.equipment_no), issue_slip_no: t.issue_slip_no,
  requested_date: t.requested_date, approved_date: t.approved_date, quantity: t.quantity,
  balance_before: t.balance_before, remaining_balance: t.remaining_balance, issued_to: t.issued_to,
  remark: t.remark, uncertain: [...t.uncertain],
});
