<script lang="ts">
  import Icon from '../kit/Icon.svelte';
  import PropertyGroup from '../kit/PropertyGroup.svelte';
  import PropertyRow from '../kit/PropertyRow.svelte';
  import Toggle from '../kit/Toggle.svelte';
  import { groups } from './groups.svelte';
  import { addressLabel, key, type Node } from './model';
  import type { Operations } from './operations.svelte';
  import type { EditorStore } from './store.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    nodes: Node[];
    editable: boolean;
  }

  let { store, ops, nodes, editable }: Props = $props();

  let node = $derived(nodes.length === 1 ? nodes[0] : null);
  let problem = $state('');
  let kinds = $derived([...new Set(nodes.map((n) => n.name))].join(', '));
  let locked = $derived(nodes.every((n) => store.isLocked(n.path)));
  let hidden = $derived(nodes.every((n) => store.isHidden(n.path)));

  $effect(() => {
    void nodes;
    problem = '';
  });

  function commit(input: HTMLInputElement): void {
    if (!node) return;
    problem = ops.rename(node.path, input.value) ?? '';
  }

  function keys(e: KeyboardEvent): void {
    const input = e.currentTarget as HTMLInputElement;
    if (e.key === 'Enter') {
      e.preventDefault();
      commit(input);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      input.value = node?.attributes.id ?? '';
      problem = '';
    }
  }

  function setLocked(on: boolean): void {
    nodes.filter((n) => (on ? !store.isLocked(n.path) : store.locked.has(key(n.path)))).forEach((n) => store.toggleLocked(n.path));
  }

  function setHidden(on: boolean): void {
    nodes.filter((n) => (on ? !store.isHidden(n.path) : store.hidden.has(key(n.path)))).forEach((n) => store.toggleHidden(n.path));
  }
</script>

<PropertyGroup title="Identity" bind:open={groups.identity}>
  {#if node}
    <PropertyRow label="Name" hint="The element's id. F2 renames it from the page or the tree.">
      {#snippet children(id)}
        <span class="k-field" data-size="sm" aria-disabled={!editable} aria-invalid={problem ? 'true' : undefined}>
          <input class="k-input mono" type="text" {id} value={node.attributes.id ?? ''} placeholder="no id" disabled={!editable} spellcheck="false" onkeydown={keys} onblur={(e) => commit(e.currentTarget)} data-testid="inspector-name" />
        </span>
        {#if problem}<span class="problem" role="alert" data-testid="inspector-name-problem"><Icon name="warning-filled" size="sm" />{problem}</span>{/if}
      {/snippet}
    </PropertyRow>
  {/if}
  <PropertyRow label="Locked" hint="Editor only, never saved. A locked element is not picked on the page.">
    {#snippet children(id)}<Toggle {id} label="Locked" hideLabel checked={locked} onchange={setLocked} />{/snippet}
  </PropertyRow>
  <PropertyRow label="Hidden" hint="Editor only, never saved.">
    {#snippet children(id)}<Toggle {id} label="Hidden" hideLabel checked={hidden} onchange={setHidden} />{/snippet}
  </PropertyRow>
</PropertyGroup>
<PropertyGroup title="Advanced" bind:open={groups.advanced}>
  {#if node}
    <PropertyRow label="Address" hint="With no id an element is addressed by its position.">
      {#snippet children()}<code data-testid="inspector-address">{addressLabel(node)}</code>{/snippet}
    </PropertyRow>
  {/if}
  <PropertyRow label="Kind">
    {#snippet children()}<code>{kinds}</code>{/snippet}
  </PropertyRow>
</PropertyGroup>

<style>
  code {
    color: var(--muted);
  }
  .mono {
    font-family: var(--font-mono);
  }
  .problem {
    display: inline-flex;
    flex-basis: 100%;
    align-items: flex-start;
    gap: var(--space-1);
    color: var(--fault);
    font-size: var(--text-xs);
    white-space: normal;
  }
</style>
