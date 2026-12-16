<script lang="ts">
  import type { Snippet } from 'svelte';
  import IconButton from './IconButton.svelte';
  import Icon from './Icon.svelte';
  import type { IconName } from './icons';
  import type { NoticeKind } from './types';

  interface Props {
    kind?: NoticeKind;
    title?: string;
    onclose?: () => void;
    children: Snippet;
  }

  let { kind = 'info', title, onclose, children }: Props = $props();

  const ICON: Record<NoticeKind, IconName> = {
    info: 'info-filled',
    success: 'success-filled',
    warning: 'warning-filled',
    error: 'error-filled',
  };
</script>

<div class="notice" data-kind={kind} role={kind === 'error' || kind === 'warning' ? 'alert' : 'status'}>
  <span class="glyph"><Icon name={ICON[kind]} /></span>
  <div class="text">
    {#if title}<strong>{title}</strong>{/if}
    <span>{@render children()}</span>
  </div>
  {#if onclose}<IconButton icon="close" label="Dismiss" size="sm" onclick={onclose} />{/if}
</div>

<style>
  .notice {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-3);
    border: 1px solid var(--line);
    border-left: 4px solid var(--muted);
    border-radius: var(--radius-md);
    background: var(--surface-raised);
    color: var(--text);
    font-size: var(--type-body);
    line-height: 1.33;
  }
  .notice[data-kind='warning'],
  .notice[data-kind='error'] {
    border-left-color: var(--fault);
  }
  .glyph {
    display: grid;
    min-height: 1.5rem;
    place-items: center;
    color: var(--muted);
  }
  [data-kind='warning'] .glyph,
  [data-kind='error'] .glyph {
    color: var(--fault);
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-0);
    min-width: 0;
    padding-top: var(--space-1);
  }
  strong {
    font-weight: var(--weight-semibold);
  }
</style>
