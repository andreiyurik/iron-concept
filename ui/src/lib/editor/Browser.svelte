<script lang="ts">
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

  let browsing = $state<'tags' | 'commands'>('tags');
  let query = $state('');
  let list = $state<{ focus(): void }>();
  let region: HTMLElement;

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

<section class="browser" aria-labelledby="browse-heading" data-region="tags" bind:this={region}>
  <div class="tabs" role="tablist" aria-label="Browse" id="browse-heading">
    <button type="button" role="tab" aria-selected={browsing === 'tags'} onclick={() => (browsing = 'tags')} data-testid="browse-tags">Tags <span class="muted">{tags.length}</span></button>
    <button type="button" role="tab" aria-selected={browsing === 'commands'} onclick={() => (browsing = 'commands')} data-testid="browse-commands">Commands <span class="muted">{commands.length}</span></button>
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
    <p class="muted">Drag a tag onto empty page for a finished, bound element, or onto an element to bind it. Enter binds the selected element, or places one in the middle.</p>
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
    <p class="muted">Drag a command onto the page for its button, or onto an element to make it send. Edit mode never sends it.</p>
  {/if}
</section>

<style>
  .browser {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    padding: 0 var(--space-3) var(--space-2);
    border-top: 1px solid var(--line);
  }
  p {
    padding-top: var(--space-2);
    font-size: var(--text-xs);
  }
  .tabs {
    display: flex;
    gap: var(--space-1);
    margin: var(--space-3) 0 var(--space-2);
  }
  .tabs button {
    min-height: 1.75rem;
    padding: var(--space-1) var(--space-2);
    border-color: transparent;
    border-bottom: 2px solid transparent;
    border-radius: 0;
    background: transparent;
    color: var(--muted);
    font-size: var(--text-xs);
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }
  .tabs button[aria-selected='true'] {
    border-bottom-color: var(--text);
    color: var(--text);
  }
</style>
