<script lang="ts">
  import type { AlarmView, TagInfo, TagState } from './types';
  import { alarmKey } from './live.svelte';
  import { dateTime, formatLimit, formatValue, humanize, limitOf, outstanding, PRIORITY_NAMES, STATE_WORDS, tagLabel } from './display';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import Panel from './kit/Panel.svelte';
  import PriorityMark from './PriorityMark.svelte';
  import Select from './kit/Select.svelte';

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

  function areaOf(alarm: AlarmView): string {
    return tags.get(alarm.tag)?.area ?? alarm.tag.split('.')[0];
  }

  let listed = $derived(
    alarms
      .filter((a) => a.state !== 'NORMAL' || !a.annunciated)
      .sort(
        (a, b) =>
          Number(b.unacknowledged) - Number(a.unacknowledged) ||
          a.priority - b.priority ||
          (b.since ?? 0) - (a.since ?? 0) ||
          alarmKey(a).localeCompare(alarmKey(b)),
      ),
  );
  let areas = $derived([...new Set(listed.map(areaOf))].sort());
  let areaChoices = $derived([{ id: '', label: 'All areas' }, ...areas.map((name) => ({ id: name, label: humanize(name) }))]);
  $effect(() => {
    if (area !== '' && !areas.includes(area)) area = '';
  });
  let shown = $derived(
    listed.filter((a) => (priorities.length === 0 || priorities.includes(a.priority)) && (area === '' || areaOf(a) === area)),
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
        if (!acknowledged) failedAcknowledgements++;
      }
    } finally {
      acknowledging = false;
    }
  }

  function flags(a: AlarmView): string[] {
    const out: string[] = [];
    if (a.shelved_until !== null) out.push(`shelved until ${new Date(a.shelved_until).toLocaleTimeString('en-GB')}`);
    if (a.suppressed) out.push('suppressed');
    if (a.out_of_service) out.push('out of service');
    return out;
  }

  function reading(a: AlarmView): string {
    const tag = tags.get(a.tag);
    const value = formatValue(states[a.tag]);
    const limit = formatLimit(limitOf(tag, a.alarm), tag?.unit ?? null);
    const shownValue = tag?.unit && value !== '—' ? `${value} ${tag.unit}` : value;
    return limit ? `${shownValue} / ${limit}` : shownValue;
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
        <Button size="sm" variant="primary" disabled={unacknowledgedShown.length === 0 || acknowledging} onclick={() => void acknowledgeShown()} testid="ack-all">Acknowledge all visible ({unacknowledgedShown.length})</Button>
      </span>
    </div>
    {#if shown.length === 0}
      <p class="muted">{listed.length === 0 ? 'No outstanding alarms.' : 'No alarms match the filter.'}</p>
    {:else}
      <div class="k-scroll">
        <table class="k-table">
          <thead>
            <tr>
              <th scope="col">Time</th><th scope="col">Priority</th><th scope="col">Area / tag</th><th scope="col">Description</th>
              <th scope="col">Value / limit</th><th scope="col">State</th><th scope="col"><span class="visually-hidden">Action</span></th>
            </tr>
          </thead>
          <tbody>
            {#each shown as a (alarmKey(a))}
              <tr class:unack={a.unacknowledged} data-testid="alarm-{alarmKey(a)}">
                <td class="num">{a.since === null ? '' : dateTime(a.since, now)}</td>
                <td><PriorityMark priority={a.priority} unacknowledged={a.unacknowledged} testid="priority-{alarmKey(a)}" /></td>
                <td>
                  <span class="muted">{humanize(areaOf(a))} ›</span>
                  <button type="button" class="k-link k-focusable" title={a.tag} onclick={() => onselect(a.tag)}>{tagLabel(a.tag)}</button>
                  <span class="muted">{a.alarm.replaceAll('_', ' ')}</span>
                </td>
                <td>{a.message}{#each flags(a) as f}<span class="flag"><Badge>{f}</Badge></span>{/each}</td>
                <td class="num">{reading(a)}</td>
                <td data-testid="alarm-state-{alarmKey(a)}" data-state={a.state}>{STATE_WORDS[a.state]}</td>
                <td class="action">
                  {#if a.unacknowledged}
                    <Button size="sm" label="Acknowledge {a.tag} {a.alarm}" onclick={() => void onacknowledge(a)} testid="ack-{alarmKey(a)}">Acknowledge</Button>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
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
  tr.unack td {
    font-weight: var(--weight-semibold);
  }
  .flag {
    margin-left: var(--space-2);
  }
  .action {
    text-align: right;
  }
</style>
