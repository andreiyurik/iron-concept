<script lang="ts">
  import Button from '../kit/Button.svelte';
  import PropertyGroup from '../kit/PropertyGroup.svelte';
  import { usable } from '../mimic';
  import type { CommandDefinition, TagInfo, TagState } from '../types';
  import { additionChanges, COMMAND, isBool, offeredToAll, present, QUALITY, removalChanges, shared, TAG, type Effect } from './bindings';
  import ColorRows from './ColorRows.svelte';
  import CommandRows from './CommandRows.svelte';
  import FillRows from './FillRows.svelte';
  import FormatRows from './FormatRows.svelte';
  import { groups } from './groups.svelte';
  import type { Node } from './model';
  import type { Operations } from './operations.svelte';
  import RemoveButton from './RemoveButton.svelte';
  import RowRefusal from './RowRefusal.svelte';
  import { same, type EditorStore } from './store.svelte';
  import SwitchRows from './SwitchRows.svelte';
  import TagPicker from './TagPicker.svelte';
  import TagRow from './TagRow.svelte';
  import './bindings.css';

  interface Props {
    store: EditorStore;
    ops: Operations;
    nodes: Node[];
    tags: TagInfo[];
    states: Record<string, TagState | null>;
    commands: CommandDefinition[];
    editable: boolean;
    heading?: string;
    onselect?: () => void;
  }

  let { store, ops, nodes, tags, states, commands, editable, heading = 'Binding', onselect }: Props = $props();

  let act = $derived(ops.bindings.for(nodes.map((n) => n.path)));

  const LABELS: Record<Effect, string> = { format: 'format', class: 'class', animate: 'animate', visible: 'visible', fill: 'fill', 'color-map': 'colour', quality: 'quality', command: 'command' };

  let tag = $derived(shared(nodes, TAG));
  let info = $derived(!tag.mixed && tag.value ? tags.find((t) => t.path === tag.value) : undefined);
  let live = $derived(info ? (states[info.path] ?? null) : null);
  let value = $derived(usable(live) ? live.value : null);
  let has = $derived((effect: Effect) => nodes.some((n) => present(n, effect)));
  let addable = $derived(offeredToAll(nodes, (n) => ops.bindings.tagOf(n)).filter((e) => !has(e)));
  let quality = $derived(shared(nodes, QUALITY));
  let shown = $derived(tag.value !== null || tag.mixed || (['format', 'class', 'animate', 'visible', 'fill', 'color-map', 'quality'] as Effect[]).some(has));
  let picking = $state(false);
  let qualityPicking = $state(false);
  let ours = $derived(store.refusals.filter((r) => nodes.some((n) => same(r.target, n.path))));
  const refusalOf = (field: string) => ours.find((r) => r.field === field);
  let general = $derived(ours.find((r) => !r.field || r.field === 'tag' || r.field === 'create' || r.field === 'text'));

  function add(effect: Effect): void {
    if (effect === 'quality') {
      qualityPicking = true;
      return;
    }
    void act.change(effect, (n) => `addition of the ${LABELS[effect]} to ${n}`, (node) => additionChanges(effect, ops.bindings.tagOf(node), node.attributes[TAG] ?? null));
  }
</script>

<PropertyGroup title={heading} bind:open={groups.binding}>
<div class="binding-span">
{#if onselect}<div class="select-inside"><Button size="sm" onclick={onselect}>Select this element</Button></div>{/if}
<TagRow {store} {ops} {nodes} {tags} {states} {editable} refusal={general} />
{#if shown || nodes.some((n) => n.attributes[COMMAND] !== undefined) || picking}
  <table class="bindings" data-testid="binding-table">
    <colgroup><col class="c-when" /><col class="c-effect" /><col /><col class="c-now" /></colgroup>
    <thead><tr><th scope="col">When</th><th scope="col">Effect</th><th scope="col">Value</th><th scope="col"><span class="visually-hidden">Now</span></th></tr></thead>
    <tbody>
      {#if has('format')}<FormatRows {ops} {nodes} tag={info} {value} {editable} refusal={refusalOf('format')} />{/if}
      {#each ['class', 'animate', 'visible'] as const as effect (effect)}
        {#if has(effect) || (effect === 'class' && isBool(info))}
          <SwitchRows {ops} {nodes} {effect} live={typeof value === 'boolean' ? value : null} {editable} {refusalOf} />
        {/if}
      {/each}
      {#if has('fill')}<FillRows {ops} {nodes} value={typeof value === 'number' ? value : null} {editable} {refusalOf} />{/if}
      {#if has('color-map')}<ColorRows {ops} {nodes} value={typeof value === 'number' ? value : null} {editable} refusal={refusalOf('color-map')} />{/if}
      {#if has('quality')}
        <tr data-testid="row-quality">
          <th scope="row" class="when">quality</th>
          <td class="effect">shows</td>
          <td class="value"><code class="mono">{quality.mixed ? 'mixed' : quality.value}</code></td>
          <td class="now"><RemoveButton what="the quality display" {editable} onremove={() => void act.change('quality', (n) => `removal of the quality display of ${n}`, () => removalChanges('quality'))} /></td>
        </tr>
        {#if refusalOf('quality')}<tr><td colspan="4"><RowRefusal refusal={refusalOf('quality')} /></td></tr>{/if}
      {/if}
      <CommandRows {ops} {nodes} {commands} {editable} refusal={refusalOf('command') ?? refusalOf('command-value')} bind:picking />
    </tbody>
  </table>
{/if}
{#if qualityPicking}
  <TagPicker {store} node={null} {tags} {states} label="Tag whose quality it shows" onchoose={(path) => ((qualityPicking = false), void act.set('quality', QUALITY, path, 'quality display'))} onclose={() => (qualityPicking = false)} />
{/if}
{#if editable && (addable.length > 0 || !nodes.some((n) => n.attributes[COMMAND] !== undefined))}
  <div class="binding-add" role="group" aria-label="Add an effect" data-testid="add-effects">
    <span class="muted">add</span>
    {#each addable as effect (effect)}<Button size="sm" variant="ghost" icon="add" testid="add-{effect}" onclick={() => add(effect)}>{LABELS[effect]}</Button>{/each}
    {#if !nodes.some((n) => n.attributes[COMMAND] !== undefined)}<Button size="sm" variant="ghost" icon="add" testid="add-command" onclick={() => (picking = true)}>command</Button>{/if}
  </div>
{/if}
</div>
</PropertyGroup>
