<script lang="ts">
  import type { Point, TagInfo, TagState } from './types';
  import Sparkline from './Sparkline.svelte';

  let { tag, state, points, now }: { tag: TagInfo; state: TagState | null; points: Point[]; now: number } = $props();

  const number = new Intl.NumberFormat('en', { maximumFractionDigits: 2 });

  let name = $derived(tag.path.slice(tag.path.lastIndexOf('.') + 1));
  let quality = $derived(state ? state.quality : 'unknown');
  let shown = $derived.by(() => {
    if (!state || state.quality === 'BAD' || state.value === null) return '—';
    if (typeof state.value === 'boolean') return state.value ? 'true' : 'false';
    return number.format(state.value);
  });
  let age = $derived(state ? Math.max(0, Math.round((now - state.ts) / 1000)) : null);
</script>

<article class="card" class:bad={quality === 'BAD'} class:unknown={quality === 'unknown'} data-testid="tag-{tag.path}">
  <header>
    <h4 title={tag.path}>{name}</h4>
    <span class="badge {quality.toLowerCase()}" data-testid="quality-{tag.path}">{quality}</span>
  </header>
  <p class="value">
    <span data-testid="value-{tag.path}">{shown}</span>
    {#if tag.unit && shown !== '—'}<span class="unit">{tag.unit}</span>{/if}
  </p>
  <p class="meta">
    {#if state?.clock_suspect}
      <span class="suspect" data-testid="suspect-{tag.path}" title="The source's clock may be wrong; the timestamp is not trusted"
        >clock suspect</span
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
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 0.6rem 0.75rem;
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }
  .card.bad {
    border-color: var(--bad);
  }
  .card.unknown {
    opacity: 0.75;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 0.5rem;
  }
  h4 {
    margin: 0;
    font-size: 0.95rem;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .value {
    margin: 0;
    font-size: 1.6rem;
    font-variant-numeric: tabular-nums;
  }
  .unit {
    font-size: 0.95rem;
    margin-left: 0.25rem;
    color: var(--muted);
  }
  .meta,
  .description {
    margin: 0;
    font-size: 0.8rem;
    color: var(--muted);
    display: flex;
    gap: 0.6rem;
    flex-wrap: wrap;
  }
  .badge {
    font-size: 0.72rem;
    font-weight: 700;
    letter-spacing: 0.04em;
    padding: 0.1rem 0.4rem;
    border-radius: 3px;
    border: 1px solid currentColor;
  }
  .badge.good {
    color: var(--good);
  }
  .badge.uncertain {
    color: var(--uncertain);
  }
  .badge.bad {
    color: var(--bad);
  }
  .badge.unknown {
    color: var(--muted);
    border-style: dashed;
  }
  .suspect {
    color: var(--uncertain);
    font-weight: 600;
  }
</style>
