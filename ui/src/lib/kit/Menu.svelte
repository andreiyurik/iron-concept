<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import type { IconName } from './icons';
  import { nextIndex } from './roving';
  import type { MenuEntry, MenuItem, Size, Variant } from './types';

  interface Props {
    label: string;
    items: MenuEntry[];
    variant?: Variant;
    icon?: IconName;
    testid?: string;
    size?: Size;
    disabled?: boolean;
    onselect: (id: string) => void;
  }

  let { label, items, variant = 'secondary', size = 'md', icon, testid, disabled = false, onselect }: Props = $props();

  let open = $state(false);
  let trigger: HTMLButtonElement | undefined = $state();
  let popup: HTMLElement | undefined = $state();
  let rows: HTMLElement[] = $state([]);
  const menuId = $props.id();

  let enabled = $derived(items.map((entry) => entry !== 'separator' && !entry.disabled));

  function place(): void {
    if (!trigger || !popup) return;
    const anchor = trigger.getBoundingClientRect();
    const box = popup.getBoundingClientRect();
    popup.style.left = `${Math.min(anchor.left, innerWidth - box.width - 4)}px`;
    const below = anchor.bottom + 2;
    popup.style.top = `${below + box.height > innerHeight ? Math.max(4, anchor.top - box.height - 2) : below}px`;
  }

  async function show(index: 'first' | 'last' = 'first'): Promise<void> {
    if (disabled) return;
    open = true;
    await tick();
    popup?.showPopover();
    place();
    rows[index === 'first' ? enabled.findIndex(Boolean) : enabled.lastIndexOf(true)]?.focus();
  }

  function close(restore: boolean): void {
    if (!open) return;
    open = false;
    if (popup?.matches(':popover-open')) popup.hidePopover();
    if (restore) trigger?.focus();
  }

  function choose(item: MenuItem): void {
    if (item.disabled) return;
    close(true);
    onselect(item.id);
  }

  function onmenukey(event: KeyboardEvent, index: number): void {
    if (event.key === 'Escape') {
      event.preventDefault();
      close(true);
    } else if (event.key === 'Tab') {
      close(false);
    } else {
      const target = nextIndex(event.key === 'ArrowLeft' || event.key === 'ArrowRight' ? '' : event.key, index, enabled);
      if (target === null) return;
      event.preventDefault();
      rows[target]?.focus();
    }
  }

  function ontriggerkey(event: KeyboardEvent): void {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      void show(event.key === 'ArrowDown' ? 'first' : 'last');
    }
  }

  function onwindowpointer(event: PointerEvent): void {
    const target = event.target as Node;
    if (open && !popup?.contains(target) && !trigger?.contains(target)) close(false);
  }
</script>

<svelte:window onpointerdown={onwindowpointer} onresize={() => close(false)} />

<button
  bind:this={trigger}
  class="k-btn"
  type="button"
  data-variant={variant}
  data-size={size}
  {disabled}
  data-testid={testid}
  aria-haspopup="menu"
  aria-expanded={open}
  aria-controls={open ? menuId : undefined}
  onclick={() => (open ? close(false) : void show())}
  onkeydown={ontriggerkey}
>
  {#if icon}<Icon name={icon} size="sm" />{/if}
  {label}
  <Icon name="chevron-down" size="sm" />
</button>

{#if open}
  <div class="k-popup menu" popover="manual" role="menu" id={menuId} aria-label={label} bind:this={popup}>
    {#each items as entry, index (entry === 'separator' ? `separator-${index}` : entry.id)}
      {#if entry === 'separator'}
        <div class="separator" role="separator"></div>
      {:else}
        <button
          bind:this={rows[index]}
          class="item k-focusable"
          type="button"
          role={entry.checked === undefined ? 'menuitem' : 'menuitemcheckbox'}
          aria-checked={entry.checked}
          aria-disabled={entry.disabled || entry.unavailable || undefined}
          title={entry.reason}
          tabindex="-1"
          onclick={() => choose(entry)}
          onkeydown={(event) => onmenukey(event, index)}
        >
          <span class="tick">{#if entry.checked}<Icon name="check" size="sm" />{:else if entry.icon}<Icon name={entry.icon} size="sm" />{/if}</span>
          <span class="name">{entry.label}</span>
          {#if entry.shortcut}<kbd>{entry.shortcut}</kbd>{/if}
        </button>
      {/if}
    {/each}
  </div>
{/if}

<style>
  .menu:not(:popover-open) {
    display: none;
  }
  .menu {
    display: flex;
    flex-direction: column;
    min-width: 12rem;
  }
  .item {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--control-md);
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-xs);
    background: transparent;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .item:hover:not([aria-disabled='true']),
  .item:focus-visible {
    background: var(--hover);
  }
  .item:active:not([aria-disabled='true']) {
    background: var(--pressed);
  }
  .item[aria-disabled='true'] {
    color: var(--text-disabled);
    cursor: default;
  }
  .item:focus-visible {
    outline-offset: -2px;
  }
  .tick {
    display: grid;
    width: var(--icon-sm);
    color: var(--text);
  }
  .item[role='menuitemcheckbox'] .tick {
    color: var(--accent-text);
  }
  .name {
    flex: 1;
  }
  kbd {
    color: var(--muted);
    font: var(--weight-regular) var(--text-xs) / 1 var(--font-sans);
  }
  .item[aria-disabled='true'] kbd {
    color: inherit;
  }
  .separator {
    height: 1px;
    margin: var(--space-1) 0;
    background: var(--line);
  }
</style>
