<script lang="ts">
  import { commandLabel, describe, shown } from './command';
  import { clockTime } from './display';
  import Button from './kit/Button.svelte';
  import { knownOutcome } from './link.svelte';
  import { unsettled } from './unsettled.svelte';
</script>

{#each unsettled.list as { sent, sentAt, entry } (sent.requestId)}
  <div class="banner unsettled" role="alert" data-testid="unsettled" data-command={sent.command}>
    <span>
      <b>{commandLabel(sent.command)} → {shown(sent.value, null)}:</b>
      {#if entry}{describe(knownOutcome(entry))}.{:else}sent at {clockTime(sentAt)}, outcome unknown: no answer came. It may still be carried out, and Cancel does not recall it. Check the equipment and the command journal.{/if}
    </span>
    <Button size="sm" onclick={() => unsettled.drop(sent.requestId)} testid="unsettled-dismiss">Dismiss</Button>
  </div>
{/each}

<style>
  .unsettled {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }
</style>
