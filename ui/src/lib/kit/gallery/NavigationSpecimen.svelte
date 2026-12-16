<script lang="ts">
  import Menu from '../Menu.svelte';
  import Tabs from '../Tabs.svelte';

  let selected = $state('geometry');
  let said = $state('');
  const items = [
    { id: 'copy', label: 'Copy', shortcut: 'Ctrl+C' },
    { id: 'paste', label: 'Paste', shortcut: 'Ctrl+V', disabled: true },
    'separator' as const,
    { id: 'grid', label: 'Snap to grid', checked: true },
    { id: 'guides', label: 'Show guides', checked: false },
    'separator' as const,
    { id: 'delete', label: 'Delete', shortcut: 'Del' },
  ];
</script>

<div class="wide">
  <Tabs
    label="Inspector"
    bind:selected
    tabs={[
      { id: 'geometry', label: 'Geometry' },
      { id: 'style', label: 'Style' },
      { id: 'binding', label: 'Binding' },
      { id: 'locked', label: 'Locked', disabled: true },
    ]}
  >
    {#snippet children(id)}<span class="muted">Panel: {id}</span>{/snippet}
  </Tabs>
</div>
<div class="group">
  <Menu label="Arrange" {items} onselect={(id) => (said = id)} />
  <Menu label="Actions" variant="ghost" {items} onselect={(id) => (said = id)} />
  <Menu label="Menu disabled" disabled {items} onselect={(id) => (said = id)} />
  <span class="muted" data-testid="menu-said">{said}</span>
</div>

<style>
  .wide {
    width: 100%;
  }
  .group {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
</style>
