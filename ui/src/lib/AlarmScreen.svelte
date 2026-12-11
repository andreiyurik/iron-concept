<script lang="ts">
  import type { AlarmView, TagInfo, TagState } from './types';
  import { alarmKey } from './live.svelte';
  import { dateTime, formatLimit, formatValue, humanize, limitOf, outstanding, PRIORITY_NAMES, STATE_WORDS, tagLabel } from './display';
  import PriorityMark from './PriorityMark.svelte';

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

<section class="panel" aria-labelledby="alarms-heading" data-testid="alarm-list">
  <h2 class="panel-title" id="alarms-heading">
    Alarm summary
    <span class="muted" class:waiting={waiting > 0} aria-live="polite" data-testid="alarm-count">{waiting} unacknowledged</span>
  </h2>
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
      <button type="button" aria-pressed={priorities.includes(priority)} onclick={() => toggle(priority)} data-testid="filter-p{priority}"
        >P{priority} {PRIORITY_NAMES[priority]}</button
      >
    {/each}
    <label class="muted">
      Area
      <select bind:value={area} data-testid="filter-area">
        <option value="">All areas</option>
        {#each areas as name (name)}<option value={name}>{humanize(name)}</option>{/each}
      </select>
    </label>
    <button type="button" class="ack-all" disabled={unacknowledgedShown.length === 0 || acknowledging} onclick={() => void acknowledgeShown()} data-testid="ack-all"
      >Acknowledge all visible ({unacknowledgedShown.length})</button
    >
  </div>
  {#if shown.length === 0}
    <p class="muted">{listed.length === 0 ? 'No outstanding alarms.' : 'No alarms match the filter.'}</p>
  {:else}
    <div class="table-scroll">
      <table>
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
                <button type="button" class="link" title={a.tag} onclick={() => onselect(a.tag)}>{tagLabel(a.tag)}</button>
                <span class="muted">{a.alarm.replaceAll('_', ' ')}</span>
              </td>
              <td>{a.message}{#each flags(a) as f}<span class="badge flag">{f}</span>{/each}</td>
              <td class="num">{reading(a)}</td>
              <td data-testid="alarm-state-{alarmKey(a)}" data-state={a.state}>{STATE_WORDS[a.state]}</td>
              <td class="action">
                {#if a.unacknowledged}
                  <button
                    type="button"
                    onclick={() => void onacknowledge(a)}
                    aria-label="Acknowledge {a.tag} {a.alarm}"
                    data-testid="ack-{alarmKey(a)}">Acknowledge</button
                  >
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>

<style>
  .waiting {
    color: var(--text);
    font-weight: 700;
  }
  .flood {
    margin-bottom: var(--space-3);
    border-left-color: var(--p1);
    font-weight: 700;
  }
  .filters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
  }
  .filters button[aria-pressed='true'] {
    border-color: var(--text);
    background: var(--text);
    color: var(--surface);
  }
  .ack-all {
    margin-left: auto;
  }
  tr.unack td {
    font-weight: 600;
  }
  td {
    vertical-align: middle;
  }
  .num {
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .link {
    min-height: 0;
    padding: 0;
    border: none;
    background: none;
    font-weight: 600;
    text-decoration: underline;
  }
  .flag {
    margin-left: var(--space-2);
  }
  .action {
    text-align: right;
  }
</style>
