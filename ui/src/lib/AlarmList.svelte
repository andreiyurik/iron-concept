<script lang="ts">
  import type { AlarmView } from './types';
  import { alarmKey } from './live.svelte';

  let {
    alarms,
    flood,
    onacknowledge,
  }: { alarms: AlarmView[]; flood: string[]; onacknowledge: (alarm: AlarmView) => void } = $props();

  let shown = $derived(
    alarms
      .filter((a) => a.state !== 'NORMAL' || !a.annunciated)
      .sort(
        (a, b) =>
          Number(b.unacknowledged) - Number(a.unacknowledged) ||
          a.priority - b.priority ||
          alarmKey(a).localeCompare(alarmKey(b)),
      ),
  );
  let waiting = $derived(alarms.filter((a) => a.unacknowledged && a.annunciated).length);

  function flags(a: AlarmView): string[] {
    const out: string[] = [];
    if (a.shelved_until !== null) out.push(`shelved until ${new Date(a.shelved_until).toLocaleTimeString()}`);
    if (a.suppressed) out.push('suppressed');
    if (a.out_of_service) out.push('out of service');
    return out;
  }
</script>

<section class="panel" aria-labelledby="alarms-heading" data-testid="alarm-list">
  <h2 class="panel-title" id="alarms-heading">
    Alarms
    <span class="muted" class:waiting={waiting > 0} aria-live="polite" data-testid="alarm-count">{waiting} unacknowledged</span>
  </h2>
  {#if flood.length}
    <p class="banner flood" role="alert">Alarm flood in {flood.join(', ')} — alarms are sorted by priority.</p>
  {/if}
  {#if shown.length === 0}
    <p class="muted">No active alarms.</p>
  {:else}
    <div class="table-scroll">
      <table>
        <thead>
          <tr><th scope="col">Priority</th><th scope="col">Alarm</th><th scope="col">Message</th><th scope="col">State</th><th scope="col"><span class="visually-hidden">Action</span></th></tr>
        </thead>
        <tbody>
          {#each shown as a (alarmKey(a))}
            <tr class="p{a.priority}" class:unack={a.unacknowledged} data-testid="alarm-{alarmKey(a)}">
              <td><span class="priority" data-testid="priority-{alarmKey(a)}">P{a.priority}</span></td>
              <td><code>{a.tag}</code> {a.alarm}</td>
              <td>{a.message}{#each flags(a) as f}<span class="badge flag">{f}</span>{/each}</td>
              <td><code data-testid="alarm-state-{alarmKey(a)}">{a.state}</code></td>
              <td class="action">
                {#if a.unacknowledged}
                  <button
                    type="button"
                    onclick={() => onacknowledge(a)}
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
  tr.p1 {
    --tone: var(--p1);
    --on-tone: var(--on-p1);
  }
  tr.p2 {
    --tone: var(--p2);
    --on-tone: var(--on-p2);
  }
  tr.p3 {
    --tone: var(--p3);
    --on-tone: var(--on-p3);
  }
  tr.p4 {
    --tone: var(--p4);
    --on-tone: var(--on-p4);
  }
  td:first-child {
    border-left: 4px solid var(--tone);
  }
  td {
    vertical-align: middle;
  }
  tr.unack td {
    font-weight: 600;
  }
  .priority {
    display: inline-block;
    min-width: 2.5rem;
    padding: 0.1rem var(--space-2);
    border: 2px solid var(--tone);
    border-radius: var(--radius-sm);
    font-size: var(--text-xs);
    font-weight: 800;
    text-align: center;
  }
  tr.unack .priority {
    background: var(--tone);
    color: var(--on-tone);
  }
  .flag {
    margin-left: var(--space-2);
  }
  .action {
    text-align: right;
  }
</style>
