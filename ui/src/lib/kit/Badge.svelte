<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    tone?: 'neutral' | 'accent' | 'fault' | 'inverted';
    children: Snippet;
  }

  let { tone = 'neutral', children }: Props = $props();
</script>

<span class="badge-kit" data-tone={tone}>{@render children()}</span>

<style>
  .badge-kit {
    display: inline-flex;
    align-items: center;
    height: 1rem;
    padding: 0 var(--space-1);
    border: 1px solid var(--line);
    border-radius: var(--radius-xs);
    color: var(--muted);
    font: var(--weight-bold) var(--text-xs) / 1 var(--font-sans);
    letter-spacing: 0.04em;
    white-space: nowrap;
  }
  [data-tone='accent'] {
    border-color: var(--accent);
    color: var(--accent);
  }
  [data-tone='fault'] {
    border-color: var(--fault);
    color: var(--fault);
  }
  [data-tone='inverted'] {
    border-color: var(--text);
    background: var(--text);
    color: var(--surface);
  }
</style>
