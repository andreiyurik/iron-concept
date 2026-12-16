<script lang="ts">
  import Icon from './Icon.svelte';
  import { clamp, decimals, parseNumber } from './number';
  import type { Size } from './types';

  interface Props {
    value: number | null;
    label: string;
    id?: string;
    size?: Size;
    step?: number;
    min?: number;
    max?: number;
    unit?: string;
    placeholder?: string;
    testid?: string;
    problemTestid?: string;
    parse?: (text: string) => number | string;
    disabled?: boolean;
    onchange?: (value: number) => void;
  }

  let { value = $bindable(), label, id, size = 'md', step = 1, min, max, unit, placeholder, testid, problemTestid, parse, disabled = false, onchange }: Props = $props();

  let text = $state(value === null ? '' : String(value));
  let problem = $state<string | null>(null);
  const messageId = $props.id();

  $effect(() => {
    text = value === null ? '' : String(value);
    problem = null;
  });

  function commit(next: number): void {
    value = next;
    text = String(next);
    problem = null;
    onchange?.(next);
  }

  function enter(): void {
    if (text.trim() === '' && value === null) return;
    const parsed = parse ? parse(text) : parseNumber(text);
    if (typeof parsed === 'string') {
      problem = parsed;
      return;
    }
    if (parsed === null) {
      problem = 'Enter a number';
      return;
    }
    if ((min !== undefined && parsed < min) || (max !== undefined && parsed > max)) {
      problem = `Allowed ${min ?? '-∞'} to ${max ?? '∞'}`;
      return;
    }
    if (parsed === value) {
      text = String(parsed);
      return;
    }
    commit(parsed);
  }

  function nudge(direction: 1 | -1, factor = 1): void {
    if (disabled) return;
    const base = parseNumber(text) ?? value ?? 0;
    const places = Math.max(decimals(step), decimals(base));
    commit(clamp(Number((base + direction * step * factor).toFixed(places)), min, max));
  }

  function onkeydown(event: KeyboardEvent): void {
    if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
      event.preventDefault();
      nudge(event.key === 'ArrowUp' ? 1 : -1, event.shiftKey ? 10 : 1);
    } else if (event.key === 'Enter') {
      enter();
    } else if (event.key === 'Escape') {
      text = value === null ? '' : String(value);
      problem = null;
    }
  }
</script>

<span class="k-field" data-size={size} aria-disabled={disabled} aria-invalid={problem ? true : undefined}>
  <input
    class="k-input"
    type="text"
    inputmode="decimal"
    {id}
    aria-label={id ? undefined : label}
    aria-invalid={problem ? true : undefined}
    aria-describedby={problem ? messageId : undefined}
    {placeholder}
    data-testid={testid}
    {disabled}
    bind:value={text}
    {onkeydown}
    onblur={enter}
  />
  {#if unit}<span class="unit">{unit}</span>{/if}
  <span class="steppers">
    <button type="button" tabindex="-1" aria-label="Increase {label}" {disabled} onclick={() => nudge(1)}><Icon name="chevron-up" size="sm" /></button>
    <button type="button" tabindex="-1" aria-label="Decrease {label}" {disabled} onclick={() => nudge(-1)}><Icon name="chevron-down" size="sm" /></button>
  </span>
</span>
{#if problem}<span class="message" id={messageId} role="alert" data-testid={problemTestid}>{problem}</span>{/if}

<style>
  .unit {
    align-self: center;
    padding-right: var(--space-2);
    color: var(--muted);
  }
  .steppers {
    display: flex;
    flex-direction: column;
    width: 1.25rem;
    border-left: 1px solid var(--line);
  }
  .steppers button {
    display: grid;
    flex: 1;
    place-items: center;
    min-height: 0;
    padding: 0;
    border: 0;
    border-radius: 0;
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }
  .steppers button:hover:not(:disabled) {
    background: var(--hover);
  }
  .steppers button:active:not(:disabled) {
    background: var(--pressed);
  }
  .steppers button:disabled {
    color: var(--text-disabled);
    cursor: default;
  }
  .steppers :global(.icon) {
    width: 0.625rem;
    height: 0.625rem;
  }
  .message {
    display: block;
    flex-basis: 100%;
    color: var(--fault);
    font-size: var(--text-xs);
  }
</style>
