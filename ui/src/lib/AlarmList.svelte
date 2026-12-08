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

<section class="alarms" aria-labelledby="alarms-heading">
  <h2 id="alarms-heading">
    Alarms
    <span class="count" class:waiting={waiting > 0} aria-live="polite" data-testid="alarm-count"
      >{waiting} unacknowledged</span
    >
  </h2>
  {#if flood.length}
    <p class="flood" role="alert">Alarm flood in {flood.join(', ')} — alarms are sorted by priority.</p>
  {/if}
  {#if shown.length === 0}
    <p class="none">No active alarms.</p>
  {:else}
    <table>
      <thead>
        <tr><th scope="col">Priority</th><th scope="col">Alarm</th><th scope="col">Message</th><th scope="col">State</th><th scope="col"><span class="hidden">Action</span></th></tr>
      </thead>
      <tbody>
        {#each shown as a (alarmKey(a))}
          <tr class="p{a.priority}" class:unack={a.unacknowledged} data-testid="alarm-{alarmKey(a)}">
            <td><span class="priority">P{a.priority}</span></td>
            <td><code>{a.tag}</code> {a.alarm}</td>
            <td>{a.message}{#each flags(a) as f}<span class="flag">{f}</span>{/each}</td>
            <td data-testid="alarm-state-{alarmKey(a)}">{a.state}</td>
            <td>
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
  {/if}
</section>

<style>
  .alarms {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 0.75rem 1rem;
  }
  h2 {
    margin: 0 0 0.5rem;
    font-size: 1.1rem;
    display: flex;
    gap: 0.75rem;
    align-items: baseline;
  }
  .count {
    font-size: 0.85rem;
    color: var(--muted);
  }
  .count.waiting {
    color: var(--alarm);
    font-weight: 700;
  }
  .flood {
    color: var(--alarm);
    font-weight: 700;
  }
  .none {
    margin: 0;
    color: var(--muted);
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.9rem;
  }
  th,
  td {
    text-align: left;
    padding: 0.35rem 0.5rem;
    border-top: 1px solid var(--line);
    vertical-align: top;
  }
  tr.unack td {
    font-weight: 600;
  }
  tr.p1 .priority {
    background: var(--alarm);
    color: #fff;
  }
  .priority {
    display: inline-block;
    padding: 0 0.35rem;
    border-radius: 3px;
    border: 1px solid var(--alarm);
  }
  .flag {
    margin-left: 0.5rem;
    font-size: 0.8rem;
    color: var(--muted);
  }
  .hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
  button {
    font: inherit;
    padding: 0.2rem 0.7rem;
    border-radius: 4px;
    border: 1px solid var(--accent);
    background: var(--panel-2);
    color: var(--text);
    cursor: pointer;
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
</style>
