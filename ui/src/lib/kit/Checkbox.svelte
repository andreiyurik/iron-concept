<script lang="ts">
  import Icon from './Icon.svelte';

  interface Props {
    checked: boolean;
    label: string;
    id?: string;
    indeterminate?: boolean;
    disabled?: boolean;
    hideLabel?: boolean;
    testid?: string;
    onchange?: (checked: boolean) => void;
  }

  let { checked = $bindable(), label, id, indeterminate = false, disabled = false, hideLabel = false, testid, onchange }: Props = $props();
</script>

<label class="check" class:disabled>
  <span class="box">
    <input class="k-focusable" type="checkbox" {id} data-testid={testid} {disabled} {indeterminate} bind:checked onchange={() => onchange?.(checked)} />
    <span class="mark">{#if indeterminate}<Icon name="minus" size="sm" />{:else}<Icon name="check" size="sm" />{/if}</span>
  </span>
  <span class:visually-hidden={hideLabel}>{label}</span>
</label>

<style>
  .check {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--control-sm);
    font-size: var(--type-body);
    cursor: pointer;
  }
  .check.disabled {
    color: var(--text-disabled);
    cursor: default;
  }
  .box {
    position: relative;
    display: inline-grid;
    width: 1rem;
    height: 1rem;
  }
  input {
    appearance: none;
    grid-area: 1 / 1;
    width: 1rem;
    height: 1rem;
    min-height: 0;
    margin: 0;
    padding: 0;
    border: 1px solid var(--border-control);
    border-radius: var(--radius-xs);
    background: var(--field);
    cursor: inherit;
    transition:
      background-color var(--motion),
      border-color var(--motion);
  }
  input:hover:not(:disabled) {
    border-color: var(--text);
  }
  input:checked,
  input:indeterminate {
    border-color: var(--accent-fill);
    background: var(--accent-fill);
  }
  input:checked:hover:not(:disabled),
  input:indeterminate:hover:not(:disabled) {
    border-color: var(--accent-fill-hover);
    background: var(--accent-fill-hover);
  }
  input:disabled {
    border-color: var(--disabled-fill);
    background: transparent;
  }
  input:checked:disabled,
  input:indeterminate:disabled {
    background: var(--disabled-fill);
  }
  .mark {
    grid-area: 1 / 1;
    display: none;
    place-items: center;
    color: var(--on-accent);
    pointer-events: none;
  }
  input:checked + .mark,
  input:indeterminate + .mark {
    display: grid;
  }
  input:disabled + .mark {
    color: var(--text-disabled);
  }
</style>
