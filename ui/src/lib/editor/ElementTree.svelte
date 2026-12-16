<script lang="ts">
  import type { Action } from './actions.svelte';
  import { rowText } from './describe';
  import { intersects } from './geometry';
  import type { ActionId } from './keys';
  import { flatten, key, type Node } from './model';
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

  let list: HTMLUListElement;

  export function focus(): void {
    list.focus();
  }

  let rows = $derived(store.root ? flatten(store.root) : []);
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

<ul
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
      text={rowText(node)}
      selected={store.isSelected(node.path)}
      hidden={store.hidden.has(key(node.path))}
      locked={store.locked.has(key(node.path))}
      outside={outside.has(key(node.path))}
      code={refused.get(key(node.path))}
      renaming={renaming !== null && samePath(renaming, node.path)}
      renameTitle={actions.get('rename')?.title ?? ''}
      onchoose={(e) => choose(node, e)}
      onkey={move}
      onhide={() => store.toggleHidden(node.path)}
      onlock={() => store.toggleLocked(node.path)}
      onrename={(value) => rename(node.path, value)}
    />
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
  .tree:focus-visible {
    outline-offset: -2px;
  }
</style>
