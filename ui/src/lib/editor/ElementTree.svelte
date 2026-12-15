<script lang="ts">
  import { bindings, flatten, key, label } from './model';
  import { same, type EditorStore } from './store.svelte';

  let { store }: { store: EditorStore } = $props();

  let list: HTMLUListElement;

  export function focus(): void {
    list.focus();
  }

  let rows = $derived(store.root ? flatten(store.root) : []);
  let refused = $derived(new Map(store.refusals.map((r) => [key(r.target), r.diagnostics[0]?.code ?? 'refused'])));
  let at = $derived(Math.max(0, rows.findIndex((n) => same(n.path, store.selected))));

  function move(e: KeyboardEvent): void {
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: rows.length - 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    const row = rows[Math.max(0, Math.min(rows.length - 1, to))];
    if (!row) return;
    store.select(row.path);
    document.getElementById(`element-${key(row.path) || 'root'}`)?.scrollIntoView({ block: 'nearest' });
  }

  function secondary(node: (typeof rows)[number]): string {
    const command = node.attributes['data-iron-command'];
    if (command) return command;
    if (node.attributes['data-iron-quality']) return 'quality';
    const visible = bindings(node).some(([n]) => n.startsWith('data-iron-visible'));
    const animated = bindings(node).find(([n]) => n.startsWith('data-iron-animate'));
    return visible ? 'hidden' : animated ? animated[1] : '';
  }
</script>

<ul
  bind:this={list}
  class="tree"
  role="tree"
  tabindex="0"
  aria-label="Elements of the mimic"
  aria-activedescendant={store.selected ? `element-${key(store.selected) || 'root'}` : undefined}
  onkeydown={move}
  data-testid="element-tree"
>
  {#each rows as node (key(node.path))}
    {@const selected = same(node.path, store.selected)}
    {@const code = refused.get(key(node.path))}
    <li
      id="element-{key(node.path) || 'root'}"
      role="treeitem"
      aria-selected={selected}
      aria-level={node.path.length + 1}
      style="--depth: {node.path.length}"
      onclick={() => store.select(node.path)}
      onkeydown={move}
      data-path={key(node.path)}
    >
      <span class="kind">{node.name}</span>
      <span class="label">{node.attributes.id ? `#${node.attributes.id}` : label(node)}</span>
      <span class="aside">{secondary(node)}</span>
      {#if code}
        <span class="refused" title="refused: {code}">{code}</span>
      {:else if bindings(node).length > 0}
        <svg class="bound" viewBox="0 0 10 10" role="img" aria-label="bound"><rect x="0.5" y="0.5" width="9" height="9" /><rect x="3.5" y="3.5" width="3" height="3" class="dot" /></svg>
      {/if}
    </li>
  {/each}
</ul>

<style>
  .tree {
    margin: 0;
    padding: 0;
    list-style: none;
    overflow-y: auto;
    min-height: 0;
    flex: 1;
  }
  li {
    display: grid;
    grid-template-columns: 3.25rem minmax(0, 1fr) auto minmax(0.7rem, auto);
    align-items: center;
    gap: var(--space-2);
    min-height: 1.75rem;
    padding: 0 var(--space-3) 0 calc(var(--space-3) + var(--depth) * 0.75rem - 4px);
    border-left: 4px solid transparent;
    font-size: var(--text-sm);
    cursor: default;
  }
  li:hover {
    background: var(--surface-2);
  }
  li[aria-selected='true'] {
    border-left-color: var(--text);
    background: var(--surface-2);
    font-weight: 700;
  }
  .kind {
    color: var(--muted);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  .label {
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .aside {
    color: var(--muted);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    font-weight: 400;
  }
  .bound {
    width: 0.7rem;
    height: 0.7rem;
    fill: none;
    stroke: var(--muted);
  }
  .bound .dot {
    fill: var(--muted);
    stroke: none;
  }
  .refused {
    padding: 0 var(--space-1);
    border: 1px dashed var(--fault);
    color: var(--fault);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  .tree:focus-visible {
    outline-offset: -2px;
  }
</style>
