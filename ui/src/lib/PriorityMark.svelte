<script lang="ts">
  import { PRIORITY_NAMES } from './display';

  let { priority, unacknowledged, testid }: { priority: number; unacknowledged: boolean; testid?: string } = $props();
</script>

<span
  class="priority p{priority}"
  class:unack={unacknowledged}
  title="{PRIORITY_NAMES[priority]}, {unacknowledged ? 'unacknowledged' : 'acknowledged'}"
  data-testid={testid}
>
  <svg viewBox="0 0 10 10" aria-hidden="true">
    {#if priority === 1}
      <polygon points="5,0.8 9.6,9.2 0.4,9.2" />
    {:else if priority === 2}
      <polygon points="5,0.4 9.6,5 5,9.6 0.4,5" />
    {:else if priority === 3}
      <rect x="1" y="1" width="8" height="8" />
    {:else}
      <circle cx="5" cy="5" r="4.2" />
    {/if}
  </svg>P{priority}
</span>

<style>
  .p1 {
    --tone: var(--p1);
    --on-tone: var(--on-p1);
  }
  .p2 {
    --tone: var(--p2);
    --on-tone: var(--on-p2);
  }
  .p3 {
    --tone: var(--p3);
    --on-tone: var(--on-p3);
  }
  .p4 {
    --tone: var(--p4);
    --on-tone: var(--on-p4);
  }
  .priority {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    min-width: 2.75rem;
    padding: 0 var(--space-2);
    border: 2px solid var(--tone);
    border-radius: var(--radius-sm);
    font-size: var(--text-xs);
    font-weight: 800;
    line-height: 1.3;
  }
  svg {
    width: 0.7rem;
    height: 0.7rem;
    fill: var(--tone);
  }
  .unack {
    background: var(--tone);
    color: var(--on-tone);
  }
  .unack svg {
    fill: var(--on-tone);
  }
</style>
