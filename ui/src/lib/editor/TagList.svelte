<script lang="ts">
  import { formatValue } from '../display';
  import type { TagInfo, TagState } from '../types';
  import { matches } from './model';

  interface Props {
    id: string;
    tags: TagInfo[];
    states: Record<string, TagState | null>;
    label: string;
    query?: string;
    chooseOnClick?: boolean;
    draggable?: boolean;
    autofocus?: boolean;
    onchoose: (tag: string) => void;
    onactive?: (tag: string | null) => void;
    onescape?: () => void;
    ondrag?: (tag: string | null) => void;
  }

  let {
    id,
    tags,
    states,
    label,
    query = $bindable(''),
    chooseOnClick = false,
    draggable = false,
    autofocus = false,
    onchoose,
    onactive,
    onescape,
    ondrag,
  }: Props = $props();

  const SHOWN = 200;

  let input: HTMLInputElement;

  export function focus(): void {
    input.focus();
  }
  let active = $state(0);
  let found = $derived(tags.filter((t) => matches(`${t.path} ${t.type} ${t.unit ?? ''}`, query)));
  let shown = $derived(found.slice(0, SHOWN));
  let current = $derived(shown[Math.min(active, shown.length - 1)]?.path ?? null);

  $effect(() => {
    void query;
    active = 0;
  });

  $effect(() => {
    onactive?.(current);
  });

  $effect(() => {
    if (autofocus) input.focus();
  });

  function valueOf(tag: TagInfo): string {
    const state = states[tag.path];
    const text = formatValue(state);
    const unit = text !== '—' && tag.unit ? ` ${tag.unit}` : '';
    return state && state.quality !== 'GOOD' ? `${text}${unit} ${state.quality}` : `${text}${unit}`;
  }

  function keydown(e: KeyboardEvent): void {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const step = e.key === 'ArrowDown' ? 1 : -1;
      active = Math.max(0, Math.min(shown.length - 1, active + step));
      document.getElementById(`${id}-${active}`)?.scrollIntoView({ block: 'nearest' });
    } else if (e.key === 'Enter' && !e.ctrlKey && !e.metaKey && current) {
      e.preventDefault();
      onchoose(current);
    } else if (e.key === 'Escape' && onescape) {
      e.preventDefault();
      e.stopPropagation();
      onescape();
    }
  }

  function start(e: DragEvent, tag: string): void {
    e.dataTransfer?.setData('text/plain', tag);
    if (e.dataTransfer) e.dataTransfer.effectAllowed = 'link';
    ondrag?.(tag);
  }
</script>

<div class="search">
  <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="6.5" cy="6.5" r="4.5" /><path d="M10 10 L14 14" /></svg>
  <input
    bind:this={input}
    bind:value={query}
    type="search"
    role="combobox"
    aria-label={label}
    aria-expanded="true"
    aria-controls="{id}-list"
    aria-autocomplete="list"
    aria-activedescendant={current ? `${id}-${active}` : undefined}
    placeholder="Search path, type, unit"
    spellcheck="false"
    autocomplete="off"
    onkeydown={keydown}
    data-testid="{id}-search"
  />
</div>
<p class="count muted" aria-live="polite">{found.length} of {tags.length}</p>
<ul id="{id}-list" role="listbox" aria-label={label} data-testid="{id}-list">
  {#each shown as tag, i (tag.path)}
    <li
      id="{id}-{i}"
      role="option"
      aria-selected={i === active}
      draggable={draggable ? 'true' : undefined}
      ondragstart={(e) => start(e, tag.path)}
      ondragend={() => ondrag?.(null)}
      onclick={() => {
        active = i;
        input.focus();
        if (chooseOnClick) onchoose(tag.path);
      }}
      ondblclick={() => onchoose(tag.path)}
      onkeydown={keydown}
      data-tag={tag.path}
    >
      <span class="path">{tag.path}</span>
      <span class="value">{valueOf(tag)}</span>
      <span class="meta">{tag.type}{tag.unit ? ` · ${tag.unit}` : ''}</span>
    </li>
  {:else}
    <li class="none" role="option" aria-selected="false" aria-disabled="true">
      {tags.length === 0 ? 'This project has no tags: iron generate tag, iron probe, or a text editor creates them.' : 'No tag matches.'}
    </li>
  {/each}
</ul>
{#if found.length > shown.length}<p class="muted more">{found.length - shown.length} more: refine the search.</p>{/if}

<style>
  .search {
    position: relative;
  }
  .search svg {
    position: absolute;
    top: 50%;
    left: var(--space-2);
    width: 0.9rem;
    height: 0.9rem;
    transform: translateY(-50%);
    fill: none;
    stroke: var(--muted);
    stroke-width: 1.5;
    pointer-events: none;
  }
  input {
    width: 100%;
    padding-left: 1.75rem;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
  }
  .count {
    margin: var(--space-1) 0;
    font-size: var(--text-xs);
    text-align: right;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    overflow-y: auto;
    min-height: 0;
    flex: 1;
  }
  li {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 0 var(--space-2);
    min-height: 1.75rem;
    padding: var(--space-1) var(--space-2);
    border-top: 1px solid var(--line);
    border-left: 4px solid transparent;
    cursor: default;
  }
  li[draggable='true'] {
    cursor: grab;
  }
  li:hover {
    background: var(--surface-2);
  }
  li[aria-selected='true'] {
    border-left-color: var(--text);
    background: var(--surface-2);
  }
  .path {
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .value {
    grid-row: span 2;
    align-self: center;
    font-size: var(--text-sm);
    font-weight: 650;
    white-space: nowrap;
  }
  .meta {
    color: var(--muted);
    font-size: var(--text-xs);
  }
  .none {
    display: block;
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .more {
    padding: var(--space-1) var(--space-2);
    font-size: var(--text-xs);
  }
</style>
