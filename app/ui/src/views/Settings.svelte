<script lang="ts">
  import { onMount } from 'svelte';
  import type { Api } from '../lib/api';
  import { errorText } from '../lib/api';
  import type { Field, ImportReport, KeyView, Settings, SheetPreview } from '../lib/types';
  import { ALL_FIELDS, FIELD_LABELS } from '../lib/types';
  import { dhaka, untilText } from '../lib/status';
  import Confirm from '../lib/Confirm.svelte';

  let { api, notify, fail, onback }: { api: Api; notify: (t: string, bad?: boolean) => void; fail: (e: unknown) => void; onback: () => void } = $props();

  let unlocked = $state(false);
  let password = $state('');
  let gateError = $state('');
  let checking = $state(false);
  let s = $state<Settings | null>(null);
  let keys = $state<KeyView[]>([]);
  let instruction = $state('');
  let instructionVersion = $state<number | null>(null);
  let instructionDirty = $state(false);
  let equipmentCount = $state(0);
  let newLabel = $state('');
  let newSecret = $state('');
  let editing = $state<{ number: number; label: string; secret: string } | null>(null);
  let confirmReset = $state(false);
  let confirmDelete = $state<KeyView | null>(null);
  let file = $state<string | null>(null);
  let preview = $state<SheetPreview | null>(null);
  let numberCol = $state(0);
  let keepCols = $state<number[]>([]);
  let importing = $state(false);
  let report = $state<ImportReport | null>(null);
  let reading = $state(false);
  let poll: ReturnType<typeof setInterval>;

  async function refresh() {
    s = await api.getSettings(); keys = await api.keys();
    const i = await api.instruction(); instruction = i.text; instructionVersion = i.version; instructionDirty = false;
    equipmentCount = await api.equipmentCount();
  }
  onMount(() => {
    api.unlockState().then(async (u) => { unlocked = u; if (u) await refresh(); }).catch(fail);
    poll = setInterval(async () => { if (unlocked && !(await api.unlockState())) { unlocked = false; notify('Settings locked again. Enter the password to continue.'); } }, 15000);
    return () => clearInterval(poll);
  });

  async function unlock() {
    checking = true; gateError = '';
    try { await api.unlock(password); password = ''; unlocked = true; await refresh(); } catch (e) { gateError = errorText(e); }
    checking = false;
  }
  async function lock() { await api.lock(); unlocked = false; }
  async function run(fn: () => Promise<unknown>, ok?: string) {
    try { await fn(); if (ok) notify(ok); await refresh(); } catch (e) { fail(e); if (/locked/i.test(errorText(e))) unlocked = false; }
  }
  async function pickRoot() { const p = await api.pickFolder(); if (p && s) s = { ...s, root_folder: p }; }
  function toggleRequired(f: Field) { if (!s) return; s = { ...s, required_fields: s.required_fields.includes(f) ? s.required_fields.filter((x) => x !== f) : [...s.required_fields, f] }; }
  const saveSettings = () => run(() => api.saveSettings(s!), 'Settings saved');

  async function addKey() { await run(async () => { await api.addKey(newLabel, newSecret); newLabel = ''; newSecret = ''; }, 'Key added'); }
  async function saveEdit() { if (!editing) return; const e = editing; editing = null; await run(() => api.updateKey(e.number, e.label, e.secret || null), 'Key updated'); }
  async function delKey() { const k = confirmDelete; confirmDelete = null; if (k) await run(() => api.deleteKey(k.number), 'Key removed'); }
  const saveInstruction = () => run(() => api.saveInstruction(instruction), 'Saved as a new version');
  async function resetInstruction() { confirmReset = false; await run(() => api.resetInstruction(), 'Default instruction restored (saved as a new version)'); }

  async function chooseFile() {
    const p = await api.pickOpenFile(['xlsx', 'xls', 'ods']); if (!p) return;
    file = p; preview = null; report = null; reading = true;
    try { preview = await api.equipmentPreview(p, null); numberCol = Math.max(0, preview.headers.findIndex((h) => /equip/i.test(h))); keepCols = []; } catch (e) { fail(e); }
    reading = false;
  }
  async function doImport() {
    if (!file || !preview) return;
    importing = true; report = null;
    try { report = await api.equipmentImport(file, preview.sheet, numberCol, keepCols); equipmentCount = await api.equipmentCount(); notify(`Imported ${report.imported} equipment numbers`); } catch (e) { fail(e); }
    importing = false;
  }
  const stateChip = (k: KeyView) => k.state === 'available' ? ['ok', 'Available'] : k.state === 'daily_limit' ? ['warn', `Daily limit, resets about ${dhaka(k.available_at)} (in ${untilText(k.available_at)})`] : ['bad', 'Invalid'];
