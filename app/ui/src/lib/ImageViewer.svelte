<script lang="ts">
  let { src = null, emptyText = 'No image' }: { src: string | null; emptyText?: string } = $props();
  let scale = $state(1);
  let x = $state(0);
  let y = $state(0);
  let rot = $state(0);
  let drag: { px: number; py: number; ox: number; oy: number } | null = null;
  let box: HTMLDivElement;
  let img: HTMLImageElement | undefined = $state();

  function fit() {
    rot = rot % 360;
    x = 0; y = 0;
    if (!img || !box) { scale = 1; return; }
    const w = rot % 180 === 0 ? img.naturalWidth : img.naturalHeight;
    const h = rot % 180 === 0 ? img.naturalHeight : img.naturalWidth;
    scale = Math.min(box.clientWidth / w, box.clientHeight / h, 1) * 0.98 || 1;
  }
  $effect(() => { src; rot = 0; });
  function zoom(f: number) { scale = Math.min(8, Math.max(0.05, scale * f)); }
  function wheel(e: WheelEvent) { e.preventDefault(); zoom(e.deltaY < 0 ? 1.12 : 1 / 1.12); }
  function down(e: PointerEvent) { drag = { px: e.clientX, py: e.clientY, ox: x, oy: y }; (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId); }
  function move(e: PointerEvent) { if (drag) { x = drag.ox + e.clientX - drag.px; y = drag.oy + e.clientY - drag.py; } }
  function up() { drag = null; }
</script>

<div class="viewer" bind:this={box} onwheel={wheel} onpointerdown={down} onpointermove={move} onpointerup={up} role="img" aria-label="Page image">
  {#if src}
    <img bind:this={img} {src} alt="Scanned register page" onload={fit}
      style="transform: translate(-50%, -50%) translate({x}px, {y}px) rotate({rot}deg) scale({scale});" draggable="false" />
    <div class="tools">
      <button onclick={() => zoom(1.25)} title="Zoom in" aria-label="Zoom in">＋</button>
      <button onclick={() => zoom(0.8)} title="Zoom out" aria-label="Zoom out">－</button>
      <button onclick={fit} title="Fit to window">Fit</button>
      <button onclick={() => { scale = 1; x = 0; y = 0; }} title="Actual size">100%</button>
      <button onclick={() => { rot += 90; fit(); }} title="Rotate">⟳</button>
    </div>
  {:else}
    <div class="empty">{emptyText}</div>
  {/if}
</div>
