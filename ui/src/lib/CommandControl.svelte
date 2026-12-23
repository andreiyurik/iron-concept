<script lang="ts">
  import { onDestroy } from 'svelte';
  import { describe, feedbackText, shown, unsuccessful } from './command';
  import CommandRule from './CommandRule.svelte';
  import ConfirmStep from './ConfirmStep.svelte';
  import { COMMAND_STATE_WORDS } from './display';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import Select from './kit/Select.svelte';
  import { submitCommand } from './submit';
  import { unsettled } from './unsettled.svelte';
  import type { CommandDefinition, CommandEntry, TagInfo, TagState, Words } from './types';

  const BOOL_CHOICES = [
    { id: '', label: 'choose' },
    { id: 'true', label: 'On' },
    { id: 'false', label: 'Off' },
  ];

  interface Props {
    def: CommandDefinition;
    commands: CommandEntry[];
    manualAllowed: boolean;
    states: Record<string, TagState | null>;
    tags: Map<string, TagInfo>;
    words?: Map<string, Words>;
    name?: string;
    confirming: string | null;
    onswitch: (scope: string, manual: boolean) => void;
    onrefresh: () => Promise<boolean>;
  }

  let { def, commands, manualAllowed, states, tags, words, name, confirming = $bindable(), onswitch, onrefresh }: Props = $props();

  let draft = $state<string | number | null>(null);
  let refusal = $state('');
  let latest = $state('');
  let sending = $state(false);
  let requestId = '';
  let closed = false;
  onDestroy(() => (closed = true));

  let entry = $derived((latest ? commands.find((c) => c.id === latest) : undefined) ?? commands.find((c) => c.command === def.command) ?? null);

  let current = $derived(feedbackText(def, states, tags, words));

  function parsed(): number | boolean | null {
    const text = String(draft ?? '').trim();
    if (def.type === 'bool') return text === 'true' ? true : text === 'false' ? false : null;
    if (text === '') return null;
    const n = Number(text);
    return Number.isFinite(n) ? n : null;
  }

  function ask(): void {
    refusal = '';
    if (parsed() === null) {
      refusal = def.type === 'bool' ? 'Choose On or Off.' : 'Enter a number.';
      return;
    }
    requestId = crypto.randomUUID();
    confirming = def.command;
  }

  function learn(sent: string, found: CommandEntry): boolean {
    if (closed || confirming !== def.command || requestId !== sent) return false;
    latest = found.id;
    refusal = '';
    confirming = null;
    return true;
  }

  function cancel(): void {
    confirming = null;
    refusal = '';
  }

  async function send(): Promise<void> {
    const value = parsed();
    if (value === null) return;
    sending = true;
    const sent = { command: def.command, value, requestId };
    const result = await submitCommand(sent.command, value, sent.requestId);
    if (result.entry) latest = result.entry.id;
    refusal = result.refusal;
    if (result.transportFailed) {
      if (result.outcomeUnknown) unsettled.add(sent, (found) => learn(sent.requestId, found));
    } else {
      unsettled.drop(sent.requestId);
      confirming = null;
    }
    if (!(await onrefresh()) && result.entry) {
      refusal = 'Sent; refreshing the journal failed — it retries, and the record will appear below.';
    }
    sending = false;
  }
</script>

<div class="control" data-testid="command-{def.command}">
  <div class="head">
    {#if name === undefined}<code>{def.command}</code>{:else if def.description}<span class="muted">{def.description}</span>{/if}
    {#if def.feedback_tag}
      <span class="muted">{#if name === undefined}feedback <code>{def.feedback_tag}</code>{:else}Now{/if}: <strong data-testid="feedback-value">{current}</strong></span>
    {/if}
  </div>
  {#each def.rules as r (r.rule)}
    <CommandRule {def} rule={r} operator={name !== undefined} canSwitch={manualAllowed} onswitch={(rule) => onswitch(rule, true)} />
  {/each}
  {#if manualAllowed && def.rules.some((r) => !r.manual)}
    <span class="take-manual"><Button size="sm" onclick={() => onswitch(def.command, true)} testid="manual-button">{name === undefined ? `Take ${def.command} in manual` : 'Take manual'}</Button></span>
  {/if}
  {#if !def.allowed}
    <p class="muted">This command needs the {def.requires_role} role.</p>
  {:else}
    <div class="row">
      <label>
        Setpoint
        {#if def.type === 'bool'}
          <Select label="Setpoint" options={BOOL_CHOICES} value={String(draft ?? '')} onchange={(v) => (draft = v)} testid="setpoint-input" disabled={confirming !== null} />
        {:else}
          <span class="k-field" data-size="md">
            <input class="k-input" type="number" step="any" min={def.limits?.[0]} max={def.limits?.[1]} bind:value={draft} data-testid="setpoint-input" disabled={confirming !== null} />
          </span>
        {/if}
        {#if def.unit}<span class="muted">{def.unit}</span>{/if}
      </label>
      {#if def.limits}<span class="muted">limits {def.limits[0]}–{def.limits[1]}</span>{/if}
      {#if def.max_step !== null}<span class="muted">max step {def.max_step}</span>{/if}
      {#if confirming !== def.command}
        <Button onclick={() => ask()} disabled={confirming !== null} testid="send-button">Send…</Button>
      {/if}
    </div>
    {#if confirming === def.command}
      <ConfirmStep label="Confirm {name ?? def.command}" testid="confirm-step" confirmTestid="confirm-button" cancelTestid="cancel-button" busy={sending} onconfirm={() => void send()} oncancel={cancel}>
        Set {#if name === undefined}<code>{def.command}</code>{:else}{name}{/if} from <strong>{current}</strong> to
        <strong>{shown(parsed(), def.unit)}</strong>{#if def.max_step !== null}; max step {def.max_step}{/if}. This writes to the device.
      </ConfirmStep>
    {/if}
    {#if refusal}
      <p class="banner fault-text" role="alert" data-testid="command-error">{refusal}</p>
    {/if}
    {#if entry && !unsettled.covers(def.command)}
      <p class="state" class:fault-text={unsuccessful(entry)} aria-live="polite" data-testid="command-state" data-state={entry.state}>
        <Badge tone={unsuccessful(entry) ? 'fault' : 'neutral'}>{COMMAND_STATE_WORDS[entry.state]}</Badge>
        {shown(entry.value, def.unit)} · {describe(entry)}{#if entry.corrections > 0}<Badge tone="fault">{entry.corrections} correction(s) arrived later — see the journal</Badge>{/if}
      </p>
    {/if}
  {/if}
</div>

<style>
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
