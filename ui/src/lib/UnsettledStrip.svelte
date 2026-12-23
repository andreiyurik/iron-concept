<script lang="ts">
  import { describe, shown } from './command';
  import { dateTime } from './display';
  import Button from './kit/Button.svelte';
  import { knownOutcome } from './link.svelte';
  import { commandLabel } from './titles.svelte';
  import { unsettled } from './unsettled.svelte';

  let { now }: { now: number } = $props();
</script>

{#each unsettled.list as { sent, sentAt, sentBy, entry } (sent.requestId)}
  <div class="banner unsettled" role="alert" data-testid="unsettled" data-command={sent.command}>
    <span>
      <b>{commandLabel(sent.command)} → {shown(sent.value, null)}:</b>
      sent by {sentBy} at {dateTime(sentAt, now)}, {#if entry}{describe(knownOutcome(entry))}.{:else}outcome unknown: no answer came. It may still be carried out, and Cancel does not recall it. Check the equipment and the command journal.{/if}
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
