<script lang="ts">
  import type { Api } from './api';
  import type { Suggestion } from './types';

  let { api, value = $bindable(''), id = 'part', onenter }: { api: Api; value: string; id?: string; onenter?: () => void } = $props();
  let open = $state(false);
  let items = $state<Suggestion[]>([]);
  let active = $state(-1);
  let timer: ReturnType<typeof setTimeout>;

  async function load() {
    items = await api.suggest(value);
    active = -1;
  }
  function onInput() {
    open = true;
    clearTimeout(timer);
    timer = setTimeout(load, 80);
  }
  function pick(s: Suggestion) { value = s.part_no; open = false; }
  function key(e: KeyboardEvent) {
    if (e.key === 'ArrowDown') { e.preventDefault(); open = true; active = Math.min(items.length - 1, active + 1); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); active = Math.max(-1, active - 1); }
    else if (e.key === 'Enter') {
      if (open && active >= 0) { e.preventDefault(); pick(items[active]); } else { open = false; onenter?.(); }
    } else if (e.key === 'Escape') { open = false; }
  }
  let known = $derived(items.some((s) => s.part_no.toLowerCase() === value.trim().toLowerCase()));
  let isNew = $derived(value.trim() !== '' && !known && items.length >= 0);
</script>

<div class="combo">
  <input {id} style="width:100%" bind:value autocomplete="off" role="combobox" aria-expanded={open} aria-controls="{id}-list"
    oninput={onInput} onfocus={() => { open = true; load(); }} onblur={() => setTimeout(() => (open = false), 120)} onkeydown={key} />
  {#if open && items.length}
    <ul id="{id}-list" role="listbox">
      {#each items as s, i}
        <li role="option" aria-selected={i === active} class:active={i === active} onmousedown={() => pick(s)}>
          <span>{s.part_no}</span>
          <span class="muted small">{s.pages} page{s.pages === 1 ? '' : 's'}{s.is_previous ? ' · previous page' : ''}</span>
        </li>
      {/each}
    </ul>
  {/if}
  {#if value.trim() && !open && items.length >= 0 && !known}
    <div class="small muted" style="margin-top:2px">New part number</div>
  {/if}
</div>
