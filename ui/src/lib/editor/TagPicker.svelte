<script lang="ts">
  import type { TagInfo, TagState } from '../types';
  import type { Node } from './model';
  import type { EditorStore } from './store.svelte';
  import TagList from './TagList.svelte';

  interface Props {
    store: EditorStore;
    node: Node | null;
    tags: TagInfo[];
    states: Record<string, TagState | null>;
    label: string;
    onchoose: (tag: string) => void;
    onclose: () => void;
  }

  let { store, node, tags, states, label, onchoose, onclose }: Props = $props();

  const SETTLE_MS = 150;

  let candidate = $state<string | null>(null);
  let settled: ReturnType<typeof setTimeout> | null = null;
  let previewed = $derived(node ? store.checkOf(node.path, candidate) : undefined);

  $effect(() => () => {
    if (settled) clearTimeout(settled);
  });

  function highlight(tag: string | null): void {
    candidate = tag;
    if (settled) clearTimeout(settled);
    const at = node?.path;
    if (at && tag && store.editable) settled = setTimeout(() => void store.check(at, tag), SETTLE_MS);
  }
</script>

<div class="picker" data-testid="tag-picker">
  <TagList id="picker" {tags} {states} {label} chooseOnClick autofocus {onchoose} onactive={highlight} onescape={onclose} />
  <p class="preview" aria-live="polite" data-testid="picker-check">
    {#if !candidate}
      &nbsp;
    {:else if !node}
      <span><code>{candidate}</code>: Enter chooses it, checked before it is written</span>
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

<style>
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
</style>
