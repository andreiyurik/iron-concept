<script lang="ts">
  import Icon from './Icon.svelte';
  import type { Choice, Size } from './types';

  interface Props {
    value: string;
    options: Choice[];
    label: string;
    id?: string;
    testid?: string;
    size?: Size;
    disabled?: boolean;
    onchange?: (value: string) => void;
  }

  let { value = $bindable(), options, label, id, testid, size = 'md', disabled = false, onchange }: Props = $props();
</script>

<span class="k-field" data-size={size} aria-disabled={disabled}>
  <select class="k-input" {id} data-testid={testid} aria-label={id ? undefined : label} {disabled} bind:value onchange={() => onchange?.(value)}>
    {#each options as option (option.id)}
      <option value={option.id} disabled={option.disabled}>{option.label}</option>
    {/each}
  </select>
  <span class="chevron"><Icon name="chevron-down" size="sm" /></span>
</span>

<style>
  .k-field {
    position: relative;
  }
  select {
    appearance: none;
    padding-right: 1.5rem;
    cursor: pointer;
  }
  select:disabled {
    cursor: default;
  }
  option {
    background: var(--surface-raised);
    color: var(--text);
  }
  .chevron {
    position: absolute;
    top: 0;
    right: var(--space-1);
    bottom: 0;
    display: grid;
    place-items: center;
    pointer-events: none;
  }
</style>
