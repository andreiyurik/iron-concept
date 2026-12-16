<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    label: string;
    shortcut?: string;
    id: string;
    wide?: boolean;
    shrink?: boolean;
    children: Snippet;
  }

  let { label, shortcut, id, wide = false, shrink = false, children }: Props = $props();

  let host: HTMLElement | undefined = $state();
  let tip: HTMLElement | undefined = $state();
  let shown = $state(false);

  function place(): void {
    if (!host || !tip) return;
    const anchor = host.getBoundingClientRect();
    const box = tip.getBoundingClientRect();
    const left = Math.min(Math.max(4, anchor.left + (anchor.width - box.width) / 2), innerWidth - box.width - 4);
    const below = anchor.bottom + 6;
    const top = below + box.height > innerHeight ? anchor.top - box.height - 6 : below;
    tip.style.left = `${left}px`;
    tip.style.top = `${top}px`;
  }

  $effect(() => {
    if (!tip) return;
    if (shown) {
      tip.showPopover();
      place();
    } else if (tip.matches(':popover-open')) {
      tip.hidePopover();
    }
  });

  function onkeydown(event: KeyboardEvent): void {
    if (event.key === 'Escape') shown = false;
  }
</script>

<span
  class="host"
  class:shrink
  bind:this={host}
  role="presentation"
  onmouseenter={() => (shown = true)}
  onmouseleave={() => (shown = false)}
  onfocusin={() => (shown = true)}
  onfocusout={() => (shown = false)}
  {onkeydown}
>
  {@render children()}
  <span class="k-popup tip" class:wide popover="manual" role="tooltip" {id} bind:this={tip}>
    {label}
    {#if shortcut}<kbd>{shortcut}</kbd>{/if}
  </span>
</span>

<style>
  .host {
    display: inline-flex;
  }
  .shrink {
    display: flex;
    min-width: 0;
    max-width: 100%;
  }
  .tip {
    display: none;
    padding: var(--space-1) var(--space-2);
    background: var(--text);
    border-color: var(--text);
    color: var(--surface);
    pointer-events: none;
    white-space: nowrap;
  }
  .tip:popover-open {
    display: inline-flex;
    gap: var(--space-2);
    align-items: center;
  }
  .wide {
    max-width: 18rem;
    white-space: normal;
  }
  kbd {
    padding: 0 var(--space-1);
    border: 1px solid color-mix(in srgb, var(--surface) 50%, transparent);
    border-radius: var(--radius-xs);
    font: var(--weight-regular) var(--text-xs) / 1.2 var(--font-sans);
  }
</style>
