<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    tone?: 'neutral' | 'accent' | 'fault' | 'inverted';
    solid?: boolean;
    dashed?: boolean;
    testid?: string;
    title?: string;
    children: Snippet;
  }

  let { tone = 'neutral', solid = false, dashed = false, testid, title, children }: Props = $props();
</script>

<span class="badge-kit" class:solid class:dashed data-tone={tone} data-testid={testid} {title}>{@render children()}</span>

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
    color: var(--accent-text);
  }
  [data-tone='fault'] {
    border-color: var(--fault);
    color: var(--fault);
  }
  [data-tone='fault'].solid {
    background: var(--fault);
    color: var(--surface);
  }
  .dashed {
    border-style: dashed;
  }
  [data-tone='inverted'] {
    border-color: var(--text);
    background: var(--text);
    color: var(--surface);
  }
</style>
