<script lang="ts">
  import Divider from '../kit/Divider.svelte';
  import type { Action } from './actions.svelte';
  import ActionButton from './ActionButton.svelte';
  import ArrangeMenus from './ArrangeMenus.svelte';
  import InsertTools from './InsertTools.svelte';
  import type { ActionId } from './keys';
  import type { Operations } from './operations.svelte';
  import type { EditorStore } from './store.svelte';
  import ViewTools from './ViewTools.svelte';
  import type { ViewState } from './view.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    view: ViewState;
    actions: Map<ActionId, Action>;
  }

  let { store, ops, view, actions }: Props = $props();

  let editing = $derived(store.mode === 'edit');
</script>

<div class="toolbar" role="group" aria-label="Canvas tools" data-testid="page-toolbar">
  {#if editing}
    <InsertTools {store} {ops} {view} />
    <Divider vertical />
    <ArrangeMenus {store} {ops} {actions} />
    <Divider vertical />
    <div class="group" role="group" aria-label="Edit">
      <ActionButton action={actions.get('duplicate')} icon="duplicate" {store} />
      <ActionButton action={actions.get('delete')} icon="delete" {store} />
      <ActionButton action={actions.get('menu')} icon="more-menu" {store} />
    </div>
  {:else}
    <span class="run">Run: the page behaves as the operator's; a command asks for confirmation.</span>
  {/if}
  <span class="spacer"></span>
  <ViewTools {store} {view} {actions} {editing} />
</div>

<style>
  .toolbar {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    min-height: 2.75rem;
    padding: var(--space-1) var(--space-4);
    border-bottom: 1px solid var(--line);
    background: var(--surface);
  }
  .group {
    display: flex;
    gap: var(--space-0);
  }
  .spacer {
    flex: 1;
  }
  .run {
    color: var(--muted);
    font-size: var(--type-body);
  }
</style>
