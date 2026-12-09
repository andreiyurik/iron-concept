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

  function inManual(scope: string): boolean {
    return (view?.manual ?? []).some((m) => m.scope === scope);
  }

  function time(ts: number): string {
    return new Date(ts).toLocaleTimeString();
  }
</script>

<section class="commands" aria-labelledby="commands-heading" data-testid="command-panel">
  <h2 id="commands-heading">Commands <span class="sub">WRITE path</span></h2>
  {#if problem}
    <p class="problem" role="alert">{problem}</p>
  {/if}
  {#if view && !view.enabled}
    <p class="disabled" data-testid="commands-disabled">{view.reason}</p>
  {:else if view}
    {#each view.manual as m (m.scope)}
      <p class="manual" data-testid="manual-scope" data-scope={m.scope}>
        <strong>Manual:</strong> <code>{m.scope}</code> — rules here send nothing · by {m.identity} at {time(m.ts)}{#if m.reason}: {m.reason}{/if}
        <button type="button" onclick={() => void setManual(m.scope, false)}>Resume automation</button>
      </p>
    {/each}
    {#each view.definitions as def (def.command)}
      {@const entry = entryFor(def)}
      <div class="control" data-testid="command-{def.command}">
        <div class="head">
          <code>{def.command}</code>
          {#if def.feedback_tag}<span class="feedback">feedback <code>{def.feedback_tag}</code>: <strong data-testid="feedback-value">{shown(current(def), def.unit)}</strong></span>{/if}
        </div>
        {#each def.rules as r (r.rule)}
          <p class="rule" class:held={r.manual} data-testid="rule-{r.rule}">
            <span class="badge">{r.manual ? 'MANUAL' : 'AUTO'}</span>
            <code>{r.rule}</code>: when <code>{r.when}</code> → {shown(r.value, def.unit)}{#if r.release !== null}; {#if r.until}until <code>{r.until}</code>{:else}after{/if} → {shown(r.release, def.unit)}{/if}
            {#if !inManual(r.rule)}
              <button type="button" onclick={() => void setManual(r.rule, true)}>Disable</button>
            {/if}
          </p>
        {/each}
        {#if def.rules.length > 0 && !inManual(def.command)}
          <button type="button" onclick={() => void setManual(def.command, true)} data-testid="manual-button">Take {def.command} in manual</button>
        {/if}
        {#if !def.allowed}
          <p class="disabled">This command needs the {def.requires_role} role.</p>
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
              {#if def.unit}<span class="unit">{def.unit}</span>{/if}
            </label>
            {#if def.limits}<span class="hint">limits {def.limits[0]}–{def.limits[1]}</span>{/if}
            {#if def.max_step !== null}<span class="hint">max step {def.max_step}</span>{/if}
            {#if confirming !== def.command}
              <button type="button" onclick={() => ask(def)} disabled={confirming !== null} data-testid="send-button">Send…</button>
            {/if}
          </div>
          {#if confirming === def.command}
            <div class="confirm" role="alertdialog" aria-label="Confirm {def.command}" data-testid="confirm-step">
              <p>
                Set <code>{def.command}</code> from <strong>{shown(current(def), def.unit)}</strong> to
                <strong>{shown(parsed(def), def.unit)}</strong>{#if def.max_step !== null}; max step {def.max_step}{/if}. This writes to the
                device.
              </p>
              <button type="button" class="go" onclick={() => void send(def)} disabled={sending} data-testid="confirm-button">Confirm</button>
              <button type="button" onclick={() => (confirming = null)} disabled={sending} data-testid="cancel-button">Cancel</button>
            </div>
          {/if}
          {#if refusals[def.command]}
            <p class="refused" role="alert" data-testid="command-error">{refusals[def.command]}</p>
          {/if}
          {#if entry}
            <p
              class="state {entry.state.toLowerCase()}"
              class:unknown={entry.outcome_unknown}
              aria-live="polite"
              data-testid="command-state"
              data-state={entry.state}
            >
              <span class="badge">{entry.state}</span>
              {shown(entry.value, def.unit)} · {describe(entry)}{#if entry.corrections > 0}<span class="correction"
                  >{entry.corrections} correction(s) arrived later — see the journal</span
                >{/if}
            </p>
          {/if}
        {/if}
      </div>
    {/each}
    <h3>Journal</h3>
    {#if view.commands.length === 0}
      <p class="none">No commands yet.</p>
    {:else}
      <table>
        <thead>
          <tr><th scope="col">Time</th><th scope="col">Command</th><th scope="col">Value</th><th scope="col">State</th><th scope="col">Reason</th><th scope="col">Who</th></tr>
        </thead>
        <tbody>
          {#each view.commands as c (c.id)}
            <tr data-testid="journal-row" data-command={c.command} data-state={c.state} class:unknown={c.outcome_unknown}>
              <td>{time(c.issued_at)}</td>
              <td><code>{c.command}</code></td>
              <td data-testid="journal-value">{shown(c.value, null)}</td>
              <td>{c.state}{#if !c.final}<span class="open"> (open)</span>{/if}</td>
              <td>
                {c.outcome_unknown ? 'outcome unknown' : (c.reason ?? '')}
                {#if c.corrections > 0}<span class="correction" data-testid="journal-correction">{c.corrections} correction(s)</span>{/if}
              </td>
              <td>{c.identity} ({c.role})</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  {/if}
</section>

<style>
  .manual {
    border-left: 3px solid var(--uncertain);
    padding-left: 0.5rem;
  }
  .rule.held {
    opacity: 0.7;
  }
  .commands {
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
  h3 {
    font-size: 0.95rem;
    color: var(--muted);
    margin: 0.9rem 0 0.4rem;
  }
  .sub,
  .hint,
  .unit,
  .open,
  .none {
    color: var(--muted);
    font-size: 0.85rem;
  }
  .none,
  .disabled,
  .problem,
  .refused,
  .state {
    margin: 0.4rem 0 0;
  }
  .disabled {
    color: var(--muted);
  }
  .problem,
  .refused {
    color: var(--alarm);
  }
  .control {
    border-top: 1px solid var(--line);
    padding: 0.5rem 0;
  }
  .head {
    display: flex;
    gap: 1rem;
    align-items: baseline;
    flex-wrap: wrap;
  }
  .feedback {
    font-size: 0.9rem;
    color: var(--muted);
  }
  .feedback strong {
    color: var(--text);
  }
  .row {
    display: flex;
    gap: 0.75rem;
    align-items: center;
    flex-wrap: wrap;
    margin-top: 0.4rem;
  }
  input,
  select {
    font: inherit;
    width: 7rem;
    margin-left: 0.4rem;
    padding: 0.15rem 0.35rem;
    background: var(--panel-2);
    color: var(--text);
    border: 1px solid var(--line);
    border-radius: 4px;
  }
  .confirm {
    margin-top: 0.5rem;
    padding: 0.5rem 0.75rem;
    border: 1px solid var(--uncertain);
    border-radius: 4px;
    background: var(--panel-2);
  }
  .confirm p {
    margin: 0 0 0.5rem;
  }
  .badge {
    display: inline-block;
    padding: 0 0.35rem;
    margin-right: 0.4rem;
    border-radius: 3px;
    border: 1px solid var(--line);
    font-size: 0.8rem;
  }
  .state.confirmed .badge,
  .state.executed .badge {
    border-color: var(--good);
    color: var(--good);
  }
  .state.failed .badge,
  .state.rejected .badge,
  .state.expired .badge {
    border-color: var(--alarm);
    color: var(--alarm);
  }
  .state.unknown,
  tr.unknown td {
    color: var(--uncertain);
    font-weight: 600;
  }
  .correction {
    margin-left: 0.5rem;
    font-size: 0.8rem;
    color: var(--uncertain);
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.9rem;
  }
  th,
  td {
    text-align: left;
    padding: 0.3rem 0.5rem;
    border-top: 1px solid var(--line);
    vertical-align: top;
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
  button.go {
    border-color: var(--uncertain);
  }
  button:disabled {
    opacity: 0.6;
    cursor: default;
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
</style>
