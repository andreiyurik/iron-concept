<script lang="ts">
  import Button from '../kit/Button.svelte';
  import Checkbox from '../kit/Checkbox.svelte';
  import PropertyGroup from '../kit/PropertyGroup.svelte';
  import PropertyRow from '../kit/PropertyRow.svelte';
  import type { CommandDefinition, TagInfo, TagState } from '../types';
  import CommandList from './CommandList.svelte';
  import { groups } from './groups.svelte';
  import { compatible, type Instance, type SlotState } from './instances';
  import type { Operations } from './operations.svelte';
  import RowRefusal from './RowRefusal.svelte';
  import { same, type EditorStore } from './store.svelte';
  import TagPicker from './TagPicker.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    instance: Instance;
    tags: TagInfo[];
    states: Record<string, TagState | null>;
    commands: CommandDefinition[];
    editable: boolean;
  }

  let { store, ops, instance, tags, states, commands, editable }: Props = $props();

  let picking = $state<string | null>(null);
  let everything = $state(false);

  $effect(() => {
    void instance.id;
    picking = null;
  });

  function offered(state: SlotState): TagInfo[] {
    return everything ? tags : tags.filter((t) => compatible(state.slot, t));
  }

  function choose(name: string, reference: string): void {
    picking = null;
    void ops.slots.bind(instance.node.path, name, reference);
  }

  function refusal(name: string) {
    return store.refusals.find((r) => same(r.target, instance.node.path) && r.field === `slot:${name}`);
  }

  function kindWord(state: SlotState): string {
    return state.slot.kind === 'command' ? 'command' : state.slot.kind === 'bool' ? 'on/off tag' : 'number tag';
  }
</script>

<PropertyGroup title="Binding" bind:open={groups.binding}>
  {#if instance.slots.length === 0}
    <p class="note" data-testid="instance-no-slots">This object has nothing to bind.</p>
  {/if}
  {#each instance.slots as state (state.slot.name)}
    <PropertyRow label={state.slot.label} hint="{kindWord(state)}{state.slot.optional ? ', optional' : ''}">
      {#snippet children(id)}
        <Button
          size="sm"
          disabled={!editable}
          expanded={picking === state.slot.name}
          label="{state.slot.label}: {state.bound ?? 'not bound'}"
          testid="slot-{state.slot.name}"
          onclick={() => (picking = picking === state.slot.name ? null : state.slot.name)}
        >
          <span class="bound" class:unbound={state.bound === null} data-testid="slot-{state.slot.name}-value">{state.bound ?? 'Not bound'}</span>
        </Button>
      {/snippet}
    </PropertyRow>
    {#if picking === state.slot.name}
      <div class="picker">
        {#if state.slot.kind === 'command'}
          <CommandList id="slot-commands" {commands} label="Command for {state.slot.label}" autofocus onchoose={(c) => choose(state.slot.name, c)} onescape={() => (picking = null)} />
        {:else}
          <TagPicker {store} node={null} tags={offered(state)} {states} label="Tag for {state.slot.label}" onchoose={(t) => choose(state.slot.name, t)} onclose={() => (picking = null)} />
          <Checkbox bind:checked={everything} label="Show tags of every type" />
        {/if}
      </div>
    {/if}
    <div class="span"><RowRefusal refusal={refusal(state.slot.name)} /></div>
  {/each}
</PropertyGroup>

<style>
  .span,
  .picker,
  .note {
    grid-column: 1 / -1;
  }
  .note {
    margin: var(--space-1) 0;
    color: var(--muted);
    font-size: var(--text-xs);
  }
  .bound {
    max-width: 10rem;
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .unbound {
    color: var(--muted);
    font-family: var(--font-sans);
    font-size: var(--type-body);
  }
</style>
