<script lang="ts">
  import { nextIndex } from './roving';
  import type { Choice, Size } from './types';

  interface Props {
    value: string;
    options: Choice[];
    label: string;
    testid?: string;
    size?: Size;
    onchange?: (value: string) => void;
  }

  let { value = $bindable(), options, label, testid, size = 'md', onchange }: Props = $props();

  let buttons: HTMLButtonElement[] = $state([]);

  function pick(id: string): void {
    if (id === value) return;
    value = id;
    onchange?.(id);
  }

  function onkeydown(event: KeyboardEvent, index: number): void {
    const target = nextIndex(event.key, index, options.map((o) => !o.disabled));
    if (target === null) return;
    event.preventDefault();
    buttons[target]?.focus();
    pick(options[target].id);
  }
</script>

<span class="segments" role="radiogroup" aria-label={label} data-size={size}>
  {#each options as option, index (option.id)}
    <button
      bind:this={buttons[index]}
      class="segment k-focusable"
      type="button"
      role="radio"
      aria-checked={option.id === value}
      tabindex={option.id === value ? 0 : -1}
      disabled={option.disabled}
      data-testid={testid ? `${testid}-${option.id}` : undefined}
      onclick={() => pick(option.id)}
      onkeydown={(event) => onkeydown(event, index)}>{option.label}</button
    >
  {/each}
</span>

<style>
  .segments {
    display: inline-flex;
    height: var(--control-md);
    border: 1px solid var(--border-control);
    border-radius: var(--radius-md);
    background: var(--field);
  }
  .segments[data-size='sm'] {
    height: var(--control-sm);
  }
  .segments[data-size='lg'] {
    height: var(--control-lg);
  }
  .segment {
    min-height: 0;
    padding: 0 var(--space-3);
    border: 0;
    border-radius: calc(var(--radius-md) - 1px);
    background: transparent;
    color: var(--text);
    font: var(--weight-semibold) var(--type-body) / 1 var(--font-sans);
    cursor: pointer;
    transition:
      background-color var(--motion),
      color var(--motion);
  }
  .segment + .segment {
    margin-left: 1px;
  }
  .segment:hover:not(:disabled):not([aria-checked='true']) {
    background: var(--hover);
  }
  .segment[aria-checked='true'] {
    background: var(--accent-fill);
    color: var(--on-accent);
  }
  .segment:disabled {
    color: var(--text-disabled);
    cursor: default;
  }
  .segment:focus-visible {
    outline-offset: -2px;
  }
</style>
