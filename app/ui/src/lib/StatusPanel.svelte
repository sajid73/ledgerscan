<script lang="ts">
  import type { Action, PanelState } from './status';
  import type { KeyChip } from './types';
  import { chipText, chipTone } from './status';

  let { state, chips = [], onaction, onlog, logOpen = false, log = [] }: {
    state: PanelState; chips?: KeyChip[]; onaction: (a: Action) => void; onlog: () => void; logOpen?: boolean;
    log?: { at: string; key_label: string | null; event: string; details: string | null }[];
  } = $props();

  const labels: Record<Action, string> = {
    cancel: 'Cancel', try_now: 'Try again now', enter_manually: 'Enter manually', extract_again: 'Extract again', add_row: 'Add transaction',
    mark_empty: 'Mark page as empty', open_settings: 'Open Settings', try_extraction_again: 'Try extraction again',
  };
  const primary = (a: Action) => a === 'try_now' || a === 'try_extraction_again';
</script>

<section class="card" aria-live="polite" style="margin-bottom:12px; border-left:4px solid var(--{state.tone === 'ok' ? 'ok' : state.tone === 'bad' ? 'bad' : state.tone === 'warn' ? 'warn' : 'accent'})">
  <div class="row" style="align-items:flex-start">
    <div style="width:22px; text-align:center; font-weight:700">{#if state.working}<span class="spin"></span>{:else}{state.icon}{/if}</div>
    <div class="grow">
      <div style="font-weight:600">{state.title}</div>
      <div class="muted">{state.detail}</div>
    </div>
  </div>
  {#if state.progress.kind === 'indeterminate'}
    <div class="bar indet" style="margin-top:8px" role="progressbar" aria-label="Working"><div></div></div>
  {:else if state.progress.kind === 'countdown'}
    <div class="bar" style="margin-top:8px" role="progressbar" aria-valuemin="0" aria-valuemax={state.progress.max} aria-valuenow={state.progress.value}>
      <div style="width:{(state.progress.value / state.progress.max) * 100}%"></div>
    </div>
  {/if}
  {#if chips.length}
    <div class="keychips" style="margin-top:8px">
      {#each chips as c}<span class="chip {chipTone(c)}">{chipText(c)}</span>{/each}
    </div>
  {/if}
  {#if state.actions.length}
    <div class="row wrap" style="margin-top:10px">
      {#each state.actions as a}<button class={primary(a) ? 'primary' : ''} onclick={() => onaction(a)}>{labels[a]}</button>{/each}
    </div>
  {/if}
  <div class="row" style="margin-top:8px">
    <div class="small muted grow">{state.next}</div>
    <button class="link small" onclick={onlog}>{logOpen ? 'Hide details' : 'Details'}</button>
  </div>
  {#if logOpen}
    <ul class="small muted" style="margin:6px 0 0; padding-left:18px">
      {#each log as l}<li>{new Date(l.at).toLocaleTimeString('en-GB', { timeZone: 'Asia/Dhaka' })} · {l.key_label ?? '—'} · {l.event}{l.details ? ': ' + l.details : ''}</li>{:else}<li>No events yet.</li>{/each}
    </ul>
  {/if}
</section>
