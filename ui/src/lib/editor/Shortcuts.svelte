<script lang="ts">
  import { tick } from 'svelte';
  import IconButton from '../kit/IconButton.svelte';
  import { SHORTCUT_GROUPS } from './shortcuts';

  let { open = $bindable() }: { open: boolean } = $props();

  let popup: HTMLElement | undefined = $state();
  let opener: Element | null = null;

  $effect(() => {
    if (open) void show();
    else if (popup?.matches(':popover-open')) popup.hidePopover();
  });

  async function show(): Promise<void> {
    opener = document.activeElement;
    await tick();
    if (!popup || popup.matches(':popover-open')) return;
    popup.showPopover();
    popup.focus();
  }

  function close(): void {
    if (!open) return;
    open = false;
    if (opener instanceof HTMLElement) opener.focus();
  }

  function onkeydown(event: KeyboardEvent): void {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close();
    }
  }

  function onwindowpointer(event: PointerEvent): void {
    const target = event.target as Element;
    if (open && !popup?.contains(target) && !target.closest('[data-testid="help"]')) close();
  }
</script>

<svelte:window onpointerdown={onwindowpointer} />

<div class="k-popup shortcuts" popover="manual" role="dialog" aria-label="Keyboard shortcuts" tabindex="-1" bind:this={popup} {onkeydown} data-testid="shortcuts">
  <header>
    <h2>Keyboard shortcuts</h2>
    <IconButton icon="close" size="sm" label="Close" shortcut="Esc" onclick={close} />
  </header>
  <div class="columns">
    {#each SHORTCUT_GROUPS as group (group.title)}
      <section aria-label={group.title}>
        <h3>{group.title}</h3>
        <dl>
          {#each group.shortcuts as shortcut (shortcut.action)}
            <dt>{shortcut.action}</dt>
            <dd><kbd>{shortcut.keys}</kbd></dd>
          {/each}
        </dl>
      </section>
    {/each}
  </div>
  <footer>
    <span class="mark bound"></span> bound
    <span class="mark unbound"></span> unbound, outlined by Show binding marks
    <span class="mark refused" data-diagnostic></span> refused
  </footer>
</div>

<style>
  .shortcuts:not(:popover-open) {
    display: none;
  }
  .shortcuts {
    top: 3.75rem;
    right: var(--space-4);
    left: auto;
    width: min(46rem, calc(100vw - 2rem));
    max-height: calc(100vh - 5rem);
    padding: var(--space-3) var(--space-4) var(--space-4);
    overflow-y: auto;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: var(--space-2);
  }
  h2 {
    font-size: var(--type-lead);
    font-weight: var(--weight-semibold);
  }
  .columns {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--space-4) var(--space-5);
  }
  h3 {
    margin-bottom: var(--space-1);
    padding-bottom: var(--space-1);
    border-bottom: 1px solid var(--line);
    color: var(--muted);
    font: var(--weight-semibold) var(--text-xs) / 1.2 var(--font-sans);
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }
  dl {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: var(--space-1) var(--space-3);
    margin: 0;
  }
  dt {
    min-width: 0;
  }
  dd {
    margin: 0;
    text-align: right;
  }
  kbd {
    padding: 0 var(--space-1);
    border: 1px solid var(--line);
    border-radius: var(--radius-xs);
    color: var(--muted);
    font: var(--weight-regular) var(--text-xs) / 1.4 var(--font-sans);
    white-space: nowrap;
  }
  footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    margin-top: var(--space-3);
    padding-top: var(--space-2);
    border-top: 1px solid var(--line);
    color: var(--muted);
  }
  .mark {
    display: inline-block;
    width: 0.5625rem;
    height: 0.5625rem;
  }
  .bound {
    border: 1px solid var(--muted);
    background: linear-gradient(var(--muted), var(--muted)) center / 3px 3px no-repeat;
  }
  .unbound {
    border: 1px dotted var(--muted);
  }
  .refused {
    border: 1px dashed var(--fault);
  }
</style>
