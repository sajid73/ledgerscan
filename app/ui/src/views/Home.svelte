<script lang="ts">
  import type { Api } from '../lib/api';
  import { errorText } from '../lib/api';
  import type { Overview, ExportProgress } from '../lib/types';
  import Modal from '../lib/Modal.svelte';

  let { api, notify, fail, go }: { api: Api; notify: (t: string, bad?: boolean) => void; fail: (e: unknown) => void; go: (v: any, o?: any) => void } = $props();
  let ov = $state<Overview | null>(null);
  let loading = $state(true);
  let scanning = $state(false);
  let newName = $state('');
  let creating = $state(false);
  let renaming = $state<string | null>(null);
  let renameTo = $state('');
  let openingName = $state<string | null>(null);
  let exportState = $state<{ progress: ExportProgress | null; done: string | null; error: string | null; path: string } | null>(null);

  async function load() { loading = true; try { ov = await api.overview(); } catch (e) { fail(e); } loading = false; }
  load();

  async function refreshScanner() {
    scanning = true;
    try { const s = await api.scannerRefresh(); if (ov) ov = { ...ov, scanner: s }; } catch (e) { fail(e); }
    scanning = false;
  }
  async function create() {
    try { await api.createBook(newName); const n = newName.trim(); newName = ''; creating = false; await load(); notify(`Created “${n}”`); } catch (e) { fail(e); }
  }
  async function rename() {
    if (!renaming) return;
    try { await api.renameBook(renaming, renameTo); renaming = null; await load(); } catch (e) { fail(e); }
  }
  async function open(name: string) {
    openingName = name;
    try {
      const info = await api.openBook(name);
      if (info.missing_files.length) notify(`${info.missing_files.length} image file(s) are missing from this book's folder.`, true);
      else if (info.completed_renames) notify(`Finished ${info.completed_renames} interrupted rename(s).`);
      go('book', { book: name });
    } catch (e) { fail(e); }
    openingName = null;
  }
  async function exportAll() {
    const path = await api.pickSaveFile('Register Books export.xlsx');
    if (!path) return;
    exportState = { progress: null, done: null, error: null, path };
    try {
      await api.exportAll(path, (p) => { if (exportState) exportState = { ...exportState, progress: p }; });
      exportState = { ...exportState!, done: path };
    } catch (e) { exportState = { ...exportState!, error: errorText(e) }; }
  }
</script>

<div class="topbar">
  <h1>Register Scanner</h1>
  <div class="grow"></div>
  <button onclick={() => go('settings')}>Settings</button>
</div>
<div class="content">
  {#if loading && !ov}<span class="spin"></span> Loading…{:else if ov}
    <div class="card" style="margin-bottom:14px">
      <div class="row wrap">
        <div class="grow">
          <h2>Scanner</h2>
          {#if scanning}<span class="spin"></span> Looking for the scanner…
          {:else if ov.scanner.state === 'ready'}<span class="chip ok">Ready</span> {ov.scanner.name}
          {:else if ov.scanner.state === 'none'}<span class="chip warn">Not connected</span> Connect the scanner with USB and switch it on.
          {:else}<span class="chip bad">Problem</span> {ov.scanner.message}{/if}
        </div>
        <button onclick={refreshScanner} disabled={scanning}>{scanning ? 'Checking…' : 'Check scanner'}</button>
      </div>
      <div class="muted small" style="margin-top:8px">Scanning works without internet.</div>
    </div>

    {#if !ov.root}
      <div class="banner warn">Choose the root folder for your register books in <button class="link" onclick={() => go('settings')}>Settings</button> (password needed).</div>
    {:else}
      <div class="muted small" style="margin-bottom:8px">Root folder: <strong>{ov.root}</strong></div>
      {#each ov.root_warnings as w}<div class="banner warn">{w}</div>{/each}
    {/if}

    <div class="row" style="margin-bottom:8px">
      <h2 class="grow" style="margin:0">Register Books</h2>
      <button onclick={exportAll} disabled={!ov.root || ov.books.length === 0}>Export to Excel</button>
      <button class="primary" onclick={() => (creating = true)} disabled={!ov.root}>Create Register Book</button>
    </div>
    <div class="card" style="padding:0">
      <table>
        <thead><tr><th>Name</th><th>Pages</th><th>Verified</th><th>Empty pages</th><th></th></tr></thead>
        <tbody>
          {#each ov.books as b}
            <tr>
              <td><strong>{b.name}</strong>{#if b.error} <span class="chip bad">{b.error}</span>{/if}</td>
              <td>{b.pages}</td>
              <td>{b.verified} of {b.pages}{#if b.pages > 0 && b.verified === b.pages} <span class="chip ok">all verified</span>{/if}</td>
              <td>{b.empty_pages}</td>
              <td class="row" style="justify-content:flex-end">
                <button class="small" onclick={() => { renaming = b.name; renameTo = b.name; }}>Rename</button>
                <button class="primary small" onclick={() => open(b.name)} disabled={openingName !== null || !!b.error}>
                  {#if openingName === b.name}<span class="spin"></span> Checking files…{:else}Open{/if}
                </button>
              </td>
            </tr>
          {:else}
            <tr><td colspan="5" class="muted">No register books yet. Create one to start scanning.</td></tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</div>

{#if creating}
  <Modal title="Create Register Book" onclose={() => (creating = false)}>
    <div class="field"><label for="bn">Book name (becomes the folder name)</label><input id="bn" bind:value={newName} onkeydown={(e) => e.key === 'Enter' && create()} /></div>
    <div class="row" style="justify-content:flex-end; margin-top:14px"><button onclick={() => (creating = false)}>Cancel</button><button class="primary" onclick={create}>Create</button></div>
  </Modal>
{/if}
{#if renaming}
  <Modal title="Rename Register Book" onclose={() => (renaming = null)}>
    <div class="field"><label for="rn">New name (renames the folder)</label><input id="rn" bind:value={renameTo} onkeydown={(e) => e.key === 'Enter' && rename()} /></div>
    <div class="row" style="justify-content:flex-end; margin-top:14px"><button onclick={() => (renaming = null)}>Cancel</button><button class="primary" onclick={rename}>Rename</button></div>
  </Modal>
{/if}
{#if exportState}
  <Modal title="Export to Excel" onclose={exportState.done || exportState.error ? () => (exportState = null) : undefined}>
    {#if exportState.error}
      <div class="banner bad">{exportState.error}</div>
      <div class="row" style="justify-content:flex-end"><button onclick={() => (exportState = null)}>Close</button><button class="primary" onclick={() => { const p = exportState!.path; exportState = null; api.exportAll(p, () => {}).then(() => notify('Exported')).catch(fail); }}>Retry</button></div>
    {:else if exportState.done}
      <div class="banner ok">Saved: {exportState.done}</div>
      <div class="row" style="justify-content:flex-end"><button class="primary" onclick={() => (exportState = null)}>Close</button></div>
    {:else}
      <div><span class="spin"></span> {exportState.progress ? `Writing sheet ${exportState.progress.step} of ${exportState.progress.total}: ${exportState.progress.message}` : 'Preparing…'}</div>
      <div class="bar" style="margin-top:10px"><div style="width:{exportState.progress ? (exportState.progress.step / exportState.progress.total) * 100 : 5}%"></div></div>
    {/if}
  </Modal>
{/if}
