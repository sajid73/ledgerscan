<script lang="ts">
  import type { Snippet } from 'svelte';
  let { title, onclose, children, wide = false }: { title: string; onclose?: () => void; children: Snippet; wide?: boolean } = $props();
</script>

<div class="overlay" role="presentation" onkeydown={(e) => e.key === 'Escape' && onclose?.()}>
  <div class="modal" role="dialog" aria-modal="true" aria-label={title} style={wide ? 'width:min(1100px,94vw)' : 'width:min(520px,94vw)'}>
    <h2>{title}</h2>
    {@render children()}
  </div>
</div>
