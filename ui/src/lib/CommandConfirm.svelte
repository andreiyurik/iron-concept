<script lang="ts">
  import { onDestroy } from 'svelte';
  import { describe, shown, unsuccessful } from './command';
  import type { CommandFlow } from './commandflow.svelte';
  import ConfirmStep from './ConfirmStep.svelte';
  import Badge from './kit/Badge.svelte';

  let { flow, unit = null }: { flow: CommandFlow; unit?: string | null } = $props();

  onDestroy(() => flow.stop());
</script>

{#if flow.pending}
  <div class="step">
    <ConfirmStep label="Confirm {flow.pending.command}" testid="mimic-confirm" confirmTestid="mimic-confirm-button" busy={flow.sending} onconfirm={() => void flow.confirm()} oncancel={() => flow.cancel()}>
      Send <code>{flow.pending.command}</code> = <strong>{shown(flow.pending.value, unit)}</strong>. This writes to the device.
    </ConfirmStep>
  </div>
{/if}
{#if flow.refusal}<p class="banner fault-text" role="alert" data-testid="mimic-command-error">{flow.refusal}</p>{/if}
{#if flow.entry}
  <p class="state" class:fault-text={unsuccessful(flow.entry)} aria-live="polite" data-testid="mimic-command-state" data-state={flow.entry.state}>
    <Badge tone={unsuccessful(flow.entry) ? 'fault' : 'neutral'}>{flow.entry.state}</Badge>
    <code>{flow.entry.command}</code> = {shown(flow.entry.value, unit)} · {describe(flow.entry)}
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
