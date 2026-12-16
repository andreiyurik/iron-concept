<script lang="ts">
  import IconButton from '../kit/IconButton.svelte';
  import SegmentedControl from '../kit/SegmentedControl.svelte';
  import type { CommandDefinition, TagInfo, TagState } from '../types';
  import CommandList from './CommandList.svelte';
  import type { EditorStore } from './store.svelte';
  import TagList from './TagList.svelte';

  interface Props {
    store: EditorStore;
    tags: TagInfo[];
    states: Record<string, TagState | null>;
    commands: CommandDefinition[];
    onchoosetag: (tag: string) => void;
    onchoosecommand: (command: string) => void;
  }

  let { store, tags, states, commands, onchoosetag, onchoosecommand }: Props = $props();

  let browsing = $state('tags');
  let query = $state('');
  let list = $state<{ focus(): void }>();
  let region: HTMLElement;

  let options = $derived([
    { id: 'tags', label: `Tags ${tags.length}` },
    { id: 'commands', label: `Commands ${commands.length}` },
  ]);

  const HINTS: Record<string, string> = {
    tags: 'Drag a tag onto empty page for a finished, bound element, or onto an element to bind it. Enter binds the selected element, or places one in the middle.',
    commands: 'Drag a command onto the page for its button, or onto an element to make it send. Edit mode never sends it.',
  };

  export function element(): HTMLElement {
    return region;
  }

  export function focus(): void {
    list?.focus();
  }

  function dropped(): void {
    store.dropTarget = null;
    store.dropAt = null;
  }
</script>

<section class="browser" aria-label="Tags and commands" data-region="tags" bind:this={region}>
  <div class="head">
    <SegmentedControl label="Browse" size="sm" {options} bind:value={browsing} testid="browse" />
    <IconButton icon="help" size="sm" label="About {browsing === 'tags' ? 'tags' : 'commands'}" hint={HINTS[browsing]} />
  </div>
  {#if browsing === 'tags'}
    <TagList
      bind:this={list}
      id="tags"
      {tags}
      {states}
      label="Tags of the project"
      bind:query
      draggable={store.editable}
      onchoose={onchoosetag}
      ondrag={(tag) => {
        store.dragging = tag;
        if (!tag) dropped();
      }}
    />
  {:else}
    <CommandList
      bind:this={list}
      id="commands"
      {commands}
      label="Commands of the project"
      draggable={store.editable}
      onchoose={onchoosecommand}
      ondrag={(command) => {
        store.draggingCommand = command;
        if (!command) dropped();
      }}
    />
  {/if}
</section>

<style>
  .browser {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-2);
    min-height: 0;
    padding: 0 var(--space-2);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
</style>
