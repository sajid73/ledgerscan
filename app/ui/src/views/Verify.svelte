<script lang="ts">
  import { onMount } from 'svelte';
  import type { Api } from '../lib/api';
  import { blockersOf, errorText } from '../lib/api';
  import type { Blocker, ExtractEvent, ExtractResult, Field, KeyChip, LogRow, Page, Settings, SortKey, TxInput } from '../lib/types';
  import { FIELD_LABELS, emptyTxInput, toInput } from '../lib/types';
  import { describe, type Action } from '../lib/status';
  import ImageViewer from '../lib/ImageViewer.svelte';
  import PartCombo from '../lib/PartCombo.svelte';
  import StatusPanel from '../lib/StatusPanel.svelte';
  import TxTable from '../lib/TxTable.svelte';
  import Modal from '../lib/Modal.svelte';
  import Confirm from '../lib/Confirm.svelte';

  let { api, notify, fail, go, bookName, pageId, sort, back }: { api: Api; notify: (t: string, bad?: boolean) => void; fail: (e: unknown) => void; go: (v: any, o?: any) => void; bookName: string; pageId: number | null; sort: SortKey; back: string } = $props();

  let page = $state<Page | null>(null);
  let rows = $state<TxInput[]>([]);
  let known = $state<Record<string, boolean>>({});
  let image = $state<string | null>(null);
  let settings = $state<Settings | null>(null);
  let loading = $state(true);
  let ev = $state<ExtractEvent | null>(null);
  let chips = $state<KeyChip[]>([]);
  let result = $state<ExtractResult | null>(null);
  let running = $state(false);
  let elapsed = $state(0);
  let log = $state<LogRow[]>([]);
  let logOpen = $state(false);
  let blockers = $state<Blocker[]>([]);
  let saving = $state<'idle' | 'saving' | 'saved'>('idle');
  let pageNoEdit = $state('');
  let partNoEdit = $state('');
  let manualRows = $state<TxInput[] | null>(null);
  let confirm = $state<null | 'empty' | 'extract' | 'rescan' | 'unverify'>(null);
  let allDone = $state(false);
  let tick: ReturnType<typeof setInterval> | undefined;

  const required = $derived(settings?.required_fields ?? []);
  const blockedMap = $derived.by(() => {
    const m: Record<number, Field[]> = {};
    for (const b of blockers) if (b.kind === 'unresolved') m[b.row] = b.fields;
    return m;
  });
  const review = $derived(rows.reduce((n, r) => n + r.uncertain.length, 0));
  const balanceWarn = $derived(rows.filter((r) => r.balance_before !== null && r.quantity !== null && r.remaining_balance !== null && Math.abs(r.balance_before - r.quantity - r.remaining_balance) > 1e-6).length);
  const panel = $derived(page ? describe({ running, event: ev, elapsed, result, page, rowCount: rows.length, model: settings?.model ?? '', reviewCount: review, balanceWarnings: balanceWarn, maxAttempts: settings?.retry_attempts ?? 5 }) : null);

  async function load(id: number | null) {
    loading = true; result = null; ev = null; chips = []; blockers = []; allDone = false; logOpen = false;
    try {
      settings = await api.getSettings();
      let target = id;
      if (target === null) {
        const n = await api.nextUnverified(null, sort);
        if (!n) {
          const all = await api.pages(sort);
          if (!all.length) { loading = false; return; }
          allDone = true;
          target = all[0].id;
        } else target = n.id;
      }
      page = await api.getPage(target);
      const txs = await api.transactions(target);
      rows = txs.map(toInput);
      known = Object.fromEntries(txs.flatMap((t) => t.equipment.map((e) => [e.equipment_no, e.in_list])));
      pageNoEdit = page.page_no; partNoEdit = page.part_no;
      image = await api.pageImage(target);
      loading = false;
      if (txs.length === 0 && !page.is_empty && page.extract_state === 'none') startExtract();
    } catch (e) { fail(e); loading = false; }
  }
  onMount(() => { load(pageId); return () => clearInterval(tick); });

  async function startExtract() {
    if (!page || running) return;
    const id = page.id;
    running = true; result = null; ev = { state: 'preparing' }; elapsed = 0; chips = [];
    clearInterval(tick); tick = setInterval(() => (elapsed += 1), 1000);
    try {
      const r = await api.extractPage(id, (e) => { if (e.state === 'keys') chips = e.chips; else ev = e; });
      result = r;
      page = await api.getPage(id);
      if (r.outcome === 'done') {
        rows = r.rows.map(toInput);
        known = Object.fromEntries(r.rows.flatMap((t) => t.equipment.map((e) => [e.equipment_no, e.in_list])));
      }
      if (r.outcome === 'cancelled' || r.outcome === 'all_failed') manualRows = rows.map((x) => ({ ...x }));
    } catch (e) { fail(e); }
    clearInterval(tick); running = false; ev = null;
    try { log = await api.recentLog(id); } catch { /* optional */ }
  }

  async function persist(): Promise<boolean> {
    if (!page) return false;
    saving = 'saving';
    try {
      const txs = await api.saveRows(page.id, rows);
      txs.forEach((t, i) => { if (rows[i]) rows[i].id = t.id; });
      known = { ...known, ...Object.fromEntries(txs.flatMap((t) => t.equipment.map((e) => [e.equipment_no, e.in_list]))) };
      page = await api.getPage(page.id);
      saving = 'saved'; blockers = [];
      return true;
    } catch (e) { fail(e); saving = 'idle'; return false; }
  }

  async function markVerified() {
    if (!page) return;
    if (!(await persist())) return;
    try {
      page = await api.markVerified(page.id);
      notify(`Page ${page.page_no} verified`);
      const n = await api.nextUnverified(page.id, sort);
      if (n) await load(n.id); else { allDone = true; notify('All pages in this book are verified.'); }
    } catch (e) {
      const b = blockersOf(e);
      if (b) blockers = b; else fail(e);
    }
  }
  async function saveTags() {
    if (!page) return;
    try { page = await api.updateTags(page.id, pageNoEdit, partNoEdit); pageNoEdit = page.page_no; partNoEdit = page.part_no; notify(`Saved as ${page.image_file}`); } catch (e) { fail(e); }
  }
  async function markEmpty() { if (!page) return; confirm = null; try { page = await api.markEmpty(page.id, true); result = null; } catch (e) { fail(e); } }
  async function clearEmpty() { if (!page) return; try { page = await api.markEmpty(page.id, false); } catch (e) { fail(e); } }
  async function rescan() {
    if (!page) return; confirm = null;
    running = false;
    try { notify('Scanning…'); page = await api.rescanPage(page.id); rows = []; image = await api.pageImage(page.id); result = null; notify('Page re-scanned. Old rows were cleared.'); } catch (e) { fail(e); }
  }
  async function unverify() { if (!page) return; confirm = null; try { page = await api.markUnverified(page.id); } catch (e) { fail(e); } }
  async function next() {
    if (!page) return;
    const n = await api.nextUnverified(page.id, sort);
    if (n) await load(n.id); else notify('No other unverified pages.');
  }
  async function saveManual() {
    if (!page || !manualRows) return;
    rows = manualRows; manualRows = null;
    if (await persist()) notify('Transactions saved. Check them, then Mark Verified.');
  }

  function act(a: Action) {
    switch (a) {
      case 'cancel': api.extractCancel(); break;
      case 'try_now':
        if (running) api.extractTryNow(); else startExtract();
        break;
      case 'enter_manually': manualRows = rows.map((x) => ({ ...x })); break;
      case 'extract_again':
      case 'try_extraction_again':
        if (rows.length) confirm = 'extract'; else startExtract();
        break;
      case 'add_row': rows = [...rows, emptyTxInput()]; break;
      case 'mark_empty': confirm = 'empty'; break;
      case 'open_settings': go('settings'); break;
    }
  }
  async function toggleLog() { logOpen = !logOpen; if (logOpen && page) try { log = await api.recentLog(page.id); } catch { /* ignore */ } }
  const tagsChanged = $derived(!!page && (pageNoEdit.trim() !== page.page_no || partNoEdit.trim() !== page.part_no));
  const canVerify = $derived(!!page && !running && (rows.length > 0 || page.is_empty) && page.verify_state !== 'verified');
