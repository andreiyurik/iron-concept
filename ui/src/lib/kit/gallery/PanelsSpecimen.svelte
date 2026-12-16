<script lang="ts">
  import Badge from '../Badge.svelte';
  import IconButton from '../IconButton.svelte';
  import NumberField from '../NumberField.svelte';
  import Panel from '../Panel.svelte';
  import PropertyGrid from '../PropertyGrid.svelte';
  import PropertyGroup from '../PropertyGroup.svelte';
  import PropertyRow from '../PropertyRow.svelte';
  import Select from '../Select.svelte';
  import TextField from '../TextField.svelte';
  import Toggle from '../Toggle.svelte';
  import TreeRow from '../TreeRow.svelte';

  let x = $state<number | null>(120);
  let y = $state<number | null>(64);
  let name = $state('pump_1');
  let layer = $state('a');
  let locked = $state(false);
  let selected = $state('pump');
  let open = $state(true);
</script>
<div class="column">
  <Panel title="Inspector">
    {#snippet actions()}<IconButton icon="more-menu" label="More" size="sm" />{/snippet}
    <PropertyGrid label="Properties">
      <PropertyGroup title="Geometry">
        <PropertyRow label="X">{#snippet children(id)}<NumberField {id} label="X" size="sm" bind:value={x} unit="px" />{/snippet}</PropertyRow>
        <PropertyRow label="Y">{#snippet children(id)}<NumberField {id} label="Y" size="sm" bind:value={y} unit="px" />{/snippet}</PropertyRow>
      </PropertyGroup>
      <PropertyGroup title="Identity">
        <PropertyRow label="Name">{#snippet children(id)}<TextField {id} label="Name" size="sm" bind:value={name} mono />{/snippet}</PropertyRow>
        <PropertyRow label="Layer">
          {#snippet children(id)}<Select {id} label="Layer" size="sm" bind:value={layer} options={[{ id: 'a', label: 'Equipment' }, { id: 'b', label: 'Pipes' }]} />{/snippet}
        </PropertyRow>
        <PropertyRow label="Locked">{#snippet children(id)}<Toggle {id} label="Locked" hideLabel bind:checked={locked} />{/snippet}</PropertyRow>
      </PropertyGroup>
    </PropertyGrid>
  </Panel>
  <Panel title="Elements" collapsible bind:open>
    <div role="tree" aria-label="Elements">
      <TreeRow label="Pump station" depth={0} expanded icon="circle-dot" selected={selected === 'root'} onselect={() => (selected = 'root')} ontoggle={() => {}} />
      <TreeRow label="Pump 1" depth={1} icon="circle-dot" selected={selected === 'pump'} onselect={() => (selected = 'pump')}>
        {#snippet trailing()}<Badge tone="accent">BOUND</Badge>{/snippet}
      </TreeRow>
      <TreeRow label="Tank" depth={1} expanded={false} icon="circle-dot" selected={selected === 'tank'} onselect={() => (selected = 'tank')} ontoggle={() => {}} />
      <TreeRow label="Pipe 3" depth={1} icon="circle-dot" selected={selected === 'pipe'} onselect={() => (selected = 'pipe')}>
        {#snippet trailing()}<Badge tone="fault">REFUSED</Badge>{/snippet}
      </TreeRow>
    </div>
  </Panel>
</div>

<style>
  .column {
    display: flex;
    flex: 1 1 18rem;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 0;
  }
</style>
