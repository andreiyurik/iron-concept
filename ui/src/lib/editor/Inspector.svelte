<script lang="ts">
  import DiagnosticText from '../DiagnosticText.svelte';
  import type { TagInfo, TagState } from '../types';
  import { addressLabel, bindings, geometry } from './model';
  import { describeNode, same, type EditorStore } from './store.svelte';
  import TagList from './TagList.svelte';

  interface Props {
    store: EditorStore;
    tags: TagInfo[];
    states: Record<string, TagState | null>;
  }

  let { store, tags, states }: Props = $props();

  let picking = $state(false);
  let candidate = $state<string | null>(null);
  let opener = $state<HTMLButtonElement | null>(null);
  let settled: ReturnType<typeof setTimeout> | null = null;

  let node = $derived(store.selectedNode);
  let bound = $derived(node?.attributes['data-iron-tag'] ?? null);
  let tagInfo = $derived(bound ? tags.find((t) => t.path === bound) : undefined);
  let refusal = $derived(node ? store.refusals.find((r) => same(r.target, node.path)) : undefined);
  let others = $derived(node ? bindings(node).filter(([n]) => n !== 'data-iron-tag') : []);
  let previewed = $derived(picking && node ? store.checkOf(node.path, candidate) : undefined);

  $effect(() => {
    void node;
    picking = false;
  });

  $effect(() => () => {
    if (settled) clearTimeout(settled);
  });

  function highlight(tag: string | null): void {
    candidate = tag;
    if (settled) clearTimeout(settled);
    const at = node?.path;
    if (!tag || !at || !store.editable) return;
    settled = setTimeout(() => void store.check(at, tag), 150);
  }

  function close(): void {
    picking = false;
    opener?.focus();
  }

  function choose(tag: string): void {
    if (!node) return;
    void store.bind(node.path, tag);
    close();
  }
</script>

<aside class="inspector" aria-label="Inspector" data-region="inspector" tabindex="-1" data-testid="inspector">
  {#if !node}
    <p class="empty muted">
      {store.mode === 'edit' ? 'Select an element on the page or in the tree, or drag a tag from the left onto an element.' : 'Run mode: switch to Edit to select and bind elements.'}
    </p>
  {:else}
    <header>
      <h2><span class="kind">{node.name}</span> <code class="address" data-testid="inspector-address">{addressLabel(node)}</code></h2>
      <button type="button" class="quiet" onclick={() => store.deselect()} aria-label="Deselect (Esc)" title="Deselect (Esc)">Deselect</button>
    </header>
    <p class="muted how">{node.attributes.id ? 'addressed by its id' : 'no id: addressed by position'}</p>

    <h3 class="subheading">Binding</h3>
    <div class="row" data-testid="binding-row">
      <span class="name">tag</span>
      <span class="value" data-testid="bound-tag">
        <code>{bound ?? 'not bound'}</code>
        {#if tagInfo}<span class="muted">{tagInfo.type}</span>{/if}
      </span>
      <button
        type="button"
        bind:this={opener}
        onclick={() => (picking = !picking)}
        disabled={!store.editable}
        aria-expanded={picking}
        aria-label="Bind data-iron-tag of {describeNode(node)}"
        title="Choose the tag, checked before it is written"
        data-testid="bind-control">{bound ? 'Change' : 'Bind'}</button
      >
    </div>
    {#if picking}
      <div class="picker" data-testid="tag-picker">
        <TagList
          id="picker"
          {tags}
          {states}
          label="Tag for {describeNode(node)}"
          chooseOnClick
          autofocus
          onchoose={choose}
          onactive={highlight}
          onescape={close}
        />
        <p class="preview" aria-live="polite" data-testid="picker-check">
          {#if !candidate}
            &nbsp;
          {:else if !previewed || previewed.state === 'checking'}
            <span class="muted">checking <code>{candidate}</code>…</span>
          {:else if previewed.state === 'fits'}
            <span><code>{candidate}</code> fits: Enter binds it</span>
          {:else if previewed.state === 'refused'}
            <span class="fault-text">{previewed.diagnostics[0]?.code ?? 'refused'}</span>
            {previewed.diagnostics[0]?.message ?? previewed.message}
          {:else}
            <span class="muted">not checked: {previewed.message}</span>
          {/if}
        </p>
      </div>
    {/if}
    {#if refusal}
      <div class="refusal" role="alert" data-testid="inspector-refusal">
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

    {#if geometry(node).length > 0}
      <h3 class="subheading">Geometry</h3>
      <dl class="pairs geometry" data-testid="geometry">
        {#each geometry(node) as [name, value] (name)}
          <dt>{name}</dt>
          <dd><code>{value}</code></dd>
        {/each}
      </dl>
      {#if store.editable}<p class="muted hint">Drag it on the page, or arrow keys (Shift: 10).</p>{/if}
    {/if}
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
  .row {
    display: grid;
    grid-template-columns: 2.5rem minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--space-2);
  }
  .name {
    color: var(--muted);
  }
  .value {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    min-height: 1.75rem;
    padding: 0 var(--space-2);
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
  }
  .value code {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .picker {
    display: flex;
    flex-direction: column;
    max-height: 18rem;
    margin-top: var(--space-2);
    padding: var(--space-2);
    border: 1px solid var(--text);
    border-radius: var(--radius-sm);
    background: var(--surface);
  }
  .preview {
    min-height: 2.25rem;
    padding-top: var(--space-2);
    border-top: 1px solid var(--line);
    font-size: var(--text-sm);
  }
  .refusal {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin-top: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-left: 4px solid var(--fault);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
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
  .geometry {
    grid-template-columns: repeat(2, auto minmax(0, 1fr));
    margin-top: 0;
  }
  .hint {
    margin-top: var(--space-2);
    font-size: var(--text-xs);
  }
</style>
