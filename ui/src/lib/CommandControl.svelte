<script lang="ts">
  import { describe, feedbackText, shown, unsuccessful } from './command';
  import type { CommandFlow } from './commandflow.svelte';
  import CommandRule from './CommandRule.svelte';
  import ConfirmStep from './ConfirmStep.svelte';
  import { COMMAND_STATE_WORDS } from './display';
  import { writesTo } from './link.svelte';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import Select from './kit/Select.svelte';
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
    flow: CommandFlow;
    onswitch: (scope: string, manual: boolean) => void;
    onrefresh: () => Promise<boolean>;
  }

  let { def, commands, manualAllowed, states, tags, words, name, flow, onswitch, onrefresh }: Props = $props();

  let draft = $state<string | number | null>(null);
  let mistake = $state('');
  let mine = $derived(flow.about === def.command);
  let asked = $derived(flow.pending?.command === def.command ? flow.pending : null);
  let stopOffered = $derived(def.type === 'bool' && asked !== null && (flow.sending || unsettled.names(asked.requestId)));
  let locked = $derived(asked !== null && !stopOffered);
  let refusal = $derived(mistake || (flow.refusals[def.command] ?? ''));
  let followed = $derived(mine ? flow.entry : null);
  let latest = $derived(unsettled.covers(def.command) ? null : (commands.find((c) => c.command === def.command) ?? null));
  let entry = $derived(followed ? (commands.find((c) => c.id === followed.id) ?? followed) : latest);

  let current = $derived(feedbackText(def, states, tags, words));

  function parsed(): number | boolean | null {
    const text = String(draft ?? '').trim();
    if (def.type === 'bool') return text === 'true' ? true : text === 'false' ? false : null;
    if (text === '') return null;
    const n = Number(text);
    return Number.isFinite(n) ? n : null;
  }

  function outside(value: number | boolean): string {
    if (!def.limits || typeof value === 'boolean') return '';
    const [low, high] = def.limits;
    return value < low || value > high ? `Enter a value from ${shown(low, def.unit)} to ${shown(high, def.unit)}.` : '';
  }

  function ask(): void {
    const value = parsed();
    mistake = value === null ? (def.type === 'bool' ? 'Choose On or Off.' : 'Enter a number.') : outside(value);
    if (value !== null && mistake === '') flow.ask(def.command, value);
  }

  async function send(): Promise<void> {
    await flow.confirm();
    await onrefresh();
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
          <Select label="Setpoint" options={BOOL_CHOICES} value={String(draft ?? '')} onchange={(v) => (draft = v)} testid="setpoint-input" disabled={locked} />
        {:else}
          <span class="k-field" data-size="md">
            <input class="k-input" type="number" step="any" min={def.limits?.[0]} max={def.limits?.[1]} bind:value={draft} oninput={() => (mistake = '')} aria-invalid={mistake !== ''} data-testid="setpoint-input" disabled={locked} />
          </span>
        {/if}
        {#if def.unit}<span class="muted">{def.unit}</span>{/if}
      </label>
      {#if def.limits}<span class="muted">limits {def.limits[0]}–{def.limits[1]}</span>{/if}
      {#if def.max_step !== null}<span class="muted">max step {def.max_step}</span>{/if}
      {#if !asked || (stopOffered && parsed() === false && asked.value !== false)}
        <Button onclick={() => ask()} disabled={flow.blocks(def.command, parsed() ?? 0)} testid="send-button">Send…</Button>
      {/if}
    </div>
    {#if asked}
      <ConfirmStep label="Confirm {name ?? def.command}" testid="confirm-step" confirmTestid="confirm-button" cancelTestid="cancel-button" busy={flow.sending} onconfirm={() => void send()} oncancel={() => flow.cancel()}>
        Set {#if name === undefined}<code>{def.command}</code>{:else}{name}{/if} from <strong>{current}</strong> to
        <strong>{shown(asked.value, def.unit)}</strong>{#if def.max_step !== null}; max step {def.max_step}{/if}. {writesTo()}
      </ConfirmStep>
    {/if}
    {#if refusal}
      <p class="banner fault-text" role="alert" data-testid="command-error">{refusal}</p>
    {/if}
    {#if entry}
      <p class="state" class:fault-text={unsuccessful(entry)} aria-live="polite" data-testid="command-state" data-state={entry.state}>
        <Badge tone={unsuccessful(entry) ? 'fault' : 'neutral'}>{COMMAND_STATE_WORDS[entry.state]}</Badge>
        {shown(entry.value, def.unit)} · {describe(entry, mistake === '' && flow.tells(entry))}{#if entry.corrections > 0}<Badge tone="fault">{entry.corrections} correction(s) arrived later — see the journal</Badge>{/if}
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
