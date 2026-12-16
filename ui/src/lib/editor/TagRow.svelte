<script lang="ts">
  import type { TagInfo, TagState } from '../types';
  import { shared, TAG } from './bindings';
  import type { Operations } from './operations.svelte';
  import RowRefusal from './RowRefusal.svelte';
  import { describeNode, type EditorStore, type Refusal } from './store.svelte';
  import TagPicker from './TagPicker.svelte';
  import type { Node } from './model';

  interface Props {
    store: EditorStore;
    ops: Operations;
    nodes: Node[];
    tags: TagInfo[];
    states: Record<string, TagState | null>;
    editable: boolean;
    refusal: Refusal | undefined;
  }

  let { store, ops, nodes, tags, states, editable, refusal }: Props = $props();

  let act = $derived(ops.bindings.for(nodes.map((n) => n.path)));

  let picking = $state(false);
  let over = $state(false);
  let opener = $state<HTMLButtonElement | null>(null);
  let tag = $derived(shared(nodes, TAG));
  let single = $derived(nodes.length === 1 ? nodes[0] : null);
  let info = $derived(!tag.mixed && tag.value ? tags.find((t) => t.path === tag.value) : undefined);
  let shown = $derived(tag.mixed ? 'mixed' : (tag.value ?? 'not bound'));
  let what = $derived(single ? describeNode(single) : `${nodes.length} elements`);

  $effect(() => {
    void nodes;
    picking = false;
  });

  function close(): void {
    picking = false;
    opener?.focus();
  }

  function choose(path: string): void {
    if (single) void store.bind(single.path, path);
    else void act.bindTag(path);
    close();
  }

  function dragover(e: DragEvent): void {
    if (!store.dragging || !editable) return;
    e.preventDefault();
    e.stopPropagation();
    over = true;
  }

  function dropped(e: DragEvent): void {
    const path = store.dragging;
    over = false;
    if (!path || !editable) return;
    e.preventDefault();
    e.stopPropagation();
    store.dragging = null;
    choose(path);
  }
</script>

<div class="binding" class:over role="group" aria-label="Tag binding" ondragover={dragover} ondragleave={() => (over = false)} ondrop={dropped} data-testid="binding-row">
  <span class="name">tag {#if info}<span class="muted">· {info.type}{info.unit ? ` · ${info.unit}` : ''}</span>{/if}</span>
  <span class="actions">
    {#if tag.value || tag.mixed}
      <button type="button" class="quiet" onclick={() => void act.unbind()} disabled={!editable} title="Remove the tag and every effect that reads it, in one request" data-testid="unbind">Unbind</button>
    {/if}
    <button
      type="button"
      bind:this={opener}
      onclick={() => (picking = !picking)}
      disabled={!editable}
      aria-expanded={picking}
      aria-label="Bind data-iron-tag of {what}"
      title="Choose the tag, checked before it is written"
      data-testid="bind-control">{tag.value || tag.mixed ? 'Change' : 'Bind'}</button
    >
  </span>
  <code class="path" class:unbound={!tag.value} title={shown} data-testid="bound-tag"
    >{#each shown.split('.') as part, i (i)}{#if i > 0}.<wbr />{/if}{part}{/each}</code
  >
  {#if !tag.value && !tag.mixed && nodes.every((n) => n.attributes['data-iron-command'] === undefined)}
    <p class="hint muted" data-testid="bind-hint">Drop a tag here, or highlight one in the tag browser and press Enter.</p>
  {/if}
</div>
{#if picking}
  <TagPicker {store} node={single} {tags} {states} label="Tag for {what}" onchoose={choose} onclose={close} />
{/if}
<RowRefusal {refusal} />

<style>
  .binding {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--space-1) var(--space-2);
    margin: 0 calc(-1 * var(--space-2));
    padding: var(--space-1) var(--space-2);
    border: 1px dashed transparent;
    border-radius: var(--radius-sm);
  }
  .binding.over {
    border: 2px solid var(--text);
  }
  .name {
    color: var(--muted);
  }
  .actions {
    display: flex;
    gap: var(--space-1);
  }
  .quiet {
    background: transparent;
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
  .hint {
    grid-column: 1 / -1;
    font-size: var(--text-xs);
  }
</style>
