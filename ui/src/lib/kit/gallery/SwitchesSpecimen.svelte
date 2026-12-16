<script lang="ts">
  import Checkbox from '../Checkbox.svelte';
  import SegmentedControl from '../SegmentedControl.svelte';
  import Toggle from '../Toggle.svelte';
  import type { Size } from '../types';

  const sizes: Size[] = ['sm', 'md', 'lg'];
  let on = $state(true);
  let off = $state(false);
  let mode = $state('edit');
</script>

<div class="group">
  <Checkbox bind:checked={off} label="Unchecked" />
  <Checkbox bind:checked={on} label="Checked" />
  <Checkbox checked={false} indeterminate label="Mixed" />
  <Checkbox checked={false} disabled label="Disabled" />
  <Checkbox checked disabled label="Disabled on" />
</div>
<div class="group">
  <Toggle bind:checked={off} label="Off" />
  <Toggle bind:checked={on} label="On" />
  <Toggle checked={false} disabled label="Disabled" />
  <Toggle checked disabled label="Disabled on" />
</div>
<div class="group">
  {#each sizes as size (size)}
    <SegmentedControl
      bind:value={mode}
      label="Mode {size}"
      {size}
      options={[
        { id: 'edit', label: 'Edit' },
        { id: 'run', label: 'Run' },
        { id: 'off', label: 'Off', disabled: true },
      ]}
    />
  {/each}
</div>

<style>
  .group {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-4);
    width: 100%;
  }
</style>
