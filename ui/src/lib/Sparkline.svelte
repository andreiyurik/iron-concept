<script lang="ts">
  import type { Point } from './types';
  import { WINDOW_MS } from './live.svelte';

  let { points, now, label, range }: { points: Point[]; now: number; label: string; range: [number, number] | null } =
    $props();

  const width = 200;
  const height = 40;
  const pad = 2;

  let start = $derived(now - WINDOW_MS);
  let values = $derived(points.filter((p) => p.value !== null && p.ts <= now).map((p) => p.value as number));
  let low = $derived(values.length ? Math.min(...values) : (range?.[0] ?? 0));
  let high = $derived(values.length ? Math.max(...values) : (range?.[1] ?? 1));

  function x(ts: number): number {
    return pad + ((Math.max(ts, start) - start) / WINDOW_MS) * (width - 2 * pad);
  }

  function y(v: number): number {
    const span = high - low || 1;
    const middle = high === low ? 0.5 : (v - low) / span;
    return height - pad - middle * (height - 2 * pad);
  }

  let steps = $derived.by(() => {
    let d = '';
    for (let i = 0; i < points.length; i++) {
      const p = points[i];
      if (p.value === null) continue;
      const end = Math.min(points[i + 1]?.ts ?? now, now);
      if (end < start) continue;
      const level = y(p.value);
      const previous = points[i - 1];
      const joined = d !== '' && previous && previous.value !== null && previous.ts >= start;
      d += joined ? ` V${level.toFixed(1)} H${x(end).toFixed(1)}` : ` M${x(p.ts).toFixed(1)} ${level.toFixed(1)} H${x(end).toFixed(1)}`;
    }
    return d.trim();
  });

  let count = $derived(points.filter((p) => p.value !== null && p.ts >= start).length);
</script>

<svg
  class="sparkline"
  viewBox="0 0 {width} {height}"
  preserveAspectRatio="none"
  role="img"
  aria-label="{label}: trend of the last 10 minutes, {count} samples, drawn as steps"
  data-points={count}
>
  <rect x="0" y="0" width={width} height={height} class="frame" />
  {#if steps}
    <path d={steps} class="line" />
  {/if}
</svg>

<style>
  .sparkline {
    display: block;
    width: 100%;
    height: 40px;
    border-radius: var(--radius-sm);
  }
  .frame {
    fill: var(--surface-2);
  }
  .line {
    fill: none;
    stroke: var(--trend);
    stroke-width: 1.5;
    vector-effect: non-scaling-stroke;
  }
</style>
