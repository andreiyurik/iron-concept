<script lang="ts">
  import type { Snippet } from 'svelte';
  import { nextIndex } from './roving';
  import type { Choice } from './types';

  interface Props {
    tabs: Choice[];
    selected: string;
    label: string;
    testid?: string;
    children: Snippet<[string]>;
  }

  let { tabs, selected = $bindable(), label, testid, children }: Props = $props();

  const group = $props.id();
  let buttons: HTMLButtonElement[] = $state([]);

  function onkeydown(event: KeyboardEvent, index: number): void {
    const target = nextIndex(event.key === 'ArrowDown' || event.key === 'ArrowUp' ? '' : event.key, index, tabs.map((t) => !t.disabled));
    if (target === null) return;
    event.preventDefault();
    buttons[target]?.focus();
    selected = tabs[target].id;
  }
</script>

<div class="tablist" role="tablist" aria-label={label}>
  {#each tabs as tab, index (tab.id)}
    <button
      bind:this={buttons[index]}
      class="tab k-focusable"
      type="button"
      role="tab"
      id="{group}-tab-{tab.id}"
      aria-selected={tab.id === selected}
      aria-controls="{group}-panel"
      tabindex={tab.id === selected ? 0 : -1}
      disabled={tab.disabled}
      data-testid={testid ? `${testid}-${tab.id}` : undefined}
      onclick={() => (selected = tab.id)}
      onkeydown={(event) => onkeydown(event, index)}>{tab.label}</button
    >
  {/each}
</div>
<div class="tabpanel" role="tabpanel" id="{group}-panel" aria-labelledby="{group}-tab-{selected}">
  {@render children(selected)}
</div>

<style>
  .tablist {
    display: flex;
    gap: var(--space-1);
    border-bottom: 1px solid var(--line);
  }
  .tab {
    position: relative;
    min-height: var(--control-md);
    padding: 0 var(--space-3);
    border: 0;
    border-radius: var(--radius-xs) var(--radius-xs) 0 0;
    background: transparent;
    color: var(--muted);
    font: var(--weight-semibold) var(--type-body) / 1 var(--font-sans);
    cursor: pointer;
    transition:
      background-color var(--motion),
      color var(--motion);
  }
  .tab:hover:not(:disabled) {
    background: var(--hover);
    color: var(--text);
  }
  .tab[aria-selected='true'] {
    color: var(--text);
  }
  .tab[aria-selected='true']::after {
    content: '';
    position: absolute;
    right: 0;
    bottom: -1px;
    left: 0;
    height: 2px;
    background: var(--accent);
  }
  .tab:disabled {
    color: var(--text-disabled);
    cursor: default;
  }
  .tab:focus-visible {
    outline-offset: -2px;
  }
  .tabpanel {
    padding-top: var(--space-3);
  }
</style>
