<script lang="ts">
  import type { CommandDefinition } from '../types';
  import { commandSummary } from './bindings';
  import { matches } from './model';

  interface Props {
    id: string;
    commands: CommandDefinition[];
    label: string;
    draggable?: boolean;
    autofocus?: boolean;
    onchoose: (command: string) => void;
    onescape?: () => void;
    ondrag?: (command: string | null) => void;
  }

  let { id, commands, label, draggable = false, autofocus = false, onchoose, onescape, ondrag }: Props = $props();

  let query = $state('');
  let active = $state(0);
  let input: HTMLInputElement;
  let found = $derived(commands.filter((c) => matches(`${c.command} ${c.type} ${c.description ?? ''}`, query)));
  let current = $derived(found[Math.min(active, found.length - 1)]?.command ?? null);

  export function focus(): void {
    input.focus();
  }

  $effect(() => {
    void query;
    active = 0;
  });

  $effect(() => {
    if (autofocus) input.focus();
  });

  function keydown(e: KeyboardEvent): void {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      active = Math.max(0, Math.min(found.length - 1, active + (e.key === 'ArrowDown' ? 1 : -1)));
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

  function start(e: DragEvent, command: string): void {
    e.dataTransfer?.setData('text/plain', command);
    if (e.dataTransfer) e.dataTransfer.effectAllowed = 'link';
    ondrag?.(command);
  }
</script>

<span class="k-field" data-size="md">
  <input
    class="k-input"
    bind:this={input}
    bind:value={query}
    type="search"
    role="combobox"
    aria-label={label}
    aria-expanded="true"
    aria-controls="{id}-list"
    aria-autocomplete="list"
    aria-activedescendant={current ? `${id}-${active}` : undefined}
    placeholder="Search command, type"
    spellcheck="false"
    autocomplete="off"
    onkeydown={keydown}
    data-testid="{id}-search"
  />
</span>
<ul id="{id}-list" role="listbox" aria-label={label} data-testid="{id}-list">
  {#each found as c, i (c.command)}
    <li
      id="{id}-{i}"
      role="option"
      aria-selected={i === active}
      draggable={draggable ? 'true' : undefined}
      ondragstart={(e) => start(e, c.command)}
      ondragend={() => ondrag?.(null)}
      onclick={() => {
        active = i;
        input.focus();
      }}
      ondblclick={() => onchoose(c.command)}
      onkeydown={keydown}
      data-command={c.command}
    >
      <span class="path">{c.command}</span>
      <span class="meta">{commandSummary(c)}</span>
    </li>
  {:else}
    <li class="none" role="option" aria-selected="false" aria-disabled="true">
      {commands.length === 0 ? 'This project declares no commands: config/commands/ holds them.' : 'No command matches.'}
    </li>
  {/each}
</ul>

<style>
  input {
    font-family: var(--font-mono);
    font-size: var(--text-sm);
  }
  ul {
    flex: 1;
    min-height: 0;
    margin: var(--space-2) 0 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }
  li {
    display: grid;
    gap: 0;
    min-height: 1.75rem;
    padding: var(--space-1) var(--space-2);
    border-bottom: 1px solid var(--line);
  }
  li[draggable='true'] {
    cursor: grab;
  }
  li:hover {
    background: var(--hover);
  }
  li[aria-selected='true'] {
    background: var(--accent-wash);
    box-shadow: inset 2px 0 0 var(--accent);
  }
  .path {
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    text-overflow: ellipsis;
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
</style>
