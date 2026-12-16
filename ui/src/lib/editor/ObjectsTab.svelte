<script lang="ts">
  import { tick } from 'svelte';
  import Icon from '../kit/Icon.svelte';
  import { LIBRARY } from '../symbols/library';
  import type { SymbolSpec } from '../symbols/manifest';
  import { findSymbols, grouped, slotWords } from '../symbols/search';
  import type { Operations } from './operations.svelte';
  import type { EditorStore } from './store.svelte';
  import SymbolTile from './SymbolTile.svelte';
  import { neighbour } from './tilenav';

  interface Props {
    store: EditorStore;
    ops: Operations;
  }

  let { store, ops }: Props = $props();

  let query = $state('');
  let closed = $state<string[]>([]);
  let input: HTMLInputElement;
  let region: HTMLElement;
  let focused = $state<string | null>(null);

  const ALL = LIBRARY.map((e) => e.spec);
  let found = $derived(findSymbols(query, ALL));
  let groups = $derived(grouped(found));
  let searching = $derived(query.trim() !== '');
  let visible = $derived(groups.flatMap((g) => (searching || !closed.includes(g.category) ? g.specs : [])));
  let stop = $derived(focused && visible.some((s) => s.id === focused) ? focused : (visible[0]?.id ?? null));

  export function element(): HTMLElement {
    return region;
  }

  export function focus(): void {
    input.focus();
  }

  function tiles(): HTMLButtonElement[] {
    return [...region.querySelectorAll<HTMLButtonElement>('[data-symbol]')];
  }

  function place(spec: SymbolSpec): void {
    if (store.editable) void ops.create.symbol(spec, null);
  }

  function tileKeys(e: KeyboardEvent, spec: SymbolSpec): void {
    if (['ArrowRight', 'ArrowLeft', 'ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) {
      e.preventDefault();
      const next = neighbour(tiles(), e.currentTarget as HTMLElement, e.key) ?? (e.key === 'ArrowUp' ? input : null);
      next?.focus();
    } else if (e.key === 'Enter') {
      e.preventDefault();
      place(spec);
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey && e.key !== ' ') {
      input.focus();
    }
  }

  function inputKeys(e: KeyboardEvent): void {
    if (e.key === 'ArrowDown' || (e.key === 'Enter' && found.length > 0)) {
      e.preventDefault();
      const first = tiles()[0];
      if (e.key === 'Enter' && found.length === 1) place(found[0]);
      else first?.focus();
    } else if (e.key === 'Escape' && query !== '') {
      e.preventDefault();
      e.stopPropagation();
      query = '';
    }
  }

  function toggle(category: string): void {
    closed = closed.includes(category) ? closed.filter((c) => c !== category) : [...closed, category];
  }

  function start(e: DragEvent, spec: SymbolSpec): void {
    e.dataTransfer?.setData('text/plain', spec.id);
    if (e.dataTransfer) e.dataTransfer.effectAllowed = 'copy';
    store.draggingSymbol = spec.id;
  }

  function end(): void {
    store.draggingSymbol = null;
    store.symbolAt = null;
  }

  $effect(() => {
    void query;
    void tick().then(() => (focused = null));
  });
</script>

<section class="objects" aria-label="Objects" data-region="objects" bind:this={region} data-testid="objects">
  <div class="k-field search" data-size="md">
    <Icon name="search" size="sm" />
    <input
      class="k-input"
      bind:this={input}
      bind:value={query}
      type="search"
      aria-label="Search objects"
      placeholder="Search: pump, valve, MOV, VFD"
      spellcheck="false"
      autocomplete="off"
      onkeydown={inputKeys}
      data-testid="objects-search"
    />
  </div>
  <div class="scroll">
    {#each groups as group (group.category)}
      {@const open = searching || !closed.includes(group.category)}
      <section class="group" data-testid="objects-group-{group.category}">
        <button class="heading k-focusable" type="button" aria-expanded={open} onclick={() => toggle(group.category)}>
          <Icon name={open ? 'chevron-down' : 'chevron-right'} size="sm" />
          <span>{group.label}</span>
          <span class="count">{group.specs.length}</span>
        </button>
        {#if open}
          <div class="grid" role="group" aria-label={group.label}>
            {#each group.specs as spec (spec.id)}
              <SymbolTile
                {spec}
                editable={store.editable}
                tabbable={spec.id === stop}
                onfocus={() => (focused = spec.id)}
                onkeydown={(e) => tileKeys(e, spec)}
                onplace={() => place(spec)}
                ondragstart={(e) => start(e, spec)}
                ondragend={end}
              />
            {/each}
          </div>
        {/if}
      </section>
    {:else}
      <p class="none" data-testid="objects-none">No object matches "{query}".</p>
    {/each}
  </div>
  <p class="hint muted">Drag onto the page, or press Enter.</p>
</section>

<style>
  .objects {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-2);
    min-height: 0;
    padding: 0 var(--space-2);
  }
  .search {
    position: relative;
    display: flex;
  }
  .search :global(.icon) {
    position: absolute;
    top: 50%;
    left: var(--space-2);
    color: var(--muted);
    transform: translateY(-50%);
    pointer-events: none;
  }
  input {
    padding-left: 1.75rem;
    font-size: var(--text-sm);
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    scrollbar-gutter: stable;
  }
  .heading {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    width: 100%;
    min-height: var(--control-md);
    padding: 0 var(--space-1);
    border: 0;
    background: none;
    color: var(--muted);
    font: var(--weight-semibold) var(--type-body) / 1 var(--font-sans);
    letter-spacing: 0.04em;
    text-align: left;
    text-transform: uppercase;
    cursor: pointer;
  }
  .heading:hover {
    color: var(--text);
  }
  .count {
    margin-left: auto;
    font-weight: var(--weight-regular, 400);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--space-1);
    padding: var(--space-1) 0 var(--space-3);
  }
  .none,
  .hint {
    font-size: var(--text-xs);
  }
  .none {
    padding: var(--space-3) var(--space-1);
    color: var(--muted);
  }
</style>
