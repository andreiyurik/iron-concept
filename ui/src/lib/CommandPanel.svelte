<script lang="ts">
  import { onDestroy } from 'svelte';
  import { getInBackground } from './session';
  import type { CommandDefinition, CommandEntry, CommandsView, TagState } from './types';

  let { states }: { states: Record<string, TagState | null> } = $props();

  const OPEN_POLL_MS = 500;
  const IDLE_POLL_MS = 3000;
  const UNKNOWN_TEXT = 'outcome unknown — the write may or may not have happened; check the process';

  let view = $state<CommandsView | null>(null);
  let problem = $state('');
  let drafts = $state<Record<string, string | number | null>>({});
  let confirming = $state<string | null>(null);
  let requestId = '';
  let sending = $state(false);
  let refusals = $state<Record<string, string>>({});
  let latest = $state<Record<string, string>>({});
  let timer: ReturnType<typeof setTimeout> | null = null;
  let stopped = false;

  async function load(): Promise<boolean> {
    try {
      const answer = await getInBackground('/api/v1/commands');
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      view = (await answer.json()) as CommandsView;
      problem = '';
      return true;
    } catch (e) {
      problem = `Cannot read the command journal (${String(e)}); retrying.`;
      return false;
    }
  }

  function anyOpen(): boolean {
    return (view?.commands ?? []).some((c) => !c.final);
  }

  async function poll(): Promise<void> {
    await load();
    if (stopped) return;
    timer = setTimeout(() => void poll(), anyOpen() ? OPEN_POLL_MS : IDLE_POLL_MS);
  }

  void poll();

  onDestroy(() => {
    stopped = true;
    if (timer) clearTimeout(timer);
  });

  function current(def: CommandDefinition): number | boolean | null {
    if (!def.feedback_tag) return null;
    const state = states[def.feedback_tag];
    if (!state || state.quality === 'BAD') return null;
    return state.value;
  }

  function shown(value: number | boolean | null | undefined, unit: string | null): string {
    if (value === null || value === undefined) return '—';
    if (typeof value === 'boolean') return value ? 'true' : 'false';
    const text = Number.isInteger(value) ? String(value) : value.toFixed(2);
    return unit ? `${text} ${unit}` : text;
  }

  function onDays(days: string[] | null): string {
    return days === null || days.length === 7 ? '' : ` on ${days.join(', ')}`;
  }

  function parsed(def: CommandDefinition): number | boolean | null {
    const text = String(drafts[def.command] ?? '').trim();
    if (def.type === 'bool') return text === 'true' ? true : text === 'false' ? false : null;
    if (text === '') return null;
    const n = Number(text);
    return Number.isFinite(n) ? n : null;
  }

  function entryFor(def: CommandDefinition): CommandEntry | null {
    const commands = view?.commands ?? [];
    const id = latest[def.command];
    return (id ? commands.find((c) => c.id === id) : undefined) ?? commands.find((c) => c.command === def.command) ?? null;
  }

  function describe(entry: CommandEntry): string {
    const reason = entry.reason ? ` (${entry.reason})` : '';
    switch (entry.state) {
      case 'ISSUED':
        return 'sent — waiting for the edge';
      case 'DELIVERED':
        return 'delivered — writing to the device';
      case 'EXECUTED':
        if (entry.events.some((e) => e.reason === 'readback_failed')) {
          return 'read-back failed — the write may have happened; awaiting feedback';
        }
        return entry.final ? 'written and read back' : 'written — awaiting feedback';
      case 'CONFIRMED':
        return 'succeeded — the feedback reached the new value';
      case 'REJECTED':
        return `rejected${reason} — nothing was written`;
      case 'EXPIRED':
        return `expired${reason} — the edge did not execute it`;
      case 'FAILED':
        return entry.outcome_unknown ? UNKNOWN_TEXT : `failed${reason}`;
    }
  }

  function ask(def: CommandDefinition): void {
    refusals[def.command] = '';
    if (parsed(def) === null) {
      refusals[def.command] = def.type === 'bool' ? 'Choose true or false.' : 'Enter a number.';
      return;
    }
    requestId = crypto.randomUUID();
    confirming = def.command;
  }

  async function send(def: CommandDefinition): Promise<void> {
    const value = parsed(def);
    if (value === null) return;
    sending = true;
    try {
      const answer = await fetch('/api/v1/commands', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ command: def.command, value, request_id: requestId, confirmed: true }),
      });
      const body = (await answer.json()) as { command?: CommandEntry; error?: { code: string; message: string } };
      if (body.command) latest[def.command] = body.command.id;
      refusals[def.command] = body.error ? `${body.error.code}: ${body.error.message}` : '';
      confirming = null;
      if (!(await load()) && body.command) {
        refusals[def.command] = 'Sent; refreshing the journal failed — it retries, and the record will appear below.';
      }
    } catch (e) {
      refusals[def.command] = `No answer from the server (${String(e)}): the outcome is unknown. Check the command journal below before sending again; Confirm repeats this same request and never writes twice.`;
    } finally {
      sending = false;
    }
  }

  async function setManual(scope: string, manual: boolean): Promise<void> {
    problem = '';
    try {
      const answer = await fetch('/api/v1/manual', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ scope, manual }),
      });
      if (!answer.ok) {
        const body = (await answer.json()) as { error?: { code: string; message: string } };
        problem = body.error ? `${body.error.code}: ${body.error.message}` : `HTTP ${answer.status}`;
      }
    } catch (e) {
      problem = `No answer from the server (${String(e)}); manual mode may not have changed.`;
    }
    await load();
  }

  function unsuccessful(entry: CommandEntry): boolean {
    return entry.outcome_unknown || entry.state === 'FAILED' || entry.state === 'REJECTED' || entry.state === 'EXPIRED';
  }

  function time(ts: number): string {
    return new Date(ts).toLocaleTimeString();
  }
