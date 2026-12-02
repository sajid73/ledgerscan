<script lang="ts">
  import type { Api } from '../lib/api';
  import { errorText } from '../lib/api';
  import ImageViewer from '../lib/ImageViewer.svelte';
  import PartCombo from '../lib/PartCombo.svelte';
  import Confirm from '../lib/Confirm.svelte';

  let { api, notify, fail, go, bookName }: { api: Api; notify: (t: string, bad?: boolean) => void; fail: (e: unknown) => void; go: (v: any, o?: any) => void; bookName: string } = $props();

  type Phase = 'idle' | 'scanning' | 'preview' | 'failed' | 'saving';
  let phase = $state<Phase>('idle');
  let image = $state<string | null>(null);
  let pageNo = $state('');
  let partNo = $state('');
  let planned = $state('');
  let error = $state('');
  let savedCount = $state(0);
  let lastSaved = $state('');
  let confirmDiscard = $state(false);
  let pageInput: HTMLInputElement | undefined = $state();
  let timer: ReturnType<typeof setTimeout>;

  $effect(() => {
    const p = partNo.trim();
    clearTimeout(timer);
    if (!p) { planned = ''; return; }
    timer = setTimeout(async () => { try { planned = await api.planName(p); } catch { planned = ''; } }, 120);
  });

  async function scan() {
    phase = 'scanning'; error = '';
    try {
      image = await api.scanPreview();
      phase = 'preview';
      setTimeout(() => pageInput?.focus(), 50);
    } catch (e) { error = errorText(e); phase = 'failed'; }
  }
  const canSave = $derived(phase === 'preview' && pageNo.trim() !== '' && partNo.trim() !== '');
  async function save() {
    if (!canSave) return;
    phase = 'saving';
    try {
      const p = await api.saveScan(pageNo, partNo);
      savedCount++; lastSaved = p.image_file;
      image = null; pageNo = ''; // part number stays: pages of one part are usually scanned together
      phase = 'idle';
    } catch (e) { fail(e); phase = 'preview'; }
  }
  async function complete(force = false) {
    if (phase === 'preview' && !force) { confirmDiscard = true; return; }
    try { await api.discardScan(); } catch { /* nothing pending */ }
    go('book');
  }
  function keys(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') { e.preventDefault(); save(); }
  }
</script>

<svelte:window onkeydown={keys} />
<div class="topbar">
  <h1>Scanning · {bookName}</h1>
  <span class="muted">{savedCount} page{savedCount === 1 ? '' : 's'} saved this session</span>
  <div class="grow"></div>
  <button onclick={() => go('settings')}>Settings</button>
</div>
<div style="flex:1; min-height:0">
  <div class="split">
    <div class="left">
      <div class="card" style="margin-bottom:12px">
        {#if phase === 'idle'}
          <div class="row"><span class="chip ok">Scanner ready</span><span class="muted">Place the next page on the glass and close the lid.</span></div>
          {#if lastSaved}<div class="small muted" style="margin-top:6px">Saved: {lastSaved}</div>{/if}
        {:else if phase === 'scanning'}
          <div class="row"><span class="spin"></span><strong>Scanning page…</strong></div>
          <div class="bar indet" style="margin-top:8px"><div></div></div>
          <div class="small muted" style="margin-top:6px">This takes a few seconds. Keep the lid closed.</div>
        {:else if phase === 'failed'}
          <div class="banner bad" style="margin:0 0 8px">{error}</div>
          <div class="row"><button class="primary" onclick={scan}>Try again</button><button onclick={() => (phase = 'idle')}>Cancel</button></div>
        {:else if phase === 'saving'}
          <div class="row"><span class="spin"></span>Saving {planned || 'the page'}…</div>
        {:else}
          <div class="row"><span class="chip info">Scan ready</span><span class="muted">Look at the image, then type the page and part numbers.</span></div>
        {/if}
      </div>

      <div class="card">
        <div class="field" style="margin-bottom:10px">
          <label for="pg">Page no <span class="req">*</span></label>
          <input id="pg" bind:this={pageInput} bind:value={pageNo} disabled={phase !== 'preview'} placeholder="e.g. 17 or 17A" autocomplete="off" />
        </div>
        <div class="field" style="margin-bottom:10px">
          <label for="part">Part no <span class="req">*</span></label>
          <PartCombo {api} bind:value={partNo} id="part" onenter={save} />
        </div>
        <div class="small" style="min-height:20px">{#if planned}Will be saved as <strong>{planned}</strong>{:else}<span class="muted">The file name appears once you type the part number.</span>{/if}</div>
      </div>

      <div class="row wrap" style="margin-top:12px">
        {#if phase === 'idle' || phase === 'failed'}
          <button class="primary" onclick={scan}>Scan page</button>
        {:else}
          <button onclick={scan} disabled={phase !== 'preview'}>Re-Scan</button>
        {/if}
        <button class="primary" onclick={save} disabled={!canSave}>Save and next</button>
        <div class="grow"></div>
        <button onclick={() => complete()} disabled={phase === 'scanning' || phase === 'saving'}>Complete</button>
      </div>
      <div class="small muted" style="margin-top:8px">Ctrl+Enter saves the page. Both numbers are required. Page numbers can include letters (17A).</div>
    </div>
    <div class="right"><ImageViewer src={image} emptyText={phase === 'scanning' ? 'Scanning…' : 'The scanned page appears here'} /></div>
  </div>
</div>

{#if confirmDiscard}
  <Confirm title="Discard this scan?" text="The page on screen has not been saved. Complete without saving it?" yes="Discard and complete" danger onyes={() => { confirmDiscard = false; complete(true); }} onno={() => (confirmDiscard = false)} />
{/if}
