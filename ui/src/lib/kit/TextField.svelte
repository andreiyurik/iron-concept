<script lang="ts">
  import type { Size } from './types';

  interface Props {
    value: string;
    label: string;
    id?: string;
    size?: Size;
    placeholder?: string;
    disabled?: boolean;
    invalid?: boolean;
    mono?: boolean;
    onchange?: (value: string) => void;
  }

  let { value = $bindable(), label, id, size = 'md', placeholder, disabled = false, invalid = false, mono = false, onchange }: Props = $props();
</script>

<span class="k-field" class:mono data-size={size} aria-disabled={disabled} aria-invalid={invalid || undefined}>
  <input class="k-input" type="text" {id} aria-label={id ? undefined : label} aria-invalid={invalid || undefined} {placeholder} {disabled} bind:value onchange={() => onchange?.(value)} />
</span>

<style>
  .mono {
    font-family: var(--font-mono);
  }
</style>
