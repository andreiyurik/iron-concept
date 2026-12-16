<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';

  interface Props {
    title: string;
    open?: boolean;
    children: Snippet;
  }

  let { title, open = $bindable(true), children }: Props = $props();

  const bodyId = $props.id();
</script>

<section class="group">
  <button class="heading k-focusable" type="button" aria-expanded={open} aria-controls={bodyId} onclick={() => (open = !open)}>
    <Icon name={open ? 'chevron-down' : 'chevron-right'} size="sm" />
    {title}
  </button>
  {#if open}
    <div class="rows" id={bodyId}>{@render children()}</div>
  {/if}
</section>

<style>
  .group {
    display: grid;
    grid-column: 1 / -1;
    grid-template-columns: subgrid;
    border-top: 1px solid var(--line);
  }
  .group:first-child {
    border-top: 0;
  }
  .heading {
    display: flex;
    grid-column: 1 / -1;
    align-items: center;
    gap: var(--space-1);
    min-height: var(--control-sm);
    margin-top: var(--space-1);
    padding: 0 var(--space-1);
    border: 0;
    border-radius: var(--radius-xs);
    background: transparent;
    color: var(--muted);
    font: var(--weight-semibold) var(--text-xs) / 1 var(--font-sans);
    letter-spacing: 0.04em;
    text-align: left;
    text-transform: uppercase;
    cursor: pointer;
  }
  .heading:hover {
    background: var(--hover);
    color: var(--text);
  }
  .rows {
    display: grid;
    grid-column: 1 / -1;
    grid-template-columns: subgrid;
    padding-bottom: var(--space-2);
  }
</style>
