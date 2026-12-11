<script lang="ts">
  import type { AlarmView, Point, TagInfo, TagState } from './types';
  import { countByPriority, formatValue, tagLabel } from './display';
  import PriorityMark from './PriorityMark.svelte';
  import Sparkline from './Sparkline.svelte';

  interface Props {
    tag: TagInfo;
    state: TagState | null;
    points: Point[];
    now: number;
    alarms: AlarmView[];
    selected: boolean;
    onselect: (path: string) => void;
  }

  let { tag, state, points, now, alarms, selected, onselect }: Props = $props();

  let quality = $derived(state ? state.quality : 'UNKNOWN');
  let shown = $derived(formatValue(state));
  let age = $derived(state ? Math.max(0, Math.round((now - state.ts) / 1000)) : null);
  let marks = $derived(countByPriority(alarms));
</script>

<article class="card {quality.toLowerCase()}" class:selected data-testid="tag-{tag.path}">
  <header>
    <h4 title={tag.path}><button type="button" onclick={() => onselect(tag.path)}>{tagLabel(tag.path)}</button></h4>
    {#each marks as m (m.priority)}<PriorityMark priority={m.priority} unacknowledged={m.unacknowledged} />{/each}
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
    <span class="unit">{shown !== '—' && tag.unit ? tag.unit : ''}</span>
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
    position: relative;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface);
  }
  .card.selected {
    outline: 2px solid var(--text);
    outline-offset: -2px;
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
    align-items: center;
    gap: var(--space-2);
  }
  h4 {
    flex: 1;
    font-size: var(--text-sm);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  h4 button {
    min-height: 0;
    padding: 0;
    border: none;
    background: none;
    font: inherit;
    text-align: left;
  }
  h4 button::after {
    content: '';
    position: absolute;
    inset: 0;
  }
  .value {
    display: flex;
    align-items: baseline;
    justify-content: flex-end;
    font-size: var(--text-value);
    font-weight: 600;
    line-height: 1.1;
  }
  .value.absent {
    color: var(--muted);
  }
  .unit {
    min-width: 3.5rem;
    margin-left: var(--space-1);
    color: var(--muted);
    font-size: var(--text-sm);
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
