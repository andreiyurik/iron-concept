<script lang="ts">
  import Button from '../Button.svelte';
  import IconButton from '../IconButton.svelte';
  import { forced } from './forced';
  import type { Size, Variant } from '../types';

  const variants: Variant[] = ['primary', 'secondary', 'ghost'];
  const sizes: Size[] = ['sm', 'md', 'lg'];
  let clicks = $state(0);
</script>

{#each variants as variant (variant)}
  <div class="group">
    {#each sizes as size (size)}
      <Button {variant} {size} onclick={() => clicks++}>{variant} {size}</Button>
    {/each}
  </div>
  <div class="group">
    <span use:forced={'hover'}><Button {variant}>Hover</Button></span>
    <span use:forced={'active'}><Button {variant}>Pressed</Button></span>
    <span use:forced={'focus'}><Button {variant}>Focus</Button></span>
    <Button {variant} disabled onclick={() => clicks++}>Disabled</Button>
    <Button {variant} icon="add">With icon</Button>
    <Button {variant} pressed>Toggled</Button>
  </div>
{/each}
<div class="group">
  {#each sizes as size (size)}
    <IconButton icon="pen" label="Edit" shortcut="E" {size} />
  {/each}
  <IconButton icon="undo" label="Undo" shortcut="Ctrl+Z" />
  <IconButton icon="redo" label="Redo" disabled onclick={() => clicks++} />
  <IconButton icon="eye" label="Visible" pressed />
  <IconButton icon="add" label="Add" variant="primary" />
  <IconButton icon="search" label="Search" variant="secondary" />
  <span class="count" data-testid="button-clicks">{clicks}</span>
</div>

<style>
  .count {
    color: var(--muted);
    font-size: var(--type-body);
  }
  .group {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
  }
</style>
