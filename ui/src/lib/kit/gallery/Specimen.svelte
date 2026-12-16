<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    title: string;
    note?: string;
    children: Snippet;
  }

  let { title, note, children }: Props = $props();
</script>

<section class="specimen" data-testid="specimen">
  <h2>{title}{#if note}<span>{note}</span>{/if}</h2>
  <div class="levels">
    <div class="level one">{@render children()}</div>
    <div class="level two">{@render children()}</div>
  </div>
</section>

<style>
  .specimen {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  h2 {
    display: flex;
    gap: var(--space-3);
    align-items: baseline;
    color: var(--text);
    font: var(--weight-bold) var(--type-lead) / 1.2 var(--font-sans);
  }
  h2 span {
    color: var(--muted);
    font: var(--weight-regular) var(--type-body) / 1.2 var(--font-sans);
  }
  .levels {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-3);
  }
  .level {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
  }
  .one {
    background: var(--surface);
  }
  .two {
    background: var(--surface-2);
  }
</style>
