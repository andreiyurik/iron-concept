<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';
  import type { IconName } from './icons';

  interface Props {
    label: string;
    depth?: number;
    expanded?: boolean;
    selected?: boolean;
    icon?: IconName;
    trailing?: Snippet;
    onselect?: () => void;
    ontoggle?: () => void;
  }

  let { label, depth = 0, expanded, selected = false, icon, trailing, onselect, ontoggle }: Props = $props();

  function onkeydown(event: KeyboardEvent): void {
    const row = event.currentTarget as HTMLElement;
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      const rows = [...(row.closest('[role="tree"]')?.querySelectorAll<HTMLElement>('[role="treeitem"]') ?? [])];
      const target = rows[rows.indexOf(row) + (event.key === 'ArrowDown' ? 1 : -1)];
      if (!target) return;
      event.preventDefault();
      target.focus();
    } else if (event.key === 'ArrowRight' && expanded === false) {
      event.preventDefault();
      ontoggle?.();
    } else if (event.key === 'ArrowLeft' && expanded === true) {
      event.preventDefault();
      ontoggle?.();
    } else if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      onselect?.();
    }
  }
</script>

<div
  class="row k-focusable"
  role="treeitem"
  aria-level={depth + 1}
  aria-selected={selected}
  aria-expanded={expanded}
  tabindex={selected ? 0 : -1}
  style:padding-left="calc(var(--space-1) + {depth} * var(--space-4))"
  onclick={() => onselect?.()}
  {onkeydown}
>
  <span class="twist">
    {#if expanded !== undefined}
      <button type="button" tabindex="-1" aria-label={expanded ? 'Collapse' : 'Expand'} onclick={(event) => { event.stopPropagation(); ontoggle?.(); }}>
        <Icon name={expanded ? 'chevron-down' : 'chevron-right'} size="sm" />
      </button>
    {/if}
  </span>
  {#if icon}<Icon name={icon} size="sm" />{/if}
  <span class="label">{label}</span>
  {#if trailing}<span class="trailing">{@render trailing()}</span>{/if}
</div>

<style>
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    min-height: var(--control-sm);
    padding-right: var(--space-2);
    border-radius: var(--radius-xs);
    color: var(--text);
    font-size: var(--type-body);
    cursor: pointer;
  }
  .row:hover {
    background: var(--hover);
  }
  .row[aria-selected='true'] {
    background: var(--accent-wash);
    box-shadow: inset 2px 0 0 var(--accent);
  }
  .row:focus-visible {
    outline-offset: -2px;
  }
  .twist {
    display: grid;
    flex: none;
    width: var(--icon-sm);
  }
  .twist button {
    display: grid;
    place-items: center;
    min-height: 0;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .label {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .trailing {
    color: var(--muted);
  }
</style>
