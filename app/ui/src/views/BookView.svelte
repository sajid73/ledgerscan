<script lang="ts">
  import type { Api } from '../lib/api';
  import type { Page, PartGroup, SortKey } from '../lib/types';
  import Confirm from '../lib/Confirm.svelte';

  let { api, notify, fail, go, bookName, sort = $bindable('page_no') }: { api: Api; notify: (t: string, bad?: boolean) => void; fail: (e: unknown) => void; go: (v: any, o?: any) => void; bookName: string; sort: SortKey } = $props();
  let grouped = $state(true);
  let groups = $state<PartGroup[]>([]);
  let flat = $state<Page[]>([]);
  let loading = $state(true);
  let confirmComplete = $state(false);

  async function load() {
    loading = true;
    try { groups = await api.groups(); flat = await api.pages(sort); } catch (e) { fail(e); }
    loading = false;
  }
  load();
  $effect(() => { sort; load(); });

  async function close() { try { await api.closeBook(); go('home'); } catch (e) { fail(e); } }
  const total = $derived(flat.length);
  const verified = $derived(flat.filter((p) => p.verify_state === 'verified').length);
</script>

{#snippet row(p: Page)}
  <tr>
    <td>{p.page_no}{#if p.duplicate_page_no} <span class="chip warn" title="Another page has this page number">duplicate page no</span>{/if}</td>
    <td>{p.part_no}</td>
    <td class="muted small">{p.image_file}</td>
    <td>
      {#if p.verify_state === 'verified'}<span class="chip ok">Verified</span>
      {:else}<span class="chip grey">Not verified</span>{/if}
      {#if p.is_empty} <span class="chip info">Empty</span>{/if}
      {#if p.extract_state === 'pending'} <span class="chip warn">Extraction pending</span>{/if}
    </td>
    <td>{p.tx_count}</td>
    <td style="text-align:right"><button class="small" onclick={() => go('verify', { page: p.id })}>{p.verify_state === 'verified' ? 'View' : 'Verify'}</button></td>
  </tr>
{/snippet}

<div class="topbar">
  <button onclick={() => (confirmComplete = true)}>← Close book</button>
  <h1>{bookName}</h1>
  <span class="muted">{verified} of {total} pages verified</span>
  <div class="grow"></div>
  <button onclick={() => go('settings')}>Settings</button>
  <button onclick={() => go('verify', { page: null })} disabled={total === 0}>Start Verification</button>
  <button class="primary" onclick={() => go('scan')}>Start Scanning</button>
</div>
<div class="content">
  <div class="row wrap" style="margin-bottom:10px">
    <label for="sortsel" class="muted">Sort by</label>
    <select id="sortsel" bind:value={sort}><option value="page_no">Page number</option><option value="part_no">Part number</option></select>
    <label class="row" style="gap:4px"><input type="checkbox" bind:checked={grouped} /> Group by part number</label>
  </div>
  {#if loading}<span class="spin"></span> Loading pages…
  {:else if total === 0}
    <div class="card"><strong>No pages yet.</strong> <span class="muted">Click Start Scanning to scan the first page.</span></div>
  {:else}
    <div class="card" style="padding:0">
      <table>
        <thead><tr><th>Page no</th><th>Part no</th><th>Image file</th><th>Status</th><th>Rows</th><th></th></tr></thead>
        <tbody>
          {#if grouped}
            {#each groups as g}
              <tr class="group-h"><td colspan="6">Part {g.part_no} · {g.pages.length} page{g.pages.length === 1 ? '' : 's'}</td></tr>
              {#each g.pages as p (p.id)}{@render row(p)}{/each}
            {/each}
          {:else}
            {#each flat as p (p.id)}{@render row(p)}{/each}
          {/if}
        </tbody>
      </table>
    </div>
  {/if}
</div>

{#if confirmComplete}
  <Confirm title="Close this book?" text="The book is saved and closed. You can copy the root folder safely after this." yes="Close book" onyes={close} onno={() => (confirmComplete = false)} />
{/if}
