<script lang="ts">
  import type { AlarmView, Point, TagInfo, TagState } from './types';
  import { countByPriority, formatValue, tagLabel } from './display';
  import Badge from './kit/Badge.svelte';
  import PriorityMark from './PriorityMark.svelte';
  import Sparkline from './Sparkline.svelte';

  interface Props {
    tag: TagInfo;
    state: TagState | null;
    points: Point[];
    now: number;
    alarms: AlarmView[];
    selected: boolean;
    label?: string | null;
    words?: { true: string | null; false: string | null };
    onselect: (path: string) => void;
  }

  let { tag, state, points, now, alarms, selected, label = null, words, onselect }: Props = $props();

  let quality = $derived(state ? state.quality : 'UNKNOWN');
  let value = $derived(formatValue(state));
  let shown = $derived((value === 'true' || value === 'false' ? words?.[value] : null) ?? value);
  let age = $derived(state ? Math.max(0, Math.round((now - state.ts) / 1000)) : null);
  let marks = $derived(countByPriority(alarms));
</script>

<article class="card {quality.toLowerCase()}" class:selected data-testid="tag-{tag.path}">
  <header>
    <h4 title={tag.path}><button class="k-link k-focusable" type="button" onclick={() => onselect(tag.path)}>{label ?? tagLabel(tag.path)}</button></h4>
    {#each marks as m (m.priority)}<PriorityMark priority={m.priority} unacknowledged={m.unacknowledged} />{/each}
    <Badge tone={quality === 'GOOD' ? 'neutral' : 'fault'} solid={quality === 'BAD'} dashed={quality === 'UNKNOWN'} testid="quality-{tag.path}">{quality}</Badge>
  </header>
  <p class="value" class:absent={shown === '—'}>
    <span data-testid="value-{tag.path}">{shown}</span>
    <span class="unit">{shown !== '—' && tag.unit ? tag.unit : ''}</span>
  </p>
  <div data-testid="sparkline-{tag.path}">
    <Sparkline {points} {now} label={tag.path} range={tag.type === 'bool' ? [0, 1] : tag.range} />
  </div>
  <p class="meta">
    {#if state?.clock_suspect}
      <Badge tone="fault" testid="suspect-{tag.path}" title="The source's clock may be wrong; the timestamp is not trusted">CLOCK SUSPECT</Badge>
    {/if}
    {#if age !== null}<span>{age}s ago</span>{:else}<span>no value</span>{/if}
    {#if tag.origin === 'derived'}<span>derived</span>{/if}
  </p>
  {#if tag.description}<p class="description">{tag.description}</p>{/if}
</article>

<style>
  .card {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  .card:hover {
    background: var(--surface-2);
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
    min-height: var(--control-sm);
  }
  h4 {
    flex: 1;
    font-size: var(--type-body);
    font-weight: var(--weight-semibold);
    line-height: 1.25;
    overflow-wrap: anywhere;
  }
  h4 button::after {
    content: '';
    position: absolute;
    inset: 0;
  }
  .value {
    display: flex;
    align-items: baseline;
    gap: var(--space-1);
    font-size: var(--text-value);
    font-weight: var(--weight-semibold);
    line-height: 1.1;
  }
  .value.absent {
    color: var(--muted);
  }
  .unit {
    color: var(--muted);
    font-size: var(--text-sm);
    font-weight: var(--weight-regular);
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
