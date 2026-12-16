<script lang="ts">
  import { onDestroy } from 'svelte';
  import { describe, shown, submitCommand, unsuccessful } from './command';
  import CommandJournal from './CommandJournal.svelte';
  import CommandRule from './CommandRule.svelte';
  import ConfirmStep from './ConfirmStep.svelte';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import Panel from './kit/Panel.svelte';
  import Select from './kit/Select.svelte';
  import { COMMAND_STATE_WORDS } from './display';
  import { getInBackground } from './session';
  import type { CommandDefinition, CommandEntry, CommandsView, TagState } from './types';

  const BOOL_CHOICES = [
    { id: '', label: 'choose' },
    { id: 'true', label: 'true' },
    { id: 'false', label: 'false' },
  ];

  let { states, scope }: { states: Record<string, TagState | null>; scope?: (def: CommandDefinition) => boolean } = $props();

  const OPEN_POLL_MS = 500;
  const IDLE_POLL_MS = 3000;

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

  function manualScopesOf(def: CommandDefinition): string[] {
    return [def.command.split('.')[0], def.command, ...def.rules.map((r) => r.rule)];
  }

  let definitions = $derived((view?.definitions ?? []).filter((def) => !scope || scope(def)));
  let manual = $derived(
    (view?.manual ?? []).filter((m) => !scope || definitions.some((d) => manualScopesOf(d).includes(m.scope))),
  );
  let journal = $derived((view?.commands ?? []).filter((c) => !scope || definitions.some((d) => d.command === c.command)));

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
    const { entry, refusal, transportFailed } = await submitCommand(def.command, value, requestId);
    if (entry) latest[def.command] = entry.id;
    refusals[def.command] = refusal;
    if (!transportFailed) confirming = null;
    if (!(await load()) && entry) {
      refusals[def.command] = 'Sent; refreshing the journal failed — it retries, and the record will appear below.';
    }
    sending = false;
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

  function time(ts: number): string {
    return new Date(ts).toLocaleTimeString();
  }
</script>

<div data-testid="command-panel">
  <Panel title="Commands">
    <p class="muted write-path">WRITE path · every write is confirmed and journaled</p>
    {#if problem}
      <p class="banner fault-text" role="alert">{problem}</p>
    {/if}
    {#if view && !view.enabled}
      <p class="muted" data-testid="commands-disabled">{view.reason}</p>
    {:else if view}
      {#each manual as m (m.scope)}
        <p class="banner manual" data-testid="manual-scope" data-scope={m.scope}>
          <Badge tone="inverted">MANUAL</Badge>
          <span><code>{m.scope}</code> — rules here send nothing · by {m.identity} at {time(m.ts)}{#if m.reason}: {m.reason}{/if}</span>
          {#if view.manual_allowed}
            <Button size="sm" onclick={() => void setManual(m.scope, false)}>Resume automation</Button>
          {/if}
        </p>
      {/each}
      {#if scope && definitions.length === 0}
        <p class="muted" data-testid="no-commands">No command targets this tag.</p>
      {/if}
      {#each definitions as def (def.command)}
        {@const entry = entryFor(def)}
        <div class="control" data-testid="command-{def.command}">
          <div class="head">
            <code>{def.command}</code>
            {#if def.feedback_tag}<span class="muted">feedback <code>{def.feedback_tag}</code>: <strong data-testid="feedback-value">{shown(current(def), def.unit)}</strong></span>{/if}
          </div>
          {#each def.rules as r (r.rule)}
            <CommandRule {def} rule={r} canSwitch={view.manual_allowed} onswitch={(rule) => void setManual(rule, true)} />
          {/each}
          {#if view.manual_allowed && def.rules.some((r) => !r.manual)}
            <span class="take-manual"><Button size="sm" onclick={() => void setManual(def.command, true)} testid="manual-button">Take {def.command} in manual</Button></span>
          {/if}
          {#if !def.allowed}
            <p class="muted">This command needs the {def.requires_role} role.</p>
          {:else}
            <div class="row">
              <label>
                Setpoint
                {#if def.type === 'bool'}
                  <Select label="Setpoint" options={BOOL_CHOICES} value={String(drafts[def.command] ?? '')} onchange={(v) => (drafts[def.command] = v)} testid="setpoint-input" disabled={confirming !== null} />
                {:else}
                  <span class="k-field" data-size="md">
                    <input class="k-input" type="number" step="any" min={def.limits?.[0]} max={def.limits?.[1]} bind:value={drafts[def.command]} data-testid="setpoint-input" disabled={confirming !== null} />
                  </span>
                {/if}
                {#if def.unit}<span class="muted">{def.unit}</span>{/if}
              </label>
              {#if def.limits}<span class="muted">limits {def.limits[0]}–{def.limits[1]}</span>{/if}
              {#if def.max_step !== null}<span class="muted">max step {def.max_step}</span>{/if}
              {#if confirming !== def.command}
                <Button onclick={() => ask(def)} disabled={confirming !== null} testid="send-button">Send…</Button>
              {/if}
            </div>
            {#if confirming === def.command}
              <ConfirmStep label="Confirm {def.command}" testid="confirm-step" confirmTestid="confirm-button" cancelTestid="cancel-button" busy={sending} onconfirm={() => void send(def)} oncancel={() => (confirming = null)}>
                Set <code>{def.command}</code> from <strong>{shown(current(def), def.unit)}</strong> to
                <strong>{shown(parsed(def), def.unit)}</strong>{#if def.max_step !== null}; max step {def.max_step}{/if}. This writes to the device.
              </ConfirmStep>
            {/if}
            {#if refusals[def.command]}
              <p class="banner fault-text" role="alert" data-testid="command-error">{refusals[def.command]}</p>
            {/if}
            {#if entry}
              <p class="state" class:fault-text={unsuccessful(entry)} aria-live="polite" data-testid="command-state" data-state={entry.state}>
                <Badge tone={unsuccessful(entry) ? 'fault' : 'neutral'}>{COMMAND_STATE_WORDS[entry.state]}</Badge>
                {shown(entry.value, def.unit)} · {describe(entry)}{#if entry.corrections > 0}<Badge tone="fault">{entry.corrections} correction(s) arrived later — see the journal</Badge>{/if}
              </p>
            {/if}
          {/if}
        </div>
      {/each}
      {#if !scope || definitions.length > 0}
        <h3 class="subheading">Journal</h3>
        {#if journal.length === 0}
          <p class="muted">No commands yet.</p>
        {:else}
          <CommandJournal {journal} />
        {/if}
      {/if}
    {/if}
  </Panel>
</div>

<style>
  .write-path {
    margin-bottom: var(--space-3);
  }
  .manual {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    margin-bottom: var(--space-3);
    border-left-color: var(--text);
  }
  .control {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-3) 0;
    border-top: 1px solid var(--line);
  }
  .control:first-of-type {
    padding-top: 0;
    border-top: 0;
  }
  .head,
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-4);
  }
  .head > code {
    font-size: var(--text-md);
    font-weight: var(--weight-bold);
  }
  .take-manual {
    align-self: flex-start;
  }
  label {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-weight: var(--weight-semibold);
  }
  label :global(.k-field) {
    width: 7.5rem;
  }
  .state {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--type-body);
  }
</style>
