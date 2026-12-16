<script lang="ts">
  import type { Action } from './actions.svelte';
  import { intersects } from './geometry';
  import type { ActionId } from './keys';
  import { drawn, flatten, key, type Node } from './model';
  import type { Operations } from './operations.svelte';
  import { samePath, toggled } from './selection';
  import type { EditorStore } from './store.svelte';
  import TreeRow from './TreeRow.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    actions: Map<ActionId, Action>;
    renaming: number[] | null;
  }

  let { store, ops, actions, renaming = $bindable() }: Props = $props();

  let list: HTMLDivElement;

  export function focus(): void {
    list.focus();
  }

  let collapsed = $state.raw(new Set<string>());
  let all = $derived(store.root ? flatten(store.root) : []);
  let rows = $derived(all.filter((n) => !n.path.slice(0, -1).some((_, i) => collapsed.has(key(n.path.slice(0, i + 1))))));
  const expandable = (n: Node) => n.path.length > 0 && n.children.some(drawn);

  function toggle(n: Node): void {
    const next = new Set(collapsed);
    if (!next.delete(key(n.path))) next.add(key(n.path));
    collapsed = next;
  }

  $effect(() => {
    const path = store.selection.at(-1);
    if (!path || path.length < 2) return;
    const hidden = path.slice(0, -1).map((_, i) => key(path.slice(0, i + 1))).filter((k) => collapsed.has(k));
    if (hidden.length === 0) return;
    const next = new Set(collapsed);
    hidden.forEach((k) => next.delete(k));
    collapsed = next;
  });
  let refused = $derived(new Map(store.refusals.map((r) => [key(r.target), r.diagnostics[0]?.code ?? 'refused'])));
  let last = $derived(store.selection.at(-1) ?? null);
  let at = $derived(Math.max(0, rows.findIndex((n) => last !== null && samePath(n.path, last))));
  let outside = $derived.by(() => {
    const page = ops.view.page;
    const away = (n: Node) => {
      const box = n.path.length > 0 ? store.measures?.box(n.path) : undefined;
      return box !== undefined && !intersects(box, page);
    };
    return new Set(rows.filter(away).map((n) => key(n.path)));
  });

  $effect(() => {
    const path = store.selection.at(-1);
    if (path) document.getElementById(`element-${key(path) || 'root'}`)?.scrollIntoView({ block: 'nearest' });
  });

  function choose(row: Node, e: MouseEvent | KeyboardEvent): void {
    if (row.path.length === 0) {
      store.deselect();
      return;
    }
    if (e.shiftKey || e.ctrlKey || e.metaKey) store.selectMany(toggled(store.selection, row.path));
    else store.select(row.path);
    ops.reveal(row.path);
  }

  function move(e: KeyboardEvent): void {
    if (renaming) return;
    const current = rows[at];
    if (current && expandable(current) && ((e.key === 'ArrowLeft' && !collapsed.has(key(current.path))) || (e.key === 'ArrowRight' && collapsed.has(key(current.path))))) {
      e.preventDefault();
      toggle(current);
      return;
    }
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: rows.length - 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    const row = rows[Math.max(0, Math.min(rows.length - 1, to))];
    if (!row) return;
    if (e.shiftKey && e.key.startsWith('Arrow') && row.path.length > 0) extend(row);
    else choose(row, new KeyboardEvent('keydown'));
  }

  function extend(row: Node): void {
    const kept = store.selection.filter((p) => !samePath(p, row.path));
    const leaving = store.selection.some((p) => samePath(p, row.path)) && last ? kept.filter((p) => !samePath(p, last)) : kept;
    store.selectMany([...leaving, row.path]);
    ops.reveal(row.path);
  }

  function rename(path: number[], value: string | null): string | null {
    if (value === null) {
      renaming = null;
      list.focus();
      return null;
    }
    const problem = ops.rename(path, value);
    if (!problem) {
      renaming = null;
      list.focus();
    }
    return problem;
  }
</script>

<div
  bind:this={list}
  class="tree"
  role="tree"
  tabindex="0"
  aria-label="Elements of the mimic"
  aria-multiselectable="true"
  aria-activedescendant={last ? `element-${key(last) || 'root'}` : undefined}
  onkeydown={move}
  data-testid="element-tree"
>
  {#each rows as node (key(node.path))}
    <TreeRow
      {node}
      selected={store.isSelected(node.path)}
      hidden={store.hidden.has(key(node.path))}
      locked={store.locked.has(key(node.path))}
      outside={outside.has(key(node.path))}
      code={refused.get(key(node.path))}
      renaming={renaming !== null && samePath(renaming, node.path)}
      renameTitle={actions.get('rename')?.title ?? ''}
      onchoose={(e) => choose(node, e)}
      expanded={expandable(node) ? !collapsed.has(key(node.path)) : undefined}
      ontoggle={() => toggle(node)}
      onhide={() => store.toggleHidden(node.path)}
      onlock={() => store.toggleLocked(node.path)}
      onrename={(value) => rename(node.path, value)}
    />
  {/each}
</div>

<style>
  .tree {
    padding: var(--space-1) var(--space-2);
    overflow-y: auto;
    min-height: 0;
    flex: 1;
  }
  .tree:focus-visible {
    outline-offset: -2px;
  }
</style>
