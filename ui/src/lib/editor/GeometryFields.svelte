<script lang="ts">
  import NumberField from '../kit/NumberField.svelte';
  import Select from '../kit/Select.svelte';
  import PropertyGroup from '../kit/PropertyGroup.svelte';
  import PropertyRow from '../kit/PropertyRow.svelte';
  import { parsed, sharedFields, type Field } from './fields';
  import { union } from './geometry';
  import { groups } from './groups.svelte';
  import { percentOf, SIZES, type Instance } from './instances';
  import { number, UNDRAWN, type Node } from './model';
  import type { Operations } from './operations.svelte';
  import { topmost } from './selection';
  import type { ViewState } from './view.svelte';

  interface Props {
    ops: Operations;
    view: ViewState;
    nodes: Node[];
    editable: boolean;
    instance: Instance | null;
  }

  let { ops, view, nodes, editable, instance }: Props = $props();

  let own = $derived(sharedFields(nodes));
  let frame = $derived(union(topmost(nodes.map((n) => n.path)).flatMap((p) => ops.store.sourceBox(p) ?? [])));
  let fields = $derived<Field[]>(
    own.length > 0
      ? own
      : frame
        ? [
            { name: 'left', value: number(frame.x), mixed: false, positive: false },
            { name: 'top', value: number(frame.y), mixed: false, positive: false },
          ]
        : [],
  );
  let why = $derived(ops.whyNoResize());
  let siblings = $derived.by(() => {
    if (nodes.length !== 1 || !ops.store.root) return null;
    const path = nodes[0].path;
    let parent = ops.store.root;
    for (const i of path.slice(0, -1)) parent = parent.children[i];
    const drawnSiblings = parent.children.filter((c) => !UNDRAWN.has(c.name));
    return { at: drawnSiblings.findIndex((c) => c.path.at(-1) === path.at(-1)) + 1, of: drawnSiblings.length };
  });
  let resize = $derived(
    instance
      ? 'A symbol instance is scaled with Size, not with handles.'
      : why
      ? `No handles: ${why}`
      : nodes.length > 1
        ? 'Handles scale every selected shape; Shift keeps proportion, Alt resizes from the centre.'
        : 'Drag a handle: Shift keeps proportion, Alt resizes from the centre, Ctrl ignores snapping; never smaller than one grid step.',
  );
  let percent = $derived(instance ? percentOf(instance) : null);
  let sizeValue = $derived(percent === null ? 'custom' : String(percent));
  let sizeOptions = $derived([...SIZES.map((p) => ({ id: String(p), label: `${p} %${p === 100 ? ' (default)' : ''}` })), ...(percent !== null && !SIZES.some((p) => p === percent) ? [{ id: String(percent), label: `${percent} %` }] : []), ...(percent === null ? [{ id: 'custom', label: 'Custom', disabled: true }] : [])]);
  let corners = $derived(!why && nodes.some((n) => n.name === 'rect' && (n.attributes.rx !== undefined || n.attributes.ry !== undefined)));

  function parseOf(field: Field): (text: string) => number | string {
    return (text) => {
      const value = parsed(text, field.positive);
      return typeof value === 'string' ? `${field.name} takes ${value}; nothing was written.` : value;
    };
  }

  function write(field: Field, value: number): void {
    if (!field.mixed && Number(field.value) === value) return;
    if (field.positive && value <= 0) return;
    if (field.name === 'left' || field.name === 'top') ops.moveBoxTo(field.name === 'left' ? 'x' : 'y', value);
    else ops.setField(field.name, value);
  }
</script>

<PropertyGroup title="Geometry" bind:open={groups.geometry}>
  <div class="data" data-testid="geometry">
    {#each fields as field (field.name)}
      <PropertyRow label={field.name} hint="user units">
        {#snippet children(id)}
          <NumberField
            {id}
            label={field.name}
            unit="u"
            size="sm"
            step={view.nudgeStep}
            value={field.mixed ? null : Number(field.value)}
            placeholder={field.mixed ? 'mixed' : undefined}
            disabled={!editable}
            testid="field-{field.name}"
            problemTestid="field-problem"
            parse={parseOf(field)}
            onchange={(value) => write(field, value)}
          />
        {/snippet}
      </PropertyRow>
    {/each}
  </div>
  {#if instance}
    <PropertyRow label="Size" hint="Percent of the symbol's default size: one request writes the transform.">
      {#snippet children(id)}
        <Select {id} label="Size" size="sm" value={sizeValue} options={sizeOptions} disabled={!editable} testid="instance-size" onchange={(v) => void ops.slots.resize(instance.node.path, Number(v))} />
      {/snippet}
    </PropertyRow>
  {/if}
  {#if siblings || why || corners}
    <p class="note" data-testid="geometry-note">
      {#if siblings}<span data-testid="order-note">Drawn {siblings.at} of {siblings.of} among its siblings.</span>{/if}
      {#if why || corners}<span data-testid="resize-note">{resize}{corners ? ' Its rx and ry stay as they are, so the corners keep their radius.' : ''}</span>{/if}
    </p>
  {/if}
</PropertyGroup>

<style>
  .data {
    display: contents;
  }
  .note {
    grid-column: 1 / -1;
    margin: var(--space-1) 0 0;
    color: var(--muted);
    font-size: var(--text-xs);
    line-height: 1.5;
  }
</style>