</script>

<div class="topbar">
  <button onclick={() => go('book')}>← Book</button>
  <h1>Verification · {bookName}</h1>
  {#if page}<span class="muted">{page.image_file}</span>
    {#if page.verify_state === 'verified'}<span class="chip ok">Verified</span>{:else}<span class="chip grey">Not verified</span>{/if}
    {#if page.is_empty}<span class="chip info">Empty page</span>{/if}
  {/if}
  <div class="grow"></div>
  <button onclick={() => go('settings')}>Settings</button>
</div>
<div style="flex:1; min-height:0">
  {#if loading}<div class="content"><span class="spin"></span> Loading page…</div>
  {:else if !page}<div class="content"><div class="card">This book has no pages to verify yet.</div></div>
  {:else}
    <div class="split">
      <div class="left">
        {#if allDone}<div class="banner ok">All pages in this book are verified.</div>{/if}
        <div class="card row wrap" style="margin-bottom:12px; align-items:flex-end">
          <div class="field" style="width:100px"><label for="vpg">Page no</label><input id="vpg" bind:value={pageNoEdit} /></div>
          <div class="field" style="width:200px"><label for="vpart">Part no</label><PartCombo {api} bind:value={partNoEdit} id="vpart" /></div>
          <button onclick={saveTags} disabled={!tagsChanged || !pageNoEdit.trim() || !partNoEdit.trim()}>Save numbers</button>
          {#if page.duplicate_page_no}<span class="chip warn">another page has this page no</span>{/if}
        </div>

        {#if panel}<StatusPanel state={panel} {chips} onaction={act} onlog={toggleLog} {logOpen} {log} />{/if}

        {#if blockers.length}
          <div class="banner bad" role="alert">
            <strong>This page can't be verified yet.</strong>
            <ul style="margin:4px 0 0; padding-left:18px">
              {#each blockers as b}
                {#if b.kind === 'no_transactions'}<li>Add at least one transaction, or mark the page as empty.</li>
                {:else}<li>Row {b.row}: confirm or fill {b.fields.map((f) => FIELD_LABELS[f]).join(', ')}</li>{/if}
              {/each}
            </ul>
          </div>
        {/if}

        <TxTable bind:rows {required} quantityMode={settings?.quantity_mode ?? 'whole'} {known} blocked={blockedMap} onchange={persist} readonly={running} />
        <div class="small muted" style="margin-top:6px; min-height:18px">{saving === 'saving' ? 'Saving…' : saving === 'saved' ? 'All changes saved' : ''}</div>

        <div class="row wrap" style="margin-top:10px">
          {#if rows.length === 0 && !page.is_empty && !running}<button onclick={() => (confirm = 'empty')}>Mark page as empty</button>{/if}
          {#if page.is_empty}<button onclick={clearEmpty}>Remove empty mark</button>{/if}
          <button onclick={() => (confirm = 'rescan')} disabled={running}>Re-scan page</button>
          <div class="grow"></div>
          <button onclick={next} disabled={running}>Next unverified</button>
          {#if page.verify_state === 'verified'}
            <button onclick={() => (confirm = 'unverify')}>Mark not verified</button>
          {:else}
            <button class="primary" onclick={markVerified} disabled={!canVerify}>Mark Verified</button>
          {/if}
        </div>
        {#if !canVerify && page.verify_state !== 'verified' && !running}<div class="small muted" style="margin-top:6px">Mark Verified needs at least one transaction, or the page marked as empty.</div>{/if}
      </div>
      <div class="right"><ImageViewer src={image} /></div>
    </div>
  {/if}
</div>

{#if manualRows}
  <Modal title="Enter transactions by hand" wide onclose={() => (manualRows = null)}>
    <p class="muted" style="margin-top:0">Read the image and add each consumption transaction. You can verify the page afterwards.</p>
    <TxTable bind:rows={manualRows} {required} quantityMode={settings?.quantity_mode ?? 'whole'} {known} />
    <div class="row" style="justify-content:flex-end; margin-top:14px"><button onclick={() => (manualRows = null)}>Cancel</button><button class="primary" onclick={saveManual}>Save transactions</button></div>
  </Modal>
{/if}
{#if confirm === 'empty'}<Confirm title="Mark this page as empty?" text="This page has no consumption transactions? You still need to click Mark Verified afterwards." onyes={markEmpty} onno={() => (confirm = null)} />{/if}
{#if confirm === 'extract'}<Confirm title="Extract again?" text="The current rows on this page will be replaced by the new extraction, and the page will no longer be verified." yes="Replace rows and extract" danger onyes={() => { confirm = null; startExtract(); }} onno={() => (confirm = null)} />{/if}
{#if confirm === 'rescan'}<Confirm title="Re-scan this page?" text="The image is replaced and the extraction, rows and verification of this page are cleared." yes="Scan again" danger onyes={rescan} onno={() => (confirm = null)} />{/if}
{#if confirm === 'unverify'}<Confirm title="Mark as not verified?" text="The page goes back to the unverified list." onyes={unverify} onno={() => (confirm = null)} />{/if}
