<script lang="ts">
  import { tick } from 'svelte';
  import Tabs from '../kit/Tabs.svelte';
  import type { CommandDefinition, TagInfo, TagState } from '../types';
  import type { Action } from './actions.svelte';
  import Browser from './Browser.svelte';
  import ElementTree from './ElementTree.svelte';
  import ObjectsTab from './ObjectsTab.svelte';
  import type { ActionId } from './keys';
  import type { Operations } from './operations.svelte';
  import type { EditorStore } from './store.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    actions: Map<ActionId, Action>;
    tags: TagInfo[];
    states: Record<string, TagState | null>;
    commands: CommandDefinition[];
    renaming: number[] | null;
    onchoosetag: (tag: string) => void;
    onchoosecommand: (command: string) => void;
  }

  let { store, ops, actions, tags, states, commands, renaming = $bindable(), onchoosetag, onchoosecommand }: Props = $props();

  const TABS = [
    { id: 'objects', label: 'Objects' },
    { id: 'structure', label: 'Structure' },
    { id: 'tags', label: 'Tags' },
  ];

  let selected = $state('structure');
  let tree = $state<{ focus(): void }>();
  let objects = $state<{ element(): HTMLElement; focus(): void }>();
  let browser = $state<{ element(): HTMLElement; focus(): void }>();
  let treeSection = $state<HTMLElement>();

  export function treeRegion(): { element(): HTMLElement; focus(): void } {
    return { element: () => treeSection as HTMLElement, focus: () => focusTree() };
  }

  export function objectsRegion(): { element(): HTMLElement; focus(): void } {
    return { element: () => objects?.element() as HTMLElement, focus: () => void show('objects').then(() => objects?.focus()) };
  }

  export function tagsRegion(): { element(): HTMLElement; focus(): void } {
    return { element: () => browser?.element() as HTMLElement, focus: () => void show('tags').then(() => browser?.focus()) };
  }

  export function focusTree(): void {
    if (selected === 'structure') tree?.focus();
    else void show('structure').then(() => tree?.focus());
  }

  async function show(id: string): Promise<void> {
    selected = id;
    await tick();
  }
</script>

<aside class="left" aria-label="Objects, elements and tags" data-testid="left-panel">
  <Tabs label="Left panel" tabs={TABS} bind:selected testid="left-tab">
    {#snippet children(current)}
      <div class="pane" hidden={current !== 'objects'}>
        <ObjectsTab bind:this={objects} {store} {ops} />
      </div>
      <div class="pane" hidden={current !== 'structure'}>
        <section class="elements" aria-label="Elements" data-region="tree" bind:this={treeSection}>
          <ElementTree bind:this={tree} {store} {ops} {actions} bind:renaming />
        </section>
      </div>
      <div class="pane" hidden={current !== 'tags'}>
        <Browser bind:this={browser} {store} {tags} {states} {commands} {onchoosetag} {onchoosecommand} />
      </div>
    {/snippet}
  </Tabs>
</aside>

<style>
  .left {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-right: 1px solid var(--line);
    background: var(--surface);
  }
  .left :global(.tablist) {
    padding: 0 var(--space-2);
  }
  .left :global(.tabpanel) {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    padding-top: var(--space-2);
  }
  .pane {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
  }
  .pane[hidden] {
    display: none;
  }
  .elements {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
  }
</style>
