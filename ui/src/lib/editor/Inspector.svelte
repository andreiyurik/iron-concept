<script lang="ts">
  import Button from '../kit/Button.svelte';
  import IconButton from '../kit/IconButton.svelte';
  import InlineNotice from '../kit/InlineNotice.svelte';
  import PropertyGrid from '../kit/PropertyGrid.svelte';
  import type { CommandDefinition, TagInfo, TagState } from '../types';
  import BindingTable from './BindingTable.svelte';
  import GeometryFields from './GeometryFields.svelte';
  import IdentityGroup from './IdentityGroup.svelte';
  import InstanceSlots from './InstanceSlots.svelte';
  import { recognise } from './recognition';
  import { rowName } from './describe';
  import { addressLabel, bindings, flatten, type Node } from './model';
  import type { Operations } from './operations.svelte';
  import PageProperties from './PageProperties.svelte';
  import type { EditorStore } from './store.svelte';
  import StyleFields from './StyleFields.svelte';
  import type { ViewState } from './view.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    view: ViewState;
    tags: TagInfo[];
    states: Record<string, TagState | null>;
    commands: CommandDefinition[];
  }

  let { store, ops, view, tags, states, commands }: Props = $props();

  let node = $derived(store.selectedNode);
  let nodes = $derived(node ? [node] : store.selectedNodes);
  let locked = $derived(nodes.length > 0 && nodes.every((n) => store.isLocked(n.path)));
  let editable = $derived(store.editable && !locked);
  let inside = $derived(node && node.name === 'g' && bindings(node).length === 0 ? flatten(node).filter((n) => n !== node && bindings(n).length > 0) : []);
  let insideShown = $derived(inside.filter((c) => c.attributes['data-iron-tag'] !== undefined).slice(0, 2));
  let rest = $derived(inside.filter((c) => !insideShown.includes(c)));
  let instance = $derived(node ? recognise(node) : null);
  let title = $derived(nodes.length === 0 ? 'Page' : instance ? `${instance.spec.name} · ${instance.id}` : node ? rowName(node).name : `${nodes.length} elements`);

  function describeBinding(child: Node): string {
    const quality = child.attributes['data-iron-quality'];
    if (quality && !child.attributes['data-iron-tag']) return `shows the quality of ${quality}`;
    if (child.attributes['data-iron-command']) return `sends ${child.attributes['data-iron-command']}`;
    return `reads ${child.attributes['data-iron-tag'] ?? ''}`;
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
    (region.querySelector<HTMLElement>('button:not(:disabled), input:not(:disabled), select:not(:disabled)') ?? region).focus();
  }
</script>

<aside class="inspector" bind:this={region} aria-label="Inspector" data-region="inspector" tabindex="-1" data-testid="inspector">
  <header>
    <h2 title={title} data-testid={nodes.length > 1 ? 'inspector-address' : 'inspector-title'}>{title}</h2>
    {#if nodes.length > 0}<IconButton icon="close" size="sm" label="Deselect" shortcut="Esc" onclick={() => store.deselect()} />{/if}
  </header>
  <div class="scroll">
    <PropertyGrid label="Properties">
      {#if nodes.length === 0}
        <PageProperties {store} {view} />
      {:else}
        <IdentityGroup {store} {ops} {nodes} {editable} />
        {#if locked && node}
          <div class="span" data-testid="inspector-locked">
            <InlineNotice kind="info" title="Locked in the editor">
              It takes part in no change until unlocked.
              <Button size="sm" onclick={() => store.toggleLocked(lockOwner(node.path))} testid="inspector-unlock">Unlock</Button>
            </InlineNotice>
          </div>
        {/if}
        {#if instance}
          <InstanceSlots {store} {ops} {instance} {tags} {states} {commands} {editable} />
        {:else if inside.length > 0}
          {#each insideShown as child (child.path.join('/'))}
            <BindingTable {store} {ops} nodes={[child]} {tags} {states} {commands} {editable} heading="Inside: {child.name} {addressLabel(child)}" onselect={() => store.select(child.path)} />
          {/each}
          {#if rest.length > 0}
            <p class="span also" data-testid="inside-also">
              Also inside:
              {#each rest as child, i (child.path.join('/'))}{#if i > 0}, {/if}<button type="button" class="link" onclick={() => store.select(child.path)}>{child.name} {addressLabel(child)}</button> {describeBinding(child)}{/each}.
            </p>
          {/if}
        {:else}
          <BindingTable {store} {ops} {nodes} {tags} {states} {commands} {editable} />
        {/if}
        <GeometryFields {ops} {view} {nodes} {instance} editable={store.editable && (!node || !store.isLocked(node.path))} />
        {#if !instance}<StyleFields {store} {ops} {nodes} {editable} />{/if}
      {/if}
    </PropertyGrid>
  </div>
</aside>

<style>
  .inspector {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-left: 1px solid var(--line);
    background: var(--surface);
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--control-lg);
    padding: var(--space-1) var(--space-3);
    border-bottom: 1px solid var(--line);
  }
  h2 {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
    line-height: 1.25;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    padding: var(--space-1) var(--space-3) var(--space-4);
    overflow-y: auto;
    scrollbar-gutter: stable;
  }
  .span {
    grid-column: 1 / -1;
    margin: var(--space-1) 0;
  }
  .also {
    color: var(--muted);
    font-size: var(--text-xs);
    line-height: 1.5;
  }
  .link {
    min-height: 0;
    padding: 0;
    border: none;
    background: none;
    color: var(--accent-text);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    text-decoration: underline;
    cursor: pointer;
  }
</style>
