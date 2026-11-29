<script lang="ts">
  interface Props {
    onConfirmRegion: (rect: { x: number; y: number; width: number; height: number }) => void;
    onCancel: () => void;
  }

  let { onConfirmRegion, onCancel }: Props = $props();

  let dragging = $state(false);
  let startX = $state(0);
  let startY = $state(0);
  let currentX = $state(0);
  let currentY = $state(0);

  const selection = $derived.by(() => {
    const x = Math.min(startX, currentX);
    const y = Math.min(startY, currentY);
    const width = Math.abs(currentX - startX);
    const height = Math.abs(currentY - startY);
    return { x, y, width, height };
  });

  function handlePointerDown(e: PointerEvent & { currentTarget: HTMLDivElement }) {
    if (e.button === 2) {
      onCancel();
      return;
    }
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    dragging = true;
    startX = e.clientX;
    startY = e.clientY;
    currentX = e.clientX;
    currentY = e.clientY;
  }

  function handlePointerMove(e: PointerEvent) {
    if (!dragging) return;
    currentX = e.clientX;
    currentY = e.clientY;
  }

  function handlePointerUp(e: PointerEvent & { currentTarget: HTMLDivElement }) {
    if (!dragging) return;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    dragging = false;
    if (selection.width >= 16 && selection.height >= 16) {
      onConfirmRegion(selection);
    } else {
      onCancel();
    }
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      onCancel();
    }
  }
</script>

<svelte:window
  onkeydown={handleKeyDown}
  onpointermove={handlePointerMove}
  onpointerup={(e) => {
    if (dragging) {
      dragging = false;
      if (selection.width >= 16 && selection.height >= 16) {
        onConfirmRegion(selection);
      } else {
        onCancel();
      }
    }
    void e;
  }}
/>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  onpointerdown={handlePointerDown}
  onpointermove={handlePointerMove}
  onpointerup={handlePointerUp}
  onpointercancel={() => {
    dragging = false;
    onCancel();
  }}
  oncontextmenu={(e) => {
    e.preventDefault();
    onCancel();
  }}
  class="fixed inset-0 bg-black/35 cursor-crosshair select-none touch-none"
>
  <div class="fixed top-4 left-1/2 -translate-x-1/2 rounded-full border border-white/15 bg-[#0b0d12]/85 px-4 py-1.5 text-[11px] font-mono text-slate-200 pointer-events-none">
    Drag to select capture region · Esc or Right-Click to cancel
  </div>

  {#if dragging && selection.width > 4 && selection.height > 4}
    <div
      class="fixed border-2 border-emerald-400 bg-emerald-400/10 shadow-[0_0_0_9999px_rgba(0,0,0,0.45)] pointer-events-none"
      style="left:{selection.x}px; top:{selection.y}px; width:{selection.width}px; height:{selection.height}px;"
    >
      <span class="absolute -bottom-6 left-0 rounded bg-[#0b0d12]/90 px-1.5 py-0.5 text-[10px] font-mono text-emerald-300">
        {Math.round(selection.width)} × {Math.round(selection.height)}
      </span>
    </div>
  {/if}
</div>
