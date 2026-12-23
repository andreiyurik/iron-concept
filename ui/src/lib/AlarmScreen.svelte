<script lang="ts">
  import type { AlarmView, TagInfo, TagState } from './types';
  import AlarmTable from './AlarmTable.svelte';
  import { areaOfTag, compareNames, listedAlarms, outstanding, PRIORITY_NAMES } from './display';
  import Button from './kit/Button.svelte';
  import Panel from './kit/Panel.svelte';
  import Select from './kit/Select.svelte';
  import { link } from './link.svelte';
  import { titles } from './titles.svelte';
  import NoAlarms from './NoAlarms.svelte';

  interface Props {
    alarms: AlarmView[];
    flood: string[];
    tags: Map<string, TagInfo>;
    states: Record<string, TagState | null>;
    now: number;
    onacknowledge: (alarm: AlarmView) => Promise<boolean>;
    onselect: (path: string) => void;
  }

  let { alarms, flood, tags, states, now, onacknowledge, onselect }: Props = $props();

  let priorities = $state<number[]>([]);
  let area = $state('');
  let acknowledging = $state(false);
  let failedAcknowledgements = $state(0);

  let listed = $derived(listedAlarms(alarms));
  let areas = $derived([...new Set(listed.map((a) => areaOfTag(a.tag)))].sort(compareNames));
  let areaChoices = $derived([{ id: '', label: 'All areas' }, ...areas.map((name) => ({ id: name, label: titles.of(name) }))]);
  $effect(() => {
    if (area !== '' && !areas.includes(area)) area = '';
  });
  let shown = $derived(
    listed.filter((a) => (priorities.length === 0 || priorities.includes(a.priority)) && (area === '' || areaOfTag(a.tag) === area)),
  );
  let waiting = $derived(outstanding(alarms).filter((a) => a.unacknowledged).length);
  let unacknowledgedShown = $derived(shown.filter((a) => a.unacknowledged));

  function toggle(priority: number): void {
    priorities = priorities.includes(priority) ? priorities.filter((p) => p !== priority) : [...priorities, priority];
  }

  async function acknowledgeShown(): Promise<void> {
    acknowledging = true;
    failedAcknowledgements = 0;
    try {
      for (const alarm of unacknowledgedShown) {
        const acknowledged = await onacknowledge(alarm).catch(() => false);
        if (link.blind) break;
        if (!acknowledged) failedAcknowledgements++;
      }
    } finally {
      acknowledging = false;
    }
  }
</script>

<div data-testid="alarm-list">
  <Panel title="Alarm summary">
    {#snippet actions()}<span class="muted" class:waiting={waiting > 0} aria-live="polite" data-testid="alarm-count">{waiting} unacknowledged</span>{/snippet}
    {#if flood.length}
      <p class="banner flood" role="alert">Alarm flood in {flood.join(', ')} — alarms are sorted by priority.</p>
    {/if}
    {#if failedAcknowledgements > 0}
      <p class="banner fault-text" role="alert" data-testid="ack-failed">
        {failedAcknowledgements} {failedAcknowledgements === 1 ? 'alarm' : 'alarms'} could not be acknowledged.
      </p>
    {/if}
    <div class="filters" data-testid="alarm-filters">
      <span class="muted">Priority</span>
      {#each [1, 2, 3, 4] as priority (priority)}
        <Button size="sm" pressed={priorities.includes(priority)} onclick={() => toggle(priority)} testid="filter-p{priority}">P{priority} {PRIORITY_NAMES[priority]}</Button>
      {/each}
      <span class="muted area-label">Area</span>
      <Select size="sm" label="Area" options={areaChoices} bind:value={area} testid="filter-area" />
      <span class="ack-all">
        <Button size="sm" variant="primary" disabled={unacknowledgedShown.length === 0 || acknowledging || link.blind} onclick={() => void acknowledgeShown()} testid="ack-all">Acknowledge all visible ({unacknowledgedShown.length})</Button>
      </span>
    </div>
    {#if shown.length === 0}
      <p class="muted">{#if listed.length === 0}<NoAlarms />{:else}No alarms match the filter.{/if}</p>
    {:else}
      <AlarmTable alarms={shown} {tags} {states} {now} {onacknowledge} {onselect} />
    {/if}
  </Panel>
</div>

<style>
  .waiting {
    color: var(--text);
    font-weight: var(--weight-bold);
  }
  .flood {
    margin-bottom: var(--space-3);
    border-left-color: var(--p1);
    font-weight: var(--weight-bold);
  }
  .filters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
  }
  .filters :global(.k-btn[aria-pressed='true']:not(:disabled)) {
    --k-bg: var(--text);
    --k-color: var(--surface);
  }
  .area-label {
    margin-left: var(--space-2);
  }
  .ack-all {
    margin-left: auto;
  }
</style>
