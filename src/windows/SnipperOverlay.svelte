<script lang="ts">
  interface Props {
    openTick?: number;
    onConfirmRegion: (rect: { x: number; y: number; width: number; height: number }) => void;
    onCancel: () => void;
  }

  let { openTick = 0, onConfirmRegion, onCancel }: Props = $props();

  let dragging = $state(false);
  let captured = $state(false);
  let startX = $state(0);
  let startY = $state(0);
  let currentX = $state(0);
  let currentY = $state(0);
  let overlayEl = $state<HTMLDivElement | null>(null);
  let activePointerId = $state<number | null>(null);

  // Reset captured state every time the persistent Snipper window opens again.
  $effect(() => {
    void openTick;
    captured = false;
    dragging = false;
    activePointerId = null;
  });

  const selection = $derived.by(() => {
    const x = Math.min(startX, currentX);
    const y = Math.min(startY, currentY);
    const width = Math.abs(currentX - startX);
    const height = Math.abs(currentY - startY);
    return { x, y, width, height };
  });

  const badgeNearBottom = $derived(
    typeof window !== 'undefined' && selection.y + selection.height > window.innerHeight - 30
  );

  function releaseActivePointer() {
    if (overlayEl && activePointerId !== null) {
      try {
        if (overlayEl.hasPointerCapture(activePointerId)) {
          overlayEl.releasePointerCapture(activePointerId);
        }
      } catch {
        // Ignore release errors
      }
    }
    activePointerId = null;
  }

  function cancelOverlay() {
    releaseActivePointer();
    dragging = false;
    captured = false;
    onCancel();
  }

  function handlePointerDown(e: PointerEvent & { currentTarget: HTMLDivElement }) {
    if (e.button !== 0) return;
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
      activePointerId = e.pointerId;
    } catch {
      // Ignore synthetic pointer capture rejection in tests
    }
    captured = false;
    dragging = true;
    startX = e.clientX;
    currentX = e.clientX;
    startY = e.clientY;
    currentY = e.clientY;
  }

  function handlePointerMove(e: PointerEvent) {
    if (!dragging) return;
    currentX = e.clientX;
    currentY = e.clientY;
  }

  function finalizeSelection() {
    if (!dragging) return;
    dragging = false;
    releaseActivePointer();
    if (selection.width >= 12 && selection.height >= 12) {
      captured = true;
      onConfirmRegion({
        x: Math.round(selection.x),
        y: Math.round(selection.y),
        width: Math.round(selection.width),
        height: Math.round(selection.height),
      });
    } else {
      captured = false;
      onCancel();
    }
  }

  function handlePointerUp(_e: PointerEvent & { currentTarget: HTMLDivElement }) {
    if (!dragging) return;
    finalizeSelection();
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      cancelOverlay();
    }
  }
</script>

<svelte:window onkeydown={handleKeyDown} />

{#if !captured}
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  bind:this={overlayEl}
  onpointerdown={handlePointerDown}
  onpointermove={handlePointerMove}
  onpointerup={handlePointerUp}
  onpointercancel={cancelOverlay}
  oncontextmenu={(e) => {
    e.preventDefault();
    cancelOverlay();
  }}
  class="fixed inset-0 font-ui cursor-crosshair select-none touch-none {dragging && selection.width > 4 && selection.height > 4
    ? ''
    : 'bg-black/40'}"
>
  <div
    class="fixed top-4 left-1/2 -translate-x-1/2 inline-flex items-center gap-2 whitespace-nowrap rounded-full border border-outline-variant bg-surface/95 pl-3 pr-2 py-1.5 text-label-md text-on-surface pointer-events-none"
  >
    <span>Drag across region to capture & solve</span>
    <span class="h-3.5 w-px bg-outline-variant" aria-hidden="true"></span>
    <span class="inline-flex items-center gap-1 text-on-surface-variant">
      <kbd class="rounded-chip border border-outline-variant bg-surface-container-high px-1.5 py-px font-code text-mono-xs text-on-surface">Esc</kbd>
      <span>or right-click to cancel</span>
    </span>
  </div>

  {#if dragging && selection.width > 4 && selection.height > 4}
    <div
      class="fixed rounded-[2px] border-[1.5px] border-on-surface shadow-[0_0_0_9999px_rgba(0,0,0,0.5)] pointer-events-none"
      style="left:{selection.x}px; top:{selection.y}px; width:{selection.width}px; height:{selection.height}px;"
    >
      <span
        class="absolute left-0 rounded-chip border border-outline-variant bg-surface/95 px-1.5 py-0.5 font-code text-mono-xs tabular-nums whitespace-nowrap text-on-surface {badgeNearBottom
          ? '-top-7'
          : '-bottom-7'}"
      >
        {Math.round(selection.width)} × {Math.round(selection.height)}
      </span>
    </div>
  {/if}
</div>
{/if}
