<script lang="ts">
  import type { Point, TagInfo, TagState } from './types';
  import Sparkline from './Sparkline.svelte';

  let { tag, state, points, now }: { tag: TagInfo; state: TagState | null; points: Point[]; now: number } = $props();

  const number = new Intl.NumberFormat('en', { maximumFractionDigits: 2 });

  let name = $derived(tag.path.slice(tag.path.lastIndexOf('.') + 1).replaceAll('_', ' '));
  let quality = $derived(state ? state.quality : 'UNKNOWN');
  let shown = $derived.by(() => {
    if (!state || state.quality === 'BAD' || state.value === null) return '—';
    if (typeof state.value === 'boolean') return state.value ? 'true' : 'false';
    return number.format(state.value);
  });
  let age = $derived(state ? Math.max(0, Math.round((now - state.ts) / 1000)) : null);
</script>

<article class="card {quality.toLowerCase()}" data-testid="tag-{tag.path}">
  <header>
    <h4 title={tag.path}>{name}</h4>
    <span
      class="badge"
      class:fault={quality !== 'GOOD'}
      class:solid={quality === 'BAD'}
      class:dashed={quality === 'UNKNOWN'}
      data-testid="quality-{tag.path}">{quality}</span
    >
  </header>
  <p class="value" class:absent={shown === '—'}>
    <span data-testid="value-{tag.path}">{shown}</span>
    {#if tag.unit && shown !== '—'}<span class="unit">{tag.unit}</span>{/if}
  </p>
  <p class="meta">
    {#if state?.clock_suspect}
      <span class="badge fault" data-testid="suspect-{tag.path}" title="The source's clock may be wrong; the timestamp is not trusted"
        >CLOCK SUSPECT</span
      >
    {/if}
    {#if age !== null}<span>{age}s ago</span>{:else}<span>no value</span>{/if}
    {#if tag.origin === 'derived'}<span>derived</span>{/if}
  </p>
  <div data-testid="sparkline-{tag.path}">
    <Sparkline {points} {now} label={tag.path} range={tag.type === 'bool' ? [0, 1] : tag.range} />
  </div>
  {#if tag.description}<p class="description">{tag.description}</p>{/if}
</article>

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    background: var(--surface);
  }
  .card.bad {
    border: 2px solid var(--fault);
  }
  .card.uncertain {
    border-color: var(--fault);
  }
  .card.unknown {
    border-style: dashed;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: var(--space-2);
  }
  h4 {
    font-size: var(--text-sm);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  h4::first-letter {
    text-transform: uppercase;
  }
  .value {
    font-size: var(--text-value);
    font-weight: 600;
    line-height: 1.1;
    font-variant-numeric: tabular-nums;
  }
  .value.absent {
    color: var(--muted);
  }
  .unit {
    margin-left: var(--space-1);
    color: var(--muted);
    font-size: var(--text-md);
    font-weight: 400;
  }
  .meta,
  .description {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    color: var(--muted);
    font-size: var(--text-xs);
  }
</style>
