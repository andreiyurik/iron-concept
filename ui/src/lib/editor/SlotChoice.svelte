<script lang="ts">
  import { tick } from 'svelte';
  import { recognise } from './recognition';
  import { nodeAt } from './model';
  import type { Operations } from './operations.svelte';
  import type { EditorStore } from './store.svelte';

  let { store, ops }: { store: EditorStore; ops: Operations } = $props();

  let choice = $derived(store.slotChoice);
  let instance = $derived(choice && store.root ? recognise(nodeAt(store.root, choice.path) ?? store.root) : null);
  let menu = $state<HTMLDivElement>();

  $effect(() => {
    if (choice) void tick().then(() => menu?.querySelector<HTMLElement>('button')?.focus());
  });

  function close(): void {
    store.slotChoice = null;
  }

  function pick(name: string): void {
    if (!choice) return;
    const { path, tag } = choice;
    close();
    void ops.slots.bind(path, name, tag);
  }

  function keys(e: KeyboardEvent): void {
    const buttons = [...(menu?.querySelectorAll<HTMLButtonElement>('button') ?? [])];
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      buttons[(at + (e.key === 'ArrowDown' ? 1 : -1) + buttons.length) % buttons.length]?.focus();
    }
  }
</script>

{#if choice && instance}
  <div class="menu" role="menu" aria-label="Bind {choice.tag} to" tabindex="-1" bind:this={menu} style="left: {choice.at.x}px; top: {choice.at.y}px" onkeydown={keys} data-testid="slot-choice">
    <p class="title">Bind <code>{choice.tag}</code> to</p>
    {#each instance.slots.filter((s) => choice.slots.includes(s.slot.name)) as state (state.slot.name)}
      <button type="button" role="menuitem" class="item" onclick={() => pick(state.slot.name)} data-testid="slot-choice-{state.slot.name}">{state.slot.label}</button>
    {/each}
  </div>
  <button type="button" class="scrim" aria-label="Cancel" tabindex="-1" onclick={close}></button>
{/if}

<style>
  .menu {
    position: fixed;
    z-index: 30;
    display: flex;
    flex-direction: column;
    min-width: 11rem;
    padding: var(--space-1);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-raised);
    box-shadow: 0 4px 16px color-mix(in srgb, var(--text) 18%, transparent);
  }
  .title {
    padding: var(--space-1) var(--space-2);
    color: var(--muted);
    font-size: var(--text-xs);
  }
  .item {
    min-height: var(--control-md);
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-xs);
    background: none;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .item:hover,
  .item:focus-visible {
    background: var(--hover);
  }
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 29;
    border: 0;
    background: transparent;
    cursor: default;
  }
</style>
