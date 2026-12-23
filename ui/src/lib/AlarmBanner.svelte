<script lang="ts">
  import type { AlarmView } from './types';
  import { countByPriority, dateTime, mostUrgent, outstanding, STATE_WORDS, tagLabel } from './display';
  import Badge from './kit/Badge.svelte';
  import { link } from './link.svelte';
  import NoAlarms from './NoAlarms.svelte';
  import { href } from './route.svelte';
  import PriorityMark from './PriorityMark.svelte';

  let { alarms, flood, now }: { alarms: AlarmView[]; flood: string[]; now: number } = $props();

  let active = $derived(outstanding(alarms));
  let top = $derived(mostUrgent(active));
  let counts = $derived(countByPriority(active));
</script>

<div class="alarm-banner" class:quiet={!top} role="status" aria-live="polite" data-testid="alarm-banner">
  <span class="counts" data-testid="alarm-counts">
    {#each counts as c (c.priority)}
      <span class="count"><PriorityMark priority={c.priority} unacknowledged={c.unacknowledged} /> <b>{c.total}</b></span>
    {:else}
      <span class="none"><NoAlarms /></span>
    {/each}
    {#if link.blind && top}<Badge tone="fault">NOT CURRENT</Badge>{/if}
  </span>
  {#if top}
    <span class="newest" data-testid="alarm-banner-newest">
      <PriorityMark priority={top.priority} unacknowledged={top.unacknowledged} />
      <span class="when">{top.since === null ? '' : `${top.state === 'UNACK_RTN' ? 'returned ' : ''}${dateTime(top.since, now)}`}</span>
      <b>{tagLabel(top.tag)}</b>
      <span class="message">{top.message}</span>
      <span class="state">{STATE_WORDS[top.state]}</span>
    </span>
  {/if}
  {#if flood.length}<span class="flood">Alarm flood: {flood.join(', ')}</span>{/if}
  <a class="jump" href={href('alarms')} data-testid="alarm-banner-jump">Alarm summary ›</a>
</div>

<style>
  .alarm-banner {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-4);
    min-height: var(--control-md);
    padding: var(--space-1) var(--space-3);
    border-bottom: 1px solid var(--line);
    background: var(--surface-2);
    color: var(--text);
    font-size: var(--type-body);
  }
  .alarm-banner:hover {
    background: var(--surface);
  }
  .quiet,
  .none,
  .when,
  .state,
  .jump {
    color: var(--muted);
  }
  .counts,
  .newest {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .count {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
  .newest {
    flex: 1;
    min-width: 0;
    gap: var(--space-2);
  }
  .message {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .flood {
    font-weight: 700;
  }
  .jump {
    margin-left: auto;
    white-space: nowrap;
    text-decoration: none;
  }
  .jump::after {
    content: '';
    position: absolute;
    inset: 0;
  }
  .when {
    font-variant-numeric: tabular-nums;
  }
</style>
