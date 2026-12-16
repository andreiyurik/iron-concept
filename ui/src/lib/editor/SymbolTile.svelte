<script lang="ts">
  import { slotWords } from '../symbols/search';
  import type { SymbolSpec } from '../symbols/manifest';
  import SymbolThumb from './SymbolThumb.svelte';

  interface Props {
    spec: SymbolSpec;
    editable: boolean;
    tabbable: boolean;
    onfocus: () => void;
    onkeydown: (event: KeyboardEvent) => void;
    onplace: () => void;
    ondragstart: (event: DragEvent) => void;
    ondragend: () => void;
  }

  let { spec, editable, tabbable, onfocus, onkeydown, onplace, ondragstart, ondragend }: Props = $props();
</script>

<button
  class="tile k-focusable"
  type="button"
  draggable={editable ? 'true' : undefined}
  tabindex={tabbable ? 0 : -1}
  title="{spec.name}: {slotWords(spec)}"
  aria-label="{spec.name}, {slotWords(spec)}"
  data-symbol={spec.id}
  data-testid="symbol-{spec.id}"
  {onfocus}
  {onkeydown}
  ondblclick={onplace}
  {ondragstart}
  {ondragend}
>
  <span class="art"><SymbolThumb {spec} /></span>
  <span class="name">{spec.short ?? spec.name}</span>
</button>

<style>
  .tile {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    padding: var(--space-2) var(--space-1);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--bg);
    color: var(--text);
    cursor: grab;
  }
  .tile:hover {
    border-color: var(--muted);
    background: var(--hover);
  }
  .tile[tabindex='0']:focus-visible {
    outline-offset: -2px;
  }
  .art {
    display: block;
    width: 3.5rem;
    height: 3.5rem;
  }
  .name {
    display: -webkit-box;
    width: 100%;
    min-height: 2.25em;
    overflow: hidden;
    font-size: var(--text-xs);
    font-weight: var(--weight-regular);
    line-height: 1.25;
    text-align: center;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
</style>
