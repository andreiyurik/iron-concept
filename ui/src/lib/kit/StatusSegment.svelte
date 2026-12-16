<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { IconName } from './icons';
  import Icon from './Icon.svelte';

  interface Props {
    label: string;
    icon?: IconName;
    grow?: boolean;
    onclick?: () => void;
    children: Snippet;
  }

  let { label, icon, grow = false, onclick, children }: Props = $props();
</script>

{#if onclick}
  <button class="segment k-focusable" class:grow type="button" title={label} {onclick}>
    {#if icon}<Icon name={icon} size="sm" />{/if}
    {@render children()}
  </button>
{:else}
  <span class="segment" class:grow title={label}>
    {#if icon}<Icon name={icon} size="sm" />{/if}
    {@render children()}
  </span>
{/if}

<style>
  .segment {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    min-height: 0;
    padding: 0 var(--space-3);
    border: 0;
    border-right: 1px solid var(--line);
    border-radius: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    white-space: nowrap;
  }
  button.segment {
    cursor: pointer;
  }
  button.segment:hover {
    background: var(--hover);
    color: var(--text);
  }
  button.segment:focus-visible {
    outline-offset: -2px;
  }
  .grow {
    flex: 1;
  }
</style>
