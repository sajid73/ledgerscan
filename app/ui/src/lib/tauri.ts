import { invoke, Channel } from '@tauri-apps/api/core';
import { open, save } from '@tauri-apps/plugin-dialog';
import type { Api } from './api';
import type { ExportProgress, ExtractEvent } from './types';

const c = <T>(cmd: string, args?: Record<string, unknown>) => invoke<T>(cmd, args);

export const tauriApi: Api = {
  overview: () => c('overview'),
  scannerRefresh: () => c('scanner_refresh'),
  createBook: (name) => c('create_book', { name }),
  renameBook: (oldName, newName) => c('rename_book', { oldName, newName }),
  openBook: (name) => c('open_book', { name }),
  closeBook: () => c('close_book'),
  pages: (sort) => c('pages', { sort }),
  groups: () => c('groups'),
  pageImage: (id) => c('page_image', { id }),
  planName: (partNo) => c('plan_name', { partNo }),
  suggest: (query) => c('suggest', { query }),
  scanPreview: () => c('scan_preview'),
  discardScan: () => c('discard_scan'),
  saveScan: (pageNo, partNo) => c('save_scan', { pageNo, partNo }),
  getPage: (id) => c('get_page', { id }),
  transactions: (id) => c('transactions', { id }),
  saveRows: (id, rows) => c('save_rows', { id, rows }),
  markEmpty: (id, empty) => c('mark_empty', { id, empty }),
  markVerified: (id) => c('mark_verified', { id }),
  markUnverified: (id) => c('mark_unverified', { id }),
  nextUnverified: (afterId, sort) => c('next_unverified', { afterId, sort }),
  updateTags: (id, pageNo, partNo) => c('update_tags', { id, pageNo, partNo }),
  rescanPage: (id) => c('rescan_page', { id }),
  extractPage: (id, onEvent) => {
    const ch = new Channel<ExtractEvent>();
    ch.onmessage = onEvent;
    return c('extract_page', { id, onEvent: ch });
  },
  extractTryNow: () => c('extract_try_now'),
  extractCancel: () => c('extract_cancel'),
  recentLog: (pageId) => c('recent_log', { pageId }),
  unlock: (password) => c('unlock', { password }),
  lock: () => c('lock'),
  unlockState: () => c('unlock_state'),
  getSettings: () => c('get_settings'),
  saveSettings: (settings) => c('save_settings', { settings }),
  keys: () => c('keys'),
  addKey: (label, secret) => c('add_key', { label, secret }),
  updateKey: (number, label, secret) => c('update_key', { number, label, secret }),
  deleteKey: (number) => c('delete_key', { number }),
  instruction: () => c('instruction'),
  saveInstruction: (text) => c('save_instruction', { text }),
  resetInstruction: () => c('reset_instruction'),
  equipmentCount: () => c('equipment_count'),
  equipmentPreview: (path, sheet) => c('equipment_preview', { path, sheet }),
  equipmentImport: (path, sheet, numberCol, keepCols) => c('equipment_import', { path, sheet, numberCol, keepCols }),
  exportAll: (path, onProgress) => {
    const ch = new Channel<ExportProgress>();
    ch.onmessage = onProgress;
    return c('export_all', { path, onProgress: ch });
  },
  pickFolder: async () => {
    const r = await open({ directory: true, multiple: false });
    return typeof r === 'string' ? r : null;
  },
  pickOpenFile: async (extensions) => {
    const r = await open({ multiple: false, filters: [{ name: 'Files', extensions }] });
    return typeof r === 'string' ? r : null;
  },
  pickSaveFile: async (defaultName) => {
    const r = await save({ defaultPath: defaultName, filters: [{ name: 'Excel workbook', extensions: ['xlsx'] }] });
    return r ?? null;
  },
};
