<script lang="ts">
  interface Props {
    checked: boolean;
    label: string;
    id?: string;
    disabled?: boolean;
    hideLabel?: boolean;
    onchange?: (checked: boolean) => void;
  }

  let { checked = $bindable(), label, id, disabled = false, hideLabel = false, onchange }: Props = $props();
</script>

<label class="toggle" class:disabled>
  <input class="k-focusable" type="checkbox" role="switch" {id} {disabled} bind:checked onchange={() => onchange?.(checked)} />
  <span class:visually-hidden={hideLabel}>{label}</span>
</label>

<style>
  .toggle {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--control-sm);
    font-size: var(--type-body);
    cursor: pointer;
  }
  .toggle.disabled {
    color: var(--text-disabled);
    cursor: default;
  }
  input {
    appearance: none;
    position: relative;
    flex: none;
    width: 2rem;
    height: 1rem;
    min-height: 0;
    margin: 0;
    padding: 0;
    border: 1px solid var(--border-control);
    border-radius: 0.5rem;
    background: var(--field);
    cursor: inherit;
    transition:
      background-color var(--motion),
      border-color var(--motion);
  }
  input::after {
    content: '';
    position: absolute;
    top: 50%;
    left: 0.1875rem;
    width: 0.5625rem;
    height: 0.5625rem;
    border-radius: 50%;
    background: var(--border-control);
    transform: translateY(-50%);
    transition:
      transform var(--motion),
      background-color var(--motion);
  }
  input:hover:not(:disabled) {
    border-color: var(--text);
  }
  input:checked {
    border-color: var(--accent-fill);
    background: var(--accent-fill);
  }
  input:checked::after {
    background: var(--on-accent);
    transform: translate(1rem, -50%);
  }
  input:checked:hover:not(:disabled) {
    border-color: var(--accent-fill-hover);
    background: var(--accent-fill-hover);
  }
  input:disabled {
    border-color: var(--disabled-fill);
    background: transparent;
  }
  input:disabled::after {
    background: var(--text-disabled);
  }
  input:checked:disabled {
    background: var(--disabled-fill);
  }
</style>
