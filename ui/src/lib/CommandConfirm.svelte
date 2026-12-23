<script lang="ts">
  import { onDestroy } from 'svelte';
  import { describe, shown, unsuccessful } from './command';
  import type { CommandFlow } from './commandflow.svelte';
  import { COMMAND_STATE_WORDS } from './display';
  import { writesTo } from './link.svelte';
  import ConfirmStep from './ConfirmStep.svelte';
  import Badge from './kit/Badge.svelte';

  interface Props {
    flow: CommandFlow;
    name?: (command: string) => string;
    unitOf?: (command: string) => string | null;
    labelOf?: (value: number | boolean | null) => string | undefined;
  }

  let { flow, name, unitOf = () => null, labelOf }: Props = $props();

  onDestroy(() => flow.close());
</script>

{#snippet target(command: string)}{#if name}{name(command)}{:else}<code>{command}</code>{/if}{/snippet}
{#snippet sent(command: string, value: number | boolean | null)}{@const label = labelOf?.(value)}{#if label}<strong>{label}</strong>, writes{' '}{/if}<strong>{shown(value, unitOf(command))}</strong>{/snippet}

{#if flow.pending}
  <div class="step">
    <ConfirmStep label="Confirm {name?.(flow.pending.command) ?? flow.pending.command}" testid="mimic-confirm" confirmTestid="mimic-confirm-button" busy={flow.sending} onconfirm={() => void flow.confirm()} oncancel={() => flow.cancel()}>
      {@render target(flow.pending.command)}: {@render sent(flow.pending.command, flow.pending.value)}. {writesTo()}
    </ConfirmStep>
  </div>
{/if}
{#each Object.entries(flow.refusals).filter(([, refusal]) => refusal) as [command, refusal] (command)}
  <p class="banner fault-text" role="alert" data-testid="mimic-command-error" data-command={command}>{#if command !== flow.about}{@render target(command)}:{' '}{/if}{refusal}</p>
{/each}
{#if flow.entry}
  <p class="state" class:fault-text={unsuccessful(flow.entry)} aria-live="polite" data-testid="mimic-command-state" data-state={flow.entry.state}>
    <Badge tone={unsuccessful(flow.entry) ? 'fault' : 'neutral'}>{COMMAND_STATE_WORDS[flow.entry.state]}</Badge>
    {@render target(flow.entry.command)}: {@render sent(flow.entry.command, flow.entry.value)} · {describe(flow.entry, flow.tells(flow.entry))}
  </p>
{/if}

<style>
  .step,
  .state {
    margin-top: var(--space-3);
  }
  .state {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--type-body);
  }
</style>
