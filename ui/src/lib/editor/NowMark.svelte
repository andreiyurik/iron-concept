<script lang="ts">
  let { on, label = 'now' }: { on: boolean; label?: string } = $props();
</script>

<span class="now" class:on aria-hidden={!on} title={on ? 'The live simulated value selects this row' : undefined} data-testid={on ? 'now-mark' : undefined}
  >{#if on}{label}<span class="visually-hidden">: the live value selects this row</span>{/if}</span
>

<style>
  .now {
    display: inline-block;
    min-width: 2rem;
    padding: 0 var(--space-1);
    border: 1px solid transparent;
    border-radius: var(--radius-xs);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    text-align: center;
  }
  .on {
    border-color: var(--text);
  }
</style>
