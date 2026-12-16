<script lang="ts">
  import Icon from '../kit/Icon.svelte';
  import KitTreeRow from '../kit/TreeRow.svelte';
  import Badge from '../kit/Badge.svelte';
  import { binding, rowName } from './describe';
  import { key, type Node } from './model';

  interface Props {
    node: Node;
    selected: boolean;
    hidden: boolean;
    locked: boolean;
    outside: boolean;
    code: string | undefined;
    renaming: boolean;
    renameTitle: string;
    expanded: boolean | undefined;
    onchoose: (e: MouseEvent | KeyboardEvent) => void;
    ontoggle: () => void;
    onhide: () => void;
    onlock: () => void;
    onrename: (value: string | null) => string | null;
  }

  let { node, selected, hidden, locked, outside, code, renaming, renameTitle, expanded, onchoose, ontoggle, onhide, onlock, onrename }: Props = $props();

  let problem = $state('');
  let described = $derived(rowName(node));
  let bound = $derived(binding(node));
  let root = $derived(node.path.length === 0);
  let label = $derived(`${node.name} ${described.name}${bound ? `, bound to ${bound.full}` : ''}${hidden ? ', hidden in the editor' : ''}${locked ? ', locked' : ''}${outside ? ', outside the page' : ''}`);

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

{#snippet body()}
  {#if renaming}
    <span class="rename">
      <span class="k-field" data-size="sm" aria-invalid={problem ? 'true' : undefined}>
        <input class="k-input mono" type="text" value={node.attributes.id ?? ''} aria-label="id of {node.name} /{key(node.path)}" title={renameTitle} {@attach field} onkeydown={keys} onblur={() => onrename(null)} data-testid="rename-input" />
      </span>
      {#if problem}<span class="problem" role="alert" data-testid="rename-problem">{problem}</span>{/if}
    </span>
  {:else}
    <span class="label" class:mono={described.mono}>{described.name}</span>
  {/if}
{/snippet}

{#snippet trailing()}
  {#if outside}<Badge>outside</Badge>{/if}
  {#if code}
    <span class="refused" data-diagnostic title="refused: {code}"><Icon name="warning-filled" size="sm" />{code}</span>
  {:else if bound}
    <span class="bound" title={bound.full} data-testid="bound-badge"><Badge>{bound.last}</Badge></span>
  {/if}
  {#if !root}
    <span class="toggles">
      <button type="button" class="k-btn toggle" data-variant="ghost" data-size="sm" class:on={hidden} aria-pressed={hidden} aria-label="{hidden ? 'Show' : 'Hide'} in the editor (H)" title="{hidden ? 'Show' : 'Hide'} in the editor only, never saved (H)" onclick={(e) => (e.stopPropagation(), onhide())} tabindex="-1" data-testid="hide-toggle"><Icon name={hidden ? 'eye-off' : 'eye'} size="sm" /></button>
      <button type="button" class="k-btn toggle" data-variant="ghost" data-size="sm" class:on={locked} aria-pressed={locked} aria-label="{locked ? 'Unlock' : 'Lock'} in the editor (L)" title="{locked ? 'Unlock' : 'Lock'}: a locked element is not picked on the page; editor only, never saved (L)" onclick={(e) => (e.stopPropagation(), onlock())} tabindex="-1" data-testid="lock-toggle"><Icon name={locked ? 'lock' : 'unlock'} size="sm" /></button>
    </span>
  {/if}
  <span class="kind">{node.name}</span>
{/snippet}

<KitTreeRow
  managed
  {label}
  {body}
  {trailing}
  {selected}
  {expanded}
  muted={hidden}
  depth={node.path.length}
  id="element-{key(node.path) || 'root'}"
  attrs={{ 'data-path': key(node.path) }}
  onselect={onchoose}
  {ontoggle}
/>

<style>
  .label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mono {
    font-family: var(--font-mono);
    font-size: var(--text-sm);
  }
  .bound {
    display: inline-flex;
    min-width: 0;
    overflow: hidden;
  }
  .kind {
    color: var(--muted);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  .refused {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    color: var(--fault);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  .toggles {
    display: none;
    gap: 0;
  }
  .toggle {
    padding: 0;
  }
  .toggle:not(.on) {
    display: none;
  }
  .toggle.on {
    color: var(--text);
  }
  .rename {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .problem {
    color: var(--fault);
    font-size: var(--text-xs);
    white-space: normal;
  }
  :global([role='treeitem']:hover) .toggles,
  :global([role='treeitem']:focus-within) .toggles {
    display: inline-flex;
  }
  :global([role='treeitem']:hover) .toggle:not(.on) {
    display: inline-flex;
  }
  :global([role='treeitem']:hover) .kind {
    display: none;
  }
  .toggles:has(.on) {
    display: inline-flex;
  }
  @media (pointer: coarse) {
    .toggles,
    .toggle:not(.on) {
      display: inline-flex;
    }
    .toggle.k-btn {
      --k-height: 2.75rem;
    }
  }
</style>
