<script lang="ts">
  import { untrack } from 'svelte';
  import Button from '../kit/Button.svelte';
  import Divider from '../kit/Divider.svelte';
  import IconButton from '../kit/IconButton.svelte';
  import Select from '../kit/Select.svelte';
  import Tooltip from '../kit/Tooltip.svelte';
  import type { Action } from './actions.svelte';
  import ActionButton from './ActionButton.svelte';
  import type { ActionId } from './keys';
  import type { EditorStore } from './store.svelte';
  import { GRID_STEPS, type ViewState } from './view.svelte';

  interface Props {
    store: EditorStore;
    view: ViewState;
    actions: Map<ActionId, Action>;
    editing: boolean;
  }

  let { store, view, actions, editing }: Props = $props();

  const STEPS = GRID_STEPS.map((step) => ({ id: String(step), label: String(step) }));
  const actualTip = $props.id();
  let actual = $derived(actions.get('zoom-actual'));
  let step = $state(untrack(() => String(view.step)));

  $effect(() => {
    step = String(view.step);
  });
</script>

<div class="view" role="group" aria-label="View">
  {#if editing}
    <IconButton
      icon="marks"
      label="Show binding marks"
      hint="Outline the elements that are bound to nothing. A small mark on an element's corner means it is bound; a dashed outline with its code means an edit was refused."
      pressed={view.marks}
      testid="show-unbound"
      onclick={() => (view.marks = !view.marks)}
    />
    <Divider vertical />
    <ActionButton action={actions.get('grid')} icon="grid" {store} pressed={view.grid} />
    <Select label="Grid step" size="md" options={STEPS} bind:value={step} disabled={!view.grid} testid="grid-step" onchange={(v) => view.setStep(Number(v))} />
    <Divider vertical />
  {/if}
  <ActionButton action={actions.get('zoom-out')} icon="zoom-out" {store} />
  <output class="zoom" aria-label="Zoom" title="Zoom: 100 % is one user unit per CSS pixel" data-testid="zoom-readout">{view.readout}</output>
  <ActionButton action={actions.get('zoom-in')} icon="zoom-in" {store} />
  <ActionButton action={actions.get('zoom-fit')} icon="zoom-fit" {store} pressed={view.fitted} />
  <Tooltip label={actual?.label ?? ''} shortcut={actual?.key} id={actualTip}>
    <Button variant="ghost" size="md" testid="action-zoom-actual" onclick={() => view.actual()}>1:1</Button>
  </Tooltip>
</div>

<style>
  .view {
    display: flex;
    align-items: center;
    gap: var(--space-0);
  }
  .zoom {
    min-width: 3rem;
    font-size: var(--type-body);
    font-weight: var(--weight-semibold);
    text-align: center;
  }
</style>
