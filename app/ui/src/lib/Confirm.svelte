<script lang="ts">
  import Modal from './Modal.svelte';
  let { title, text, yes = 'Yes', no = 'Cancel', danger = false, onyes, onno }: { title: string; text: string; yes?: string; no?: string; danger?: boolean; onyes: () => void; onno: () => void } = $props();
</script>

<Modal {title} onclose={onno}>
  <p>{text}</p>
  <div class="row" style="justify-content:flex-end; margin-top:14px">
    <button onclick={onno}>{no}</button>
    <button class={danger ? 'danger' : 'primary'} onclick={onyes}>{yes}</button>
  </div>
</Modal>
