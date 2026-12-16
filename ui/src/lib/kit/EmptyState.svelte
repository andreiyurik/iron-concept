<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';
  import type { IconName } from './icons';

  interface Props {
    title: string;
    icon?: IconName;
    action?: Snippet;
    children?: Snippet;
  }

  let { title, icon, action, children }: Props = $props();
</script>

<div class="empty">
  {#if icon}<span class="glyph"><Icon name={icon} size="lg" /></span>{/if}
  <h3>{title}</h3>
  {#if children}<p>{@render children()}</p>{/if}
  {#if action}<div class="action">{@render action()}</div>{/if}
</div>

<style>
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-5) var(--space-4);
    color: var(--muted);
    text-align: center;
  }
  .glyph {
    color: var(--muted);
  }
  h3 {
    color: var(--text);
    font: var(--weight-semibold) var(--type-lead) / 1.2 var(--font-sans);
  }
  p {
    max-width: 28rem;
    font-size: var(--type-body);
  }
  .action {
    margin-top: var(--space-2);
  }
</style>