</script>

<section class="panel" aria-labelledby="commands-heading" data-testid="command-panel">
  <h2 class="panel-title" id="commands-heading">Commands <span class="muted">WRITE path · every write is confirmed and journaled</span></h2>
  {#if problem}
    <p class="banner fault-text" role="alert">{problem}</p>
  {/if}
  {#if view && !view.enabled}
    <p class="muted" data-testid="commands-disabled">{view.reason}</p>
  {:else if view}
    {#each view.manual as m (m.scope)}
      <p class="banner manual" data-testid="manual-scope" data-scope={m.scope}>
        <span class="badge inverted">MANUAL</span>
        <span><code>{m.scope}</code> — rules here send nothing · by {m.identity} at {time(m.ts)}{#if m.reason}: {m.reason}{/if}</span>
        {#if view.manual_allowed}
          <button type="button" onclick={() => void setManual(m.scope, false)}>Resume automation</button>
        {/if}
      </p>
    {/each}
    {#each view.definitions as def (def.command)}
      {@const entry = entryFor(def)}
      <div class="control" data-testid="command-{def.command}">
        <div class="head">
          <code>{def.command}</code>
          {#if def.feedback_tag}<span class="muted">feedback <code>{def.feedback_tag}</code>: <strong data-testid="feedback-value">{shown(current(def), def.unit)}</strong></span>{/if}
        </div>
        {#each def.rules as r (r.rule)}
          <p class="rule" data-testid="rule-{r.rule}">
            <span class="badge mode" class:inverted={r.manual}>{r.manual ? 'MANUAL' : 'AUTO'}</span>
            <span>
              {#if r.when !== null}
                <code>{r.rule}</code>: when <code>{r.when}</code> → {shown(r.value, def.unit)}{#if r.release !== null}; {#if r.until}until <code>{r.until}</code>{:else}after{/if} → {shown(r.release, def.unit)}{/if}
              {:else if r.at !== null}
                <code>{r.rule}</code>: at <code>{r.at}</code>{onDays(r.days)} → {shown(r.value, def.unit)}
              {:else}
                <code>{r.rule}</code>: from <code>{r.from}</code>{onDays(r.days)} → {shown(r.value, def.unit)}{#if r.release !== null}; at <code>{r.to}</code> → {shown(r.release, def.unit)}{/if}
              {/if}
            </span>
            {#if view.manual_allowed && !r.manual}
              <button type="button" onclick={() => void setManual(r.rule, true)}>Disable</button>
            {/if}
          </p>
        {/each}
        {#if view.manual_allowed && def.rules.some((r) => !r.manual)}
          <button type="button" onclick={() => void setManual(def.command, true)} class="take-manual" data-testid="manual-button">Take {def.command} in manual</button>
        {/if}
        {#if !def.allowed}
          <p class="muted">This command needs the {def.requires_role} role.</p>
        {:else}
          <div class="row">
            <label>
              Setpoint
              {#if def.type === 'bool'}
                <select bind:value={drafts[def.command]} data-testid="setpoint-input" disabled={confirming !== null}>
                  <option value="">choose</option>
                  <option value="true">true</option>
                  <option value="false">false</option>
                </select>
              {:else}
                <input
                  type="number"
                  step="any"
                  min={def.limits?.[0]}
                  max={def.limits?.[1]}
                  bind:value={drafts[def.command]}
                  data-testid="setpoint-input"
                  disabled={confirming !== null}
                />
              {/if}
              {#if def.unit}<span class="muted">{def.unit}</span>{/if}
            </label>
            {#if def.limits}<span class="muted">limits {def.limits[0]}–{def.limits[1]}</span>{/if}
            {#if def.max_step !== null}<span class="muted">max step {def.max_step}</span>{/if}
            {#if confirming !== def.command}
              <button type="button" onclick={() => ask(def)} disabled={confirming !== null} data-testid="send-button">Send…</button>
            {/if}
          </div>
          {#if confirming === def.command}
            <div class="banner confirm" role="alertdialog" aria-label="Confirm {def.command}" data-testid="confirm-step">
              <p>
                Set <code>{def.command}</code> from <strong>{shown(current(def), def.unit)}</strong> to
                <strong>{shown(parsed(def), def.unit)}</strong>{#if def.max_step !== null}; max step {def.max_step}{/if}. This writes to the
                device.
              </p>
              <button type="button" class="primary" onclick={() => void send(def)} disabled={sending} data-testid="confirm-button">Confirm</button>
              <button type="button" onclick={() => (confirming = null)} disabled={sending} data-testid="cancel-button">Cancel</button>
            </div>
          {/if}
          {#if refusals[def.command]}
            <p class="banner fault-text" role="alert" data-testid="command-error">{refusals[def.command]}</p>
          {/if}
          {#if entry}
            <p class="state" class:fault-text={unsuccessful(entry)} aria-live="polite" data-testid="command-state" data-state={entry.state}>
              <span class="badge" class:fault={unsuccessful(entry)}>{entry.state}</span>
              {shown(entry.value, def.unit)} · {describe(entry)}{#if entry.corrections > 0}<span class="badge fault correction"
                  >{entry.corrections} correction(s) arrived later — see the journal</span
                >{/if}
            </p>
          {/if}
        {/if}
      </div>
    {/each}
    <h3 class="subheading">Journal</h3>
    {#if view.commands.length === 0}
      <p class="muted">No commands yet.</p>
    {:else}
      <div class="table-scroll">
        <table>
          <thead>
            <tr><th scope="col">Time</th><th scope="col">Command</th><th scope="col">Value</th><th scope="col">State</th><th scope="col">Reason</th><th scope="col">Who</th></tr>
          </thead>
          <tbody>
            {#each view.commands as c (c.id)}
              <tr data-testid="journal-row" data-command={c.command} data-state={c.state}>
                <td>{time(c.issued_at)}</td>
                <td><code>{c.command}</code></td>
                <td data-testid="journal-value">{shown(c.value, null)}</td>
                <td class:fault-text={unsuccessful(c)}><code>{c.state}</code>{#if !c.final}<span class="muted"> (open)</span>{/if}</td>
                <td class:fault-text={unsuccessful(c)}>
                  {c.outcome_unknown ? 'outcome unknown' : (c.reason ?? '')}
                  {#if c.corrections > 0}<span class="badge fault correction" data-testid="journal-correction">{c.corrections} correction(s)</span>{/if}
                </td>
                <td>{c.identity} ({c.role})</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  {/if}
</section>

<style>
  .manual,
  .confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    margin-bottom: var(--space-3);
    border-left-color: var(--text);
  }
  .confirm {
    margin: var(--space-3) 0 0;
  }
  .confirm p {
    flex-basis: 100%;
  }
  .control {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4) 0;
    border-top: 1px solid var(--line);
  }
  .head,
  .row,
  .rule {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-4);
  }
  .head > code {
    font-size: var(--text-md);
    font-weight: 700;
  }
  .head strong {
    color: var(--text);
  }
  .rule {
    gap: var(--space-2) var(--space-3);
    font-size: var(--text-sm);
  }
  .mode {
    min-width: 4.75rem;
    padding: var(--space-1) var(--space-2);
    border-width: 2px;
    border-color: var(--text);
    color: var(--text);
    font-size: var(--text-sm);
    text-align: center;
  }
  .mode.inverted {
    color: var(--surface);
  }
  .take-manual {
    align-self: flex-start;
  }
  label {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-weight: 600;
  }
  input,
  select {
    width: 7.5rem;
  }
  .state {
    font-size: var(--text-sm);
  }
  .correction {
    margin-left: var(--space-2);
  }
</style>
