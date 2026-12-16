<script lang="ts">
  import NumberField from '../NumberField.svelte';
  import Select from '../Select.svelte';
  import TextField from '../TextField.svelte';
  import { forced } from './forced';
  import type { Size } from '../types';

  const sizes: Size[] = ['sm', 'md', 'lg'];
  const choices = [
    { id: 'a', label: 'Pump 1' },
    { id: 'b', label: 'Pump 2' },
    { id: 'c', label: 'Pump 3', disabled: true },
  ];
  let text = $state('pump_1.speed');
  let empty = $state('');
  let number = $state<number | null>(42.5);
  let choice = $state('a');
</script>

<div class="group">
  {#each sizes as size (size)}
    <TextField bind:value={text} label="Tag {size}" {size} />
  {/each}
</div>
<div class="group">
  <TextField bind:value={empty} label="Empty" placeholder="Placeholder" />
  <span use:forced={'hover'}><TextField bind:value={text} label="Hover" /></span>
  <span use:forced={'focus'}><TextField bind:value={text} label="Focus" /></span>
  <TextField bind:value={text} label="Invalid" invalid />
  <TextField bind:value={text} label="Disabled" disabled />
</div>
<div class="group">
  {#each sizes as size (size)}
    <NumberField bind:value={number} label="Speed {size}" {size} unit="rpm" step={0.5} min={0} max={3000} />
  {/each}
  <NumberField value={null} label="Unset" />
  <NumberField value={12} label="Disabled number" disabled />
</div>
<div class="group">
  {#each sizes as size (size)}
    <Select bind:value={choice} options={choices} label="Source {size}" {size} />
  {/each}
  <Select bind:value={choice} options={choices} label="Disabled select" disabled />
</div>

<style>
  .group {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: var(--space-2);
    width: 100%;
  }
  .group :global(.k-field) {
    width: 9.5rem;
  }
</style>
