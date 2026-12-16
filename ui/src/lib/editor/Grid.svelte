<script lang="ts">
  import type { ViewState } from './view.svelte';

  interface Props {
    view: ViewState;
    box: readonly [number, number, number, number];
    scale: number;
  }

  let { view, box, scale }: Props = $props();

  const MIN_GAP_PX = 8;
  const THINNING = [1, 2, 5, 10, 20, 50, 100];

  let every = $derived(THINNING.find((m) => view.step * m * scale >= MIN_GAP_PX) ?? 100);
  let width = $derived(box[2] * scale);
  let height = $derived(box[3] * scale);
  let d = $derived.by(() => {
    const step = view.step * every;
    const parts: string[] = [];
    for (let v = Math.ceil(box[0] / step) * step; v <= box[0] + box[2] + 1e-9; v += step) parts.push(`M${Math.round((v - box[0]) * scale) + 0.5} 0V${height}`);
    for (let v = Math.ceil(box[1] / step) * step; v <= box[1] + box[3] + 1e-9; v += step) parts.push(`M0 ${Math.round((v - box[1]) * scale) + 0.5}H${width}`);
    return parts.join('');
  });
</script>

<svg class="grid" {width} {height} viewBox="0 0 {width} {height}" aria-hidden="true" data-testid="editor-grid" data-step={view.step} data-every={every}>
  <path {d} />
</svg>

<style>
  .grid {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  path {
    fill: none;
    stroke: var(--line);
    stroke-width: 1;
    opacity: 0.45;
    shape-rendering: crispEdges;
  }
</style>
