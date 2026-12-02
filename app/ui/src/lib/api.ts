import type {
  ApiError, BookSummary, ExportProgress, ExtractEvent, ExtractResult, ImportReport, KeyView, LogRow, OpenInfo,
  Overview, Page, PartGroup, ScannerStatus, Settings, SheetPreview, SortKey, Suggestion, Tx, TxInput,
} from './types';

export interface Api {
  overview(): Promise<Overview>;
  scannerRefresh(): Promise<ScannerStatus>;
  createBook(name: string): Promise<void>;
  renameBook(oldName: string, newName: string): Promise<void>;
  openBook(name: string): Promise<OpenInfo>;
  closeBook(): Promise<void>;
  pages(sort: SortKey): Promise<Page[]>;
  groups(): Promise<PartGroup[]>;
  pageImage(id: number): Promise<string>;
  planName(partNo: string): Promise<string>;
  suggest(query: string): Promise<Suggestion[]>;
  scanPreview(): Promise<string>;
  discardScan(): Promise<void>;
  saveScan(pageNo: string, partNo: string): Promise<Page>;
  getPage(id: number): Promise<Page>;
  transactions(id: number): Promise<Tx[]>;
  saveRows(id: number, rows: TxInput[]): Promise<Tx[]>;
  markEmpty(id: number, empty: boolean): Promise<Page>;
  markVerified(id: number): Promise<Page>;
  markUnverified(id: number): Promise<Page>;
  nextUnverified(afterId: number | null, sort: SortKey): Promise<Page | null>;
  updateTags(id: number, pageNo: string, partNo: string): Promise<Page>;
  rescanPage(id: number): Promise<Page>;
  extractPage(id: number, onEvent: (e: ExtractEvent) => void): Promise<ExtractResult>;
  extractTryNow(): Promise<void>;
  extractCancel(): Promise<void>;
  recentLog(pageId: number): Promise<LogRow[]>;
  unlock(password: string): Promise<void>;
  lock(): Promise<void>;
  unlockState(): Promise<boolean>;
  getSettings(): Promise<Settings>;
  saveSettings(s: Settings): Promise<void>;
  keys(): Promise<KeyView[]>;
  addKey(label: string, secret: string): Promise<number>;
  updateKey(number: number, label: string, secret: string | null): Promise<void>;
  deleteKey(number: number): Promise<void>;
  instruction(): Promise<{ version: number | null; text: string }>;
  saveInstruction(text: string): Promise<number>;
  resetInstruction(): Promise<number>;
  equipmentCount(): Promise<number>;
  equipmentPreview(path: string, sheet: string | null): Promise<SheetPreview>;
  equipmentImport(path: string, sheet: string | null, numberCol: number, keepCols: number[]): Promise<ImportReport>;
  exportAll(path: string, onProgress: (p: ExportProgress) => void): Promise<void>;
  pickFolder(): Promise<string | null>;
  pickOpenFile(extensions: string[]): Promise<string | null>;
  pickSaveFile(defaultName: string): Promise<string | null>;
}

export function errorText(e: unknown): string {
  if (e && typeof e === 'object' && 'message' in e) return String((e as ApiError).message);
  return String(e);
}

export function blockersOf(e: unknown): ApiError['blockers'] {
  return e && typeof e === 'object' && 'blockers' in e ? (e as ApiError).blockers : undefined;
}

export type { BookSummary };

let impl: Api | null = null;
export async function loadApi(): Promise<Api> {
  if (impl) return impl;
  const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
  impl = inTauri ? (await import('./tauri')).tauriApi : (await import('./mock')).mockApi;
  return impl;
}
export const isMock = () => !(typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window);
