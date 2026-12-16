<script lang="ts">
  import type { RowText } from './describe';
  import Icon from './Icon.svelte';
  import { key, type Node } from './model';

  interface Props {
    node: Node;
    text: RowText;
    selected: boolean;
    hidden: boolean;
    locked: boolean;
    outside: boolean;
    code: string | undefined;
    renaming: boolean;
    renameTitle: string;
    onchoose: (e: MouseEvent) => void;
    onkey: (e: KeyboardEvent) => void;
    onhide: () => void;
    onlock: () => void;
    onrename: (value: string | null) => string | null;
  }

  let { node, text, selected, hidden, locked, outside, code, renaming, renameTitle, onchoose, onkey, onhide, onlock, onrename }: Props = $props();

  let problem = $state('');
  let id = $derived(`element-${key(node.path) || 'root'}`);
  let root = $derived(node.path.length === 0);
  let raw = $derived(node.name === 'path' && node.attributes.d ? `d="${node.attributes.d}"` : null);

  function field(input: HTMLInputElement): void {
    problem = '';
    input.focus();
    input.select();
  }

  function keys(e: KeyboardEvent): void {
    e.stopPropagation();
    if (e.key === 'Enter') {
      e.preventDefault();
      problem = onrename((e.currentTarget as HTMLInputElement).value) ?? '';
    } else if (e.key === 'Escape') {
      e.preventDefault();
      onrename(null);
    }
  }
</script>

<li
  {id}
  role="treeitem"
  aria-selected={selected}
  aria-level={node.path.length + 1}
  aria-label="{node.name} {text.primary}{text.secondary ? ` ${text.secondary}` : ''}{hidden ? ', hidden in the editor' : ''}{locked ? ', locked' : ''}{outside ? ', outside the page' : ''}"
  style="--depth: {node.path.length}"
  class:hidden
  onclick={onchoose}
  onkeydown={onkey}
  data-path={key(node.path)}
>
  <span class="kind">{node.name}</span>
  {#if renaming}
    <span class="rename">
      <input type="text" value={node.attributes.id ?? ''} aria-label="id of {node.name} /{key(node.path)}" title={renameTitle} {@attach field} onkeydown={keys} onblur={() => onrename(null)} data-testid="rename-input" />
      {#if problem}<span class="problem" role="alert" data-testid="rename-problem">{problem}</span>{/if}
    </span>
  {:else}
    <span class="texts" title={raw ?? (text.secondary ? `${text.primary} · ${text.secondary}` : text.primary)}>
      <span class="label" class:id={text.primary.startsWith('#')}>{text.primary}</span>
      <span class="aside">{text.secondary}</span>
    </span>
  {/if}
  <span class="marks">
    {#if outside}<span class="badge dashed outside" title="Outside the viewBox: the operator never sees it">outside</span>{/if}
    {#if code}
      <span class="refused" title="refused: {code}">{code}</span>
    {:else if text.bound}
      <svg class="bound" viewBox="0 0 10 10" role="img" aria-label="bound"><rect x="0.5" y="0.5" width="9" height="9" /><rect x="3.5" y="3.5" width="3" height="3" class="dot" /></svg>
    {/if}
    {#if !root}
      <button type="button" class="toggle" class:on={hidden} aria-pressed={hidden} aria-label="{hidden ? 'Show' : 'Hide'} in the editor (H)" title="{hidden ? 'Show' : 'Hide'} in the editor only, never saved (H)" onclick={(e) => (e.stopPropagation(), onhide())} tabindex="-1" data-testid="hide-toggle"><Icon name={hidden ? 'eye-off' : 'eye'} /></button>
      <button type="button" class="toggle" class:on={locked} aria-pressed={locked} aria-label="{locked ? 'Unlock' : 'Lock'} in the editor (L)" title="{locked ? 'Unlock' : 'Lock'}: a locked element is not picked on the page; editor only, never saved (L)" onclick={(e) => (e.stopPropagation(), onlock())} tabindex="-1" data-testid="lock-toggle"><Icon name={locked ? 'lock' : 'unlock'} /></button>
    {/if}
  </span>
</li>

<style>
  li {
    display: grid;
    grid-template-columns: 3.25rem minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--space-2);
    min-height: 1.75rem;
    padding: 0 var(--space-2) 0 calc(var(--space-3) + var(--depth) * 0.75rem - 4px);
    border-left: 4px solid transparent;
    font-size: var(--text-sm);
    cursor: default;
    user-select: none;
  }
  li:hover {
    background: var(--surface-2);
  }
  li[aria-selected='true'] {
    border-left-color: var(--text);
    background: var(--surface-2);
    font-weight: 700;
  }
  li.hidden .label,
  li.hidden .kind,
  li.hidden .aside {
    opacity: 0.55;
  }
  .kind {
    color: var(--muted);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  .texts {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    min-width: 0;
  }
  .label {
    flex: 1 1 auto;
    min-width: 3rem;
  }
  .aside {
    flex: 0 2 auto;
    min-width: 0;
  }
  .label,
  .aside {
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .label:not(.id) {
    font-family: var(--font-sans);
  }
  .aside {
    color: var(--muted);
    font-weight: 400;
  }
  .marks {
    display: flex;
    align-items: center;
    gap: var(--space-1);
  }
  .outside {
    padding: 0 var(--space-1);
    font-weight: 600;
    letter-spacing: 0;
  }
  .bound {
    width: 0.7rem;
    height: 0.7rem;
    fill: none;
    stroke: var(--muted);
  }
  .bound .dot {
    fill: var(--muted);
    stroke: none;
  }
  .refused {
    padding: 0 var(--space-1);
    border: 1px dashed var(--fault);
    color: var(--fault);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  .toggle {
    display: grid;
    place-items: center;
    width: 1.25rem;
    min-width: 1.25rem;
    height: 1.25rem;
    min-height: 1.25rem;
    padding: 0;
    border-color: transparent;
    background: transparent;
    color: var(--muted);
    visibility: hidden;
  }
  li:hover .toggle,
  li:focus-within .toggle,
  .toggle.on {
    visibility: visible;
  }
  .toggle:not(.on) {
    display: none;
  }
  li:hover .toggle {
    display: grid;
  }
  .toggle.on {
    color: var(--text);
  }
  .rename {
    display: flex;
    flex-direction: column;
    min-width: 0;
    grid-column: span 2;
  }
  .rename input {
    min-height: 1.5rem;
    padding: 0 var(--space-1);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  .problem {
    color: var(--fault);
    font-size: var(--text-xs);
    font-weight: 400;
    white-space: normal;
  }
  @media (pointer: coarse) {
    li {
      min-height: 2.75rem;
    }
    .toggle,
    .toggle:not(.on) {
      display: grid;
      width: 2.75rem;
      height: 2.75rem;
      visibility: visible;
    }
  }
</style>
