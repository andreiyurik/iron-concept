<script lang="ts">
  import { tick } from 'svelte';
  import Icon from '../kit/Icon.svelte';
  import { LIBRARY } from '../symbols/library';
  import type { SymbolSpec } from '../symbols/manifest';
  import { findSymbols, grouped, slotWords } from '../symbols/search';
  import type { Operations } from './operations.svelte';
  import type { EditorStore } from './store.svelte';
  import SymbolThumb from './SymbolThumb.svelte';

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

  function neighbour(from: HTMLElement, key: string): HTMLElement | null {
    const all = tiles();
    const at = all.indexOf(from as HTMLButtonElement);
    if (key === 'ArrowRight') return all[at + 1] ?? null;
    if (key === 'ArrowLeft') return all[at - 1] ?? null;
    if (key === 'Home') return all[0] ?? null;
    if (key === 'End') return all.at(-1) ?? null;
    const here = from.getBoundingClientRect();
    const down = key === 'ArrowDown';
    const rows = all.filter((t) => (down ? t.getBoundingClientRect().top > here.top + 1 : t.getBoundingClientRect().top < here.top - 1));
    if (rows.length === 0) return down ? null : input;
    const nearest = (down ? Math.min : Math.max)(...rows.map((t) => t.getBoundingClientRect().top));
    const row = rows.filter((t) => Math.abs(t.getBoundingClientRect().top - nearest) < 2);
    return row.reduce((a, b) => (Math.abs(a.getBoundingClientRect().left - here.left) <= Math.abs(b.getBoundingClientRect().left - here.left) ? a : b));
  }

  function place(spec: SymbolSpec): void {
    if (store.editable) void ops.create.symbol(spec, null);
  }

  function tileKeys(e: KeyboardEvent, spec: SymbolSpec): void {
    if (['ArrowRight', 'ArrowLeft', 'ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) {
      e.preventDefault();
      const next = neighbour(e.currentTarget as HTMLElement, e.key);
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
              <button
                class="tile k-focusable"
                type="button"
                draggable={store.editable ? 'true' : undefined}
                tabindex={spec.id === stop ? 0 : -1}
                title="{spec.name}: {slotWords(spec)}"
                aria-label="{spec.name}, {slotWords(spec)}"
                data-symbol={spec.id}
                data-testid="symbol-{spec.id}"
                onfocus={() => (focused = spec.id)}
                onkeydown={(e) => tileKeys(e, spec)}
                ondblclick={() => place(spec)}
                ondragstart={(e) => start(e, spec)}
                ondragend={end}
              >
                <span class="art"><SymbolThumb {spec} /></span>
                <span class="name">{spec.name}</span>
              </button>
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
  .tile {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    padding: var(--space-2) var(--space-1);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--bg);
    color: var(--text);
    cursor: grab;
  }
  .tile:hover {
    border-color: var(--muted);
    background: var(--hover);
  }
  .tile[tabindex='0']:focus-visible {
    outline-offset: -2px;
  }
  .art {
    display: block;
    width: 3.5rem;
    height: 3.5rem;
  }
  .name {
    display: -webkit-box;
    width: 100%;
    min-height: 2.25em;
    overflow: hidden;
    font-size: var(--text-xs);
    font-weight: var(--weight-regular);
    line-height: 1.25;
    text-align: center;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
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
