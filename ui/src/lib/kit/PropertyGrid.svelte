<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    label: string;
    children: Snippet;
  }

  let { label, children }: Props = $props();
</script>

<div class="grid" role="group" aria-label={label}>{@render children()}</div>

<style>
  .grid {
    display: grid;
    grid-template-columns: minmax(5rem, 40%) minmax(0, 1fr);
    column-gap: var(--space-3);
    font-size: var(--type-body);
  }
</style>