</script>

<div class="topbar">
  <button onclick={onback}>← Back</button>
  <h1>Settings</h1>
  <div class="grow"></div>
  {#if unlocked}<span class="chip ok">Unlocked</span><button onclick={lock}>Lock</button>{:else}<span class="chip grey">Locked</span>{/if}
</div>
<div class="content">
  {#if !unlocked}
    <div class="card" style="max-width:420px; margin:40px auto">
      <h2>Settings are password protected</h2>
      <div class="field"><label for="pw">Password</label><input id="pw" type="password" bind:value={password} onkeydown={(e) => e.key === 'Enter' && unlock()} autocomplete="off" /></div>
      {#if gateError}<div class="banner bad" style="margin-top:8px" role="alert">{gateError}</div>{/if}
      <div class="row" style="margin-top:12px; justify-content:flex-end"><button class="primary" onclick={unlock} disabled={checking || !password}>{checking ? 'Checking…' : 'Unlock'}</button></div>
      <div class="small muted" style="margin-top:8px">Unlocking lasts a few minutes, then Settings lock again.</div>
    </div>
  {:else if s}
    <div class="col" style="max-width:980px; margin:0 auto; gap:14px">
      <section class="card">
        <h2>General</h2>
        <div class="field" style="margin-bottom:10px"><label for="root">Root folder (one folder per Register Book is created inside)</label>
          <div class="row"><input id="root" class="grow" value={s.root_folder ?? ''} readonly placeholder="Not chosen yet" /><button onclick={pickRoot}>Choose…</button></div>
          <div class="small muted">Changing it does not move anything. Use a local folder, not a network or cloud-synced one.</div></div>
        <div class="row wrap gap" style="margin-bottom:10px">
          <div class="field"><label for="qm">Quantity</label><select id="qm" bind:value={s.quantity_mode}><option value="whole">Whole numbers</option><option value="fractional">Fractional numbers</option></select></div>
          <div class="field grow"><label for="model">Gemini model name</label><input id="model" bind:value={s.model} /></div>
        </div>
        <div class="field" style="margin-bottom:10px"><span style="font-size:12.5px; font-weight:600">Required fields (Mark Verified is blocked while one of these is unchecked or empty)</span>
          <div class="row wrap">{#each ALL_FIELDS as f}<label class="row" style="gap:4px"><input type="checkbox" checked={s.required_fields.includes(f)} onchange={() => toggleRequired(f)} />{FIELD_LABELS[f]}</label>{/each}</div></div>
        <div class="row wrap gap">
          <div class="field"><label for="att">Attempts per key (server or network error)</label><input id="att" type="number" min="1" max="50" bind:value={s.retry_attempts} style="width:90px" /></div>
          <div class="field"><label for="wt">Seconds between attempts</label><input id="wt" type="number" min="0" max="600" bind:value={s.retry_wait_seconds} style="width:90px" /></div>
          <div class="field"><label for="ul">Stay unlocked (minutes)</label><input id="ul" type="number" min="1" max="120" bind:value={s.unlock_minutes} style="width:90px" /></div>
        </div>
        <div class="row" style="justify-content:flex-end; margin-top:10px"><button class="primary" onclick={saveSettings}>Save settings</button></div>
      </section>

      <section class="card">
        <h2>API keys</h2>
        <table>
          <thead><tr><th>#</th><th>Name</th><th>Key</th><th>Status</th><th>Last error</th><th></th></tr></thead>
          <tbody>
            {#each keys as k}
              {@const [tone, text] = stateChip(k)}
              <tr>
                <td>{k.number}</td><td>{k.label}</td><td class="muted">{k.has_secret ? '…' + k.hint : 'missing'}</td>
                <td><span class="chip {tone}">{text}</span></td><td class="muted small">{k.last_error ?? ''}</td>
                <td class="row" style="justify-content:flex-end"><button class="small" onclick={() => (editing = { number: k.number, label: k.label, secret: '' })}>Edit</button><button class="small danger" onclick={() => (confirmDelete = k)}>Remove</button></td>
              </tr>
            {:else}<tr><td colspan="6" class="muted">No keys yet. Add the keys from your Google projects below.</td></tr>{/each}
          </tbody>
        </table>
        <div class="row wrap" style="margin-top:10px; align-items:flex-end">
          <div class="field"><label for="kl">Name (optional)</label><input id="kl" bind:value={newLabel} /></div>
          <div class="field grow"><label for="ks">API key</label><input id="ks" type="password" bind:value={newSecret} autocomplete="off" /></div>
          <button class="primary" onclick={addKey} disabled={!newSecret.trim()}>Add key</button>
        </div>
        <div class="small muted" style="margin-top:6px">Keys are stored in Windows Credential Manager, not in the database. Editing a key clears its Invalid or daily-limit mark.</div>
      </section>

      <section class="card">
        <h2>Instruction {#if instructionVersion}<span class="chip info">version {instructionVersion}</span>{:else}<span class="chip grey">built-in default</span>{/if}</h2>
        <div class="small muted" style="margin-bottom:6px">Domain rules only. Keep <code>{'{{EQUIPMENT_LIST}}'}</code> where the equipment numbers should go. The answer format is enforced by the app.</div>
        <textarea rows="14" style="width:100%; font-family:Consolas, monospace" bind:value={instruction} oninput={() => (instructionDirty = true)}></textarea>
        <div class="row" style="justify-content:flex-end; margin-top:8px"><button onclick={() => (confirmReset = true)}>Reset to default</button><button class="primary" onclick={saveInstruction} disabled={!instructionDirty}>Save as new version</button></div>
      </section>

      <section class="card">
        <h2>Equipment list <span class="chip {equipmentCount ? 'ok' : 'warn'}">{equipmentCount} numbers</span></h2>
        <div class="row"><button onclick={chooseFile}>Choose Excel file…</button><span class="muted small">{file ?? 'Importing replaces the current list.'}</span></div>
        {#if reading}<div style="margin-top:8px"><span class="spin"></span> Reading file…</div>{/if}
        {#if preview}
          <div style="margin-top:10px" class="small muted">Sheet “{preview.sheet}” · {preview.headers.length} columns found</div>
          <table style="margin-top:6px">
            <thead><tr>{#each preview.headers as h, i}<th><label class="row" style="gap:4px"><input type="radio" name="numcol" checked={numberCol === i} onchange={() => (numberCol = i)} /> {h || `Column ${i + 1}`}</label>
              <label class="row small" style="gap:4px; font-weight:400"><input type="checkbox" disabled={numberCol === i} checked={keepCols.includes(i)} onchange={() => (keepCols = keepCols.includes(i) ? keepCols.filter((x) => x !== i) : [...keepCols, i])} /> keep</label></th>{/each}</tr></thead>
            <tbody>{#each preview.rows.slice(0, 4) as r}<tr>{#each r as c}<td>{c}</td>{/each}</tr>{/each}</tbody>
          </table>
          <div class="small muted" style="margin-top:4px">Choose the column that holds the equipment number (round button). Tick “keep” on other columns you want stored.</div>
          <div class="row" style="justify-content:flex-end; margin-top:8px"><button class="primary" onclick={doImport} disabled={importing}>{importing ? 'Importing…' : 'Import equipment list'}</button></div>
        {/if}
        {#if report}
          <div class="banner ok" style="margin-top:8px">Imported {report.imported} numbers.</div>
          {#if report.skipped.length}<div class="banner warn">Skipped rows: {report.skipped.map(([r, why]) => `row ${r} (${why})`).join(', ')}</div>{/if}
          {#if report.duplicates.length}<div class="banner warn">Duplicates ignored (same number once hyphens and spaces are ignored): {report.duplicates.join(', ')}</div>{/if}
        {/if}
      </section>
    </div>
  {/if}
</div>

{#if editing}
  <div class="overlay" role="presentation"><div class="modal" style="width:min(460px,94vw)" role="dialog" aria-label="Edit key">
    <h2>Edit key {editing.number}</h2>
    <div class="field" style="margin-bottom:8px"><label for="el">Name</label><input id="el" bind:value={editing.label} /></div>
    <div class="field"><label for="es">New API key (leave empty to keep the current one)</label><input id="es" type="password" bind:value={editing.secret} autocomplete="off" /></div>
    <div class="row" style="justify-content:flex-end; margin-top:12px"><button onclick={() => (editing = null)}>Cancel</button><button class="primary" onclick={saveEdit}>Save</button></div>
  </div></div>
{/if}
{#if confirmReset}<Confirm title="Reset the instruction?" text="The built-in default replaces the text above and is saved as a new version. Older versions stay recorded." yes="Reset" danger onyes={resetInstruction} onno={() => (confirmReset = false)} />{/if}
{#if confirmDelete}<Confirm title="Remove this key?" text={`Remove ${confirmDelete.label}? Its secret is deleted from this computer.`} yes="Remove" danger onyes={delKey} onno={() => (confirmDelete = null)} />{/if}
