<script lang="ts">
  import { dateTime } from './display';
  import { link } from './link.svelte';

  let { now }: { now: number } = $props();
</script>

<div class="strip" role="alert" data-testid="blind">
  <b>NO LIVE DATA</b>
  {#if link.lastKnown === null}
    <span>Nothing has been received from the server yet.</span>
  {:else}
    <span>This screen shows the state at <b data-testid="last-known">{dateTime(link.lastKnown, now)}</b>. What has happened since, alarms included, is not known.</span>
  {/if}
  <span>Commands are off until the connection returns. If something must stop now, use the stop at the equipment.</span>
</div>

<style>
  .strip {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--space-1) var(--space-3);
    padding: var(--space-2) var(--space-3);
    background: var(--fault);
    color: var(--surface);
    font-size: var(--type-lead);
  }
</style>
