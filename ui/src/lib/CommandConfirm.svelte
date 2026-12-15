<script lang="ts">
  import { onDestroy } from 'svelte';
  import { describe, shown, unsuccessful } from './command';
  import type { CommandFlow } from './commandflow.svelte';

  let { flow }: { flow: CommandFlow } = $props();

  onDestroy(() => flow.stop());
</script>

{#if flow.pending}
  <div class="banner confirm" role="alertdialog" aria-label="Confirm {flow.pending.command}" data-testid="mimic-confirm">
    <p>Send <code>{flow.pending.command}</code> = <strong>{shown(flow.pending.value, null)}</strong>. This writes to the device.</p>
    <button type="button" class="primary" onclick={() => void flow.confirm()} disabled={flow.sending} data-testid="mimic-confirm-button">Confirm</button>
    <button type="button" onclick={() => flow.cancel()} disabled={flow.sending}>Cancel</button>
  </div>
{/if}
{#if flow.refusal}<p class="banner fault-text" role="alert" data-testid="mimic-command-error">{flow.refusal}</p>{/if}
{#if flow.entry}
  <p class="state" class:fault-text={unsuccessful(flow.entry)} aria-live="polite" data-testid="mimic-command-state" data-state={flow.entry.state}>
    <span class="badge" class:fault={unsuccessful(flow.entry)}>{flow.entry.state}</span>
    <code>{flow.entry.command}</code> = {shown(flow.entry.value, null)} · {describe(flow.entry)}
  </p>
{/if}

<style>
  .confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    margin-top: var(--space-3);
    border-left-color: var(--text);
  }
  .confirm p {
    flex-basis: 100%;
  }
  .state {
    margin-top: var(--space-3);
    font-size: var(--text-sm);
  }
</style>
