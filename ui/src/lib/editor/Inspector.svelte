<script lang="ts">
  import type { CommandDefinition, TagInfo, TagState } from '../types';
  import BindingTable from './BindingTable.svelte';
  import GeometryFields from './GeometryFields.svelte';
  import { addressLabel, bindings, flatten, type Node } from './model';
  import type { Operations } from './operations.svelte';
  import type { EditorStore } from './store.svelte';
  import StyleFields from './StyleFields.svelte';
  import type { ViewState } from './view.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    view: ViewState;
    tags: TagInfo[];
    states: Record<string, TagState | null>;
    commands: CommandDefinition[];
  }

  let { store, ops, view, tags, states, commands }: Props = $props();

  let node = $derived(store.selectedNode);
  let nodes = $derived(node ? [node] : store.selectedNodes);
  let locked = $derived(nodes.length > 0 && nodes.every((n) => store.isLocked(n.path)));
  let editable = $derived(store.editable && !locked);
  let inside = $derived(node && node.name === 'g' && bindings(node).length === 0 ? flatten(node).filter((n) => n !== node && bindings(n).length > 0) : []);

  let insideShown = $derived(inside.filter((c) => c.attributes['data-iron-tag'] !== undefined).slice(0, 2));
  let rest = $derived(inside.filter((c) => !insideShown.includes(c)));

  function describeBinding(child: Node): string {
    const quality = child.attributes['data-iron-quality'];
    if (quality && !child.attributes['data-iron-tag']) return `shows the quality of ${quality}`;
    if (child.attributes['data-iron-command']) return `sends ${child.attributes['data-iron-command']}`;
    return `reads ${child.attributes['data-iron-tag'] ?? ''}`;
  }
  let region: HTMLElement;

  function lockOwner(path: number[]): number[] {
    for (let n = 1; n <= path.length; n++) if (store.locked.has(path.slice(0, n).join('/'))) return path.slice(0, n);
    return path;
  }

  export function element(): HTMLElement {
    return region;
  }

  export function focus(): void {
    (region.querySelector<HTMLElement>('button:not(:disabled), input:not(:disabled), select:not(:disabled)') ?? region).focus();
  }
</script>

<aside class="inspector" bind:this={region} aria-label="Inspector" data-region="inspector" tabindex="-1" data-testid="inspector">
  {#if nodes.length === 0}
    <div class="empty" data-testid="inspector-empty">
      {#if store.mode !== 'edit'}
        <p class="muted">Run mode: switch to Edit (Ctrl+Enter) to select and bind elements.</p>
      {:else if store.root && store.root.children.every((c) => c.name === 'title' || c.name === 'desc')}
        <h2>An empty page</h2>
        <p class="muted">Drag a tag from the left onto the page: it becomes a finished value text or state indicator, bound and labelled. Or press Enter on a tag in the browser to place it in the middle.</p>
        <p class="muted">Insert adds a text, a rectangle, an ellipse, or a line; a command dropped on the page becomes its button.</p>
      {:else}
        <p class="muted">Select an element on the page or in the tree to see its bindings, or drag a tag from the left onto an element to bind it, onto empty page to place a new one.</p>
      {/if}
    </div>
  {:else}
    <header>
      {#if node}
        <h2><span class="kind">{node.name}</span> <code class="address" data-testid="inspector-address">{addressLabel(node)}</code></h2>
      {:else}
        <h2 data-testid="inspector-address">{nodes.length} elements</h2>
      {/if}
      <button type="button" class="quiet" onclick={() => store.deselect()} aria-label="Deselect (Esc)" title="Deselect (Esc)">Deselect</button>
    </header>
    <p class="muted how">
      {#if node}{node.attributes.id ? 'addressed by its id · F2 renames it' : 'no id: addressed by position · F2 names it'}{:else}{[...new Set(nodes.map((n) => n.name))].join(', ')}; a value set here applies to all, in one request{/if}
    </p>
    {#if locked && node}
      <div class="locked" data-testid="inspector-locked">
        <span><strong>Locked</strong> in the editor: it takes part in no change until unlocked.</span>
        <button type="button" onclick={() => store.toggleLocked(lockOwner(node.path))} data-testid="inspector-unlock">Unlock</button>
      </div>
    {/if}
    {#if inside.length > 0}
      {#each insideShown as child (child.path.join('/'))}
        <BindingTable {store} {ops} nodes={[child]} {tags} {states} {commands} {editable} heading="Inside: {child.name} {addressLabel(child)}" onselect={() => store.select(child.path)} />
      {/each}
      {#if rest.length > 0}
        <p class="muted also" data-testid="inside-also">
          Also inside:
          {#each rest as child, i (child.path.join('/'))}{#if i > 0}, {/if}<button type="button" class="link" onclick={() => store.select(child.path)}>{child.name} {addressLabel(child)}</button> {describeBinding(child)}{/each}.
        </p>
      {/if}
    {:else}
      <BindingTable {store} {ops} {nodes} {tags} {states} {commands} {editable} />
    {/if}
    <StyleFields {store} {ops} {nodes} {editable} />
    <GeometryFields {ops} {view} {nodes} editable={store.editable && (!node || !store.isLocked(node.path))} />
  {/if}
</aside>

<style>
  .inspector {
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: var(--space-3) var(--space-4) var(--space-5);
    overflow-y: auto;
    border-left: 1px solid var(--line);
    background: var(--surface);
    font-size: var(--text-sm);
    scrollbar-gutter: stable;
  }
  .empty {
    display: grid;
    gap: var(--space-2);
    padding-top: var(--space-4);
  }
  .empty h2 {
    font-size: var(--text-lg);
  }
  header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--space-2);
  }
  h2 {
    min-width: 0;
    font-size: var(--text-lg);
    font-weight: 700;
    overflow-wrap: anywhere;
  }
  header button {
    flex: none;
  }
  .address {
    color: var(--muted);
    font-weight: 400;
  }
  .how {
    margin-top: var(--space-1);
  }
  .quiet {
    background: transparent;
  }
  .locked {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    margin-top: var(--space-2);
    padding: var(--space-2);
    border: 1px dashed var(--muted);
    border-radius: var(--radius-sm);
    font-size: var(--text-xs);
  }
  .also {
    margin-top: var(--space-3);
    font-size: var(--text-xs);
    line-height: 1.5;
  }
  .link {
    min-height: 0;
    padding: 0;
    border: none;
    background: none;
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    font-weight: 600;
    text-decoration: underline;
  }
  :global(.inspector .binding-heading) {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  :global(.inspector .select-inside) {
    min-height: 1.5rem;
    padding: 0 var(--space-2);
    background: transparent;
    font-size: var(--text-xs);
    letter-spacing: 0;
    text-transform: none;
  }
  :global(.inspector .subheading) {
    margin: var(--space-4) 0 var(--space-2);
    font-size: var(--text-xs);
  }
</style>
