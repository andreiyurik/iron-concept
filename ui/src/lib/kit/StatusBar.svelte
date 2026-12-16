<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    label: string;
    children: Snippet;
  }

  let { label, children }: Props = $props();
</script>

<div class="bar" role="group" aria-label={label}>{@render children()}</div>

<style>
  .bar {
    display: flex;
    align-items: stretch;
    min-height: var(--control-sm);
    border-top: 1px solid var(--line);
    background: var(--surface);
    color: var(--muted);
    font-size: var(--type-body);
  }
</style>
