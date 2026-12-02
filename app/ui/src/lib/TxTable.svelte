<script lang="ts">
  import type { Field, TxInput } from './types';
  import { FIELD_LABELS, emptyTxInput } from './types';

  let { rows = $bindable([]), required, quantityMode, known = {}, blocked = {}, onchange, readonly = false }: {
    rows: TxInput[]; required: Field[]; quantityMode: 'whole' | 'fractional';
    known?: Record<string, boolean>; blocked?: Record<number, Field[]>; onchange?: () => void; readonly?: boolean;
  } = $props();

  const cols: Field[] = ['equipment_no', 'issue_slip_no', 'requested_date', 'approved_date', 'quantity', 'issued_to', 'remark', 'balance_before', 'remaining_balance'];
  const isReq = (f: Field) => required.includes(f);

  function text(r: TxInput, f: Field): string {
    if (f === 'equipment_no') return r.equipment.join(', ');
    const v = (r as unknown as Record<string, unknown>)[f];
    return v === null || v === undefined ? '' : String(v);
  }
  function set(r: TxInput, f: Field, raw: string) {
    const v = raw.trim();
    if (f === 'equipment_no') r.equipment = v ? v.split(/[,;\n]+/).map((s) => s.trim()).filter(Boolean) : [];
    else if (f === 'quantity' || f === 'balance_before' || f === 'remaining_balance') {
      const n = v === '' ? null : Number(v);
      (r as unknown as Record<string, unknown>)[f] = n === null || Number.isNaN(n) ? null : n;
    } else (r as unknown as Record<string, unknown>)[f] = v === '' ? null : v;
    r.uncertain = r.uncertain.filter((u) => u !== f);
    rows = rows;
  }
  function bad(r: TxInput, f: Field): string | null {
    const t = text(r, f);
    if ((f === 'requested_date' || f === 'approved_date') && t && !/^\d{4}-\d{2}-\d{2}$/.test(t)) return 'Use YYYY-MM-DD';
    if ((f === 'quantity' || f === 'balance_before' || f === 'remaining_balance') && t !== '' && Number.isNaN(Number(t))) return 'Number';
    if (f === 'quantity' && quantityMode === 'whole' && t !== '' && !Number.isInteger(Number(t))) return 'Whole number';
    return null;
  }
  function balance(r: TxInput): 'ok' | 'mismatch' | 'unknown' {
    if (r.balance_before === null || r.quantity === null || r.remaining_balance === null) return 'unknown';
    return Math.abs(r.balance_before - r.quantity - r.remaining_balance) < 1e-6 ? 'ok' : 'mismatch';
  }
  function needs(r: TxInput, f: Field, i: number): boolean {
    return r.uncertain.includes(f) || (blocked[i + 1]?.includes(f) ?? false) || (isReq(f) && false);
  }
  function add() { rows = [...rows, emptyTxInput()]; onchange?.(); }
  function remove(i: number) { rows = rows.filter((_, k) => k !== i); onchange?.(); }
</script>

<div class="txlist">
  {#each rows as r, i (r)}
    <div class="tx card">
      <div class="row" style="margin-bottom:8px">
        <strong>Transaction {i + 1}</strong>
        {#if balance(r) === 'mismatch'}<span class="chip warn" title="Balance before − quantity does not equal remaining balance">balance mismatch</span>
        {:else if balance(r) === 'ok'}<span class="chip ok">balance ok</span>{/if}
        <div class="grow"></div>
        {#if !readonly}<button class="small danger" onclick={() => remove(i)} aria-label="Remove transaction {i + 1}">Remove</button>{/if}
      </div>
      <div class="txgrid">
        {#each cols as f}
          <div class="field {f === 'equipment_no' ? 'span2' : ''} {needs(r, f, i) ? 'uncertain' : ''}">
            <label for="tx{i}-{f}">{FIELD_LABELS[f]}{#if isReq(f)}<span class="req"> *</span>{/if}</label>
            <input id="tx{i}-{f}" class={f === 'equipment_no' ? 'eq' : ''} value={text(r, f)} {readonly}
              placeholder={needs(r, f, i) ? 'check image' : ''}
              aria-label="{FIELD_LABELS[f]} row {i + 1}" aria-invalid={bad(r, f) ? 'true' : undefined}
              oninput={(e) => set(r, f, e.currentTarget.value)} onblur={() => onchange?.()} />
            {#if bad(r, f)}<div class="small" style="color:var(--bad)">{bad(r, f)}</div>{/if}
            {#if f === 'equipment_no'}
              {#each r.equipment.filter((e) => known[e] === false) as e}<div class="small" style="color:var(--warn)">{e}: not in equipment list</div>{/each}
            {/if}
          </div>
        {/each}
      </div>
    </div>
  {:else}
    <div class="muted" style="padding:8px 2px">No transactions.</div>
  {/each}
</div>
{#if !readonly}<div style="margin-top:8px"><button onclick={add}>＋ Add transaction</button></div>{/if}

<style>
  .txlist { display: flex; flex-direction: column; gap: 10px; }
  .tx { padding: 10px 12px; }
  .txgrid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px 10px; }
  .txgrid .span2 { grid-column: span 2; }
  .txgrid input { width: 100%; }
</style>
