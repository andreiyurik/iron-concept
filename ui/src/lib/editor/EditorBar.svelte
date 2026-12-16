<script lang="ts">
  import { untrack } from 'svelte';
  import Badge from '../kit/Badge.svelte';
  import Button from '../kit/Button.svelte';
  import Divider from '../kit/Divider.svelte';
  import Icon from '../kit/Icon.svelte';
  import IconButton from '../kit/IconButton.svelte';
  import SegmentedControl from '../kit/SegmentedControl.svelte';
  import Tooltip from '../kit/Tooltip.svelte';
  import { href } from '../route.svelte';
  import { KEYS } from './keys';
  import type { EditorStore, Mode } from './store.svelte';

  interface Props {
    store: EditorStore;
    simulated: boolean;
    changes: boolean;
    help: boolean;
  }

  let { store, simulated, changes = $bindable(), help = $bindable() }: Props = $props();

  const MODES = [
    { id: 'edit', label: 'Edit' },
    { id: 'run', label: 'Run' },
  ];

  let undoing = $derived(store.undoStack.at(-1));
  let redoing = $derived(store.redoStack.at(-1));
  let mode = $state<string>(untrack(() => store.mode));
  let text = $derived(store.readOnly || store.status);
  let refused = $derived(store.refusals.length);

  $effect(() => {
    mode = store.mode;
  });

  let region: HTMLElement;
  const backTip = $props.id();

  export function element(): HTMLElement {
    return region;
  }

  export function focus(): void {
    (region.querySelector<HTMLElement>('button:not(:disabled), a[href]') ?? region).focus();
  }
</script>

<div class="bar" bind:this={region} role="group" aria-label="Editor" data-region="bar" tabindex="-1" data-testid="editor-bar">
  <Tooltip label="Back to the Mimics screen" id={backTip}>
    <a class="k-btn back" data-variant="ghost" data-size="md" href={href('mimics', store.name)} aria-label="Back to the Mimics screen" aria-describedby={backTip}><Icon name="arrow-left" /></a>
  </Tooltip>
  <h1>{store.name}</h1>
  <SegmentedControl label="Mode (Ctrl+Enter toggles)" size="md" options={MODES} bind:value={mode} testid="mode" onchange={(id) => store.setMode(id as Mode)} />
  {#if simulated}<span title="Values come from the iron dev simulator" data-testid="simulated"><Badge>Simulated</Badge></span>{/if}
  {#if store.readOnly}<span data-testid="read-only"><Badge tone="inverted">Read-only</Badge></span>{/if}
  <Divider vertical />
  <IconButton icon="undo" size="md" label={undoing ? `Undo the ${undoing.label}` : 'Nothing to undo'} shortcut={KEYS.undo} disabled={!undoing || !store.editable} testid="undo" onclick={() => void store.undo()} />
  <IconButton icon="redo" size="md" label={redoing ? `Redo the ${redoing.label}` : 'Nothing to redo'} shortcut={KEYS.redo} disabled={!redoing || !store.editable} testid="redo" onclick={() => void store.redo()} />
  <span class="spacer"></span>
  {#if refused > 0}
    <span class="refused" data-diagnostic><Icon name="warning-filled" size="sm" />{refused} refused {refused === 1 ? 'edit' : 'edits'}</span>
  {/if}
  <p class="status" role="status" title={text} data-testid="write-status" data-writing={store.busy}>{text}</p>
  <Button variant="ghost" size="md" icon="pen" pressed={changes} onclick={() => (changes = !changes)} testid="changes-toggle">Changes <Badge tone={store.undoStack.length > 0 ? 'inverted' : 'neutral'}><span data-testid="changes-steps-count">{store.undoStack.length}</span></Badge></Button>
  <IconButton icon="help" size="md" label="Keyboard shortcuts" shortcut="?" pressed={help} testid="help" onclick={() => (help = !help)} />
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 3rem;
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--line);
    background: var(--surface);
  }
  .back {
    text-decoration: none;
  }
  h1 {
    max-width: 16rem;
    margin: 0 var(--space-2) 0 var(--space-1);
    overflow: hidden;
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .spacer {
    flex: 1;
  }
  .status {
    min-width: 0;
    margin-right: var(--space-2);
    overflow: hidden;
    color: var(--muted);
    font-size: var(--type-body);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .refused {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    color: var(--fault);
    font-size: var(--type-body);
    font-weight: var(--weight-semibold);
    white-space: nowrap;
  }
</style>
