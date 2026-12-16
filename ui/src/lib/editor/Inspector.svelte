<script lang="ts">
  import DiagnosticText from '../DiagnosticText.svelte';
  import type { TagInfo, TagState } from '../types';
  import GeometryFields from './GeometryFields.svelte';
  import { addressLabel, bindings } from './model';
  import type { Operations } from './operations.svelte';
  import { describeNode, same, type EditorStore } from './store.svelte';
  import TagPicker from './TagPicker.svelte';
  import type { ViewState } from './view.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    view: ViewState;
    tags: TagInfo[];
    states: Record<string, TagState | null>;
  }

  let { store, ops, view, tags, states }: Props = $props();

  let picking = $state(false);
  let opener = $state<HTMLButtonElement | null>(null);

  let node = $derived(store.selectedNode);
  let bound = $derived(node?.attributes['data-iron-tag'] ?? null);
  let tagInfo = $derived(bound ? tags.find((t) => t.path === bound) : undefined);
  let refusal = $derived(node ? store.refusals.find((r) => same(r.target, node.path)) : undefined);
  let others = $derived(node ? bindings(node).filter(([n]) => n !== 'data-iron-tag') : []);

  $effect(() => {
    void node;
    picking = false;
  });

  function close(): void {
    picking = false;
    opener?.focus();
  }

  function choose(tag: string): void {
    if (!node) return;
    void store.bind(node.path, tag);
    close();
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
    (region.querySelector<HTMLElement>('button:not(:disabled), input:not(:disabled)') ?? region).focus();
  }
</script>

<aside class="inspector" bind:this={region} aria-label="Inspector" data-region="inspector" tabindex="-1" data-testid="inspector">
  {#if !node && store.selection.length > 1}
    <header>
      <h2 data-testid="inspector-address">{store.selection.length} elements</h2>
      <button type="button" class="quiet" onclick={() => store.deselect()} aria-label="Deselect (Esc)" title="Deselect (Esc)">Deselect</button>
    </header>
    <p class="muted how">{[...new Set(store.selectedNodes.map((n) => n.name))].join(', ')}; a value set here applies to all, in one request</p>
    <GeometryFields {ops} {view} nodes={store.selectedNodes} editable={store.editable} />
  {:else if !node}
    <p class="empty muted">
      {store.mode === 'edit' ? 'Select an element on the page or in the tree, or drag a tag from the left onto an element.' : 'Run mode: switch to Edit to select and bind elements.'}
    </p>
  {:else}
    <header>
      <h2><span class="kind">{node.name}</span> <code class="address" data-testid="inspector-address">{addressLabel(node)}</code></h2>
      <button type="button" class="quiet" onclick={() => store.deselect()} aria-label="Deselect (Esc)" title="Deselect (Esc)">Deselect</button>
    </header>
    <p class="muted how">{node.attributes.id ? 'addressed by its id · F2 renames it' : 'no id: addressed by position · F2 names it'}</p>
    {#if store.isLocked(node.path)}
      <div class="locked" data-testid="inspector-locked">
        <span><strong>Locked</strong> in the editor: it takes part in no change until unlocked.</span>
        <button type="button" onclick={() => store.toggleLocked(lockOwner(node.path))} data-testid="inspector-unlock">Unlock</button>
      </div>
    {/if}

    <h3 class="subheading">Binding</h3>
    <div class="binding" data-testid="binding-row">
      <span class="name">tag {#if tagInfo}<span class="muted">· {tagInfo.type}{tagInfo.unit ? ` · ${tagInfo.unit}` : ''}</span>{/if}</span>
      <button
        type="button"
        bind:this={opener}
        onclick={() => (picking = !picking)}
        disabled={!store.editable || store.isLocked(node.path)}
        aria-expanded={picking}
        aria-label="Bind data-iron-tag of {describeNode(node)}"
        title="Choose the tag, checked before it is written"
        data-testid="bind-control">{bound ? 'Change' : 'Bind'}</button
      >
      <code class="path" class:unbound={!bound} title={bound ?? 'not bound'} data-testid="bound-tag"
        >{#each (bound ?? 'not bound').split('.') as part, i (i)}{#if i > 0}.<wbr />{/if}{part}{/each}</code
      >
    </div>
    {#if picking}
      <TagPicker {store} {node} {tags} {states} onchoose={choose} onclose={close} />
    {/if}
    {#if refusal}
      <div class="banner refusal" role="alert" data-testid="inspector-refusal">
        <p class="title"><code class="fault-text">{refusal.diagnostics[0]?.code ?? 'refused'}</code> <span class="fault-text">not applied</span></p>
        <p class="muted">the {refusal.label}</p>
        {#each refusal.diagnostics as d, i (i)}
          <DiagnosticText {d} compact />
        {:else}
          <p>{refusal.message}</p>
        {/each}
      </div>
    {/if}
    {#if others.length > 0}
      <dl class="pairs">
        {#each others as [name, value] (name)}
          <dt>{name.replace('data-iron-', '')}</dt>
          <dd><code>{value || '""'}</code></dd>
        {/each}
      </dl>
    {/if}

    <GeometryFields {ops} {view} nodes={[node]} editable={store.editable && !store.isLocked(node.path)} />
  {/if}
</aside>

<style>
  .inspector {
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: var(--space-3) var(--space-4);
    overflow-y: auto;
    border-left: 1px solid var(--line);
    background: var(--surface);
    font-size: var(--text-sm);
  }
  .empty {
    padding-top: var(--space-4);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  h2 {
    font-size: var(--text-lg);
    font-weight: 700;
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
  .subheading {
    margin: var(--space-4) 0 var(--space-2);
    font-size: var(--text-xs);
  }
  .binding {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--space-1) var(--space-2);
  }
  .path {
    grid-column: 1 / -1;
    min-height: 1.75rem;
    padding: var(--space-1) var(--space-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    font-size: var(--text-xs);
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  .path.unbound {
    color: var(--muted);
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
  .name {
    color: var(--muted);
  }
  .refusal {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin-top: var(--space-2);
  }
  .pairs {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: var(--space-1) var(--space-3);
    margin: var(--space-3) 0 0;
  }
  .pairs dt {
    color: var(--muted);
  }
  .pairs dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
</style>
