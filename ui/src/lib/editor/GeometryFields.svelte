<script lang="ts">
  import { parsed, sharedFields, type Field } from './fields';
  import { union } from './geometry';
  import { number, UNDRAWN, type Node } from './model';
  import type { Operations } from './operations.svelte';
  import { topmost } from './selection';
  import type { ViewState } from './view.svelte';

  interface Props {
    ops: Operations;
    view: ViewState;
    nodes: Node[];
    editable: boolean;
  }

  let { ops, view, nodes, editable }: Props = $props();

  let own = $derived(sharedFields(nodes));
  let frame = $derived(union(topmost(nodes.map((n) => n.path)).flatMap((p) => ops.store.measures?.box(p) ?? [])));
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
  let problems = $state<Record<string, string>>({});
  let siblings = $derived.by(() => {
    if (nodes.length !== 1 || !ops.store.root) return null;
    const path = nodes[0].path;
    let parent = ops.store.root;
    for (const i of path.slice(0, -1)) parent = parent.children[i];
    const drawnSiblings = parent.children.filter((c) => !UNDRAWN.has(c.name));
    return { at: drawnSiblings.findIndex((c) => c.path.at(-1) === path.at(-1)) + 1, of: drawnSiblings.length };
  });

  function write(field: Field, text: string): boolean {
    const value = parsed(text, field.positive);
    if (typeof value === 'string') {
      problems = { ...problems, [field.name]: `${field.name} takes ${value}; nothing was written.` };
      return false;
    }
    problems = { ...problems, [field.name]: '' };
    if (!field.mixed && Number(field.value) === value) return true;
    if (field.name === 'left' || field.name === 'top') ops.moveBoxTo(field.name === 'left' ? 'x' : 'y', value);
    else ops.setField(field.name, value);
    return true;
  }

  function keys(field: Field, e: KeyboardEvent): void {
    const input = e.currentTarget as HTMLInputElement;
    if (e.key === 'Enter') {
      e.preventDefault();
      write(field, input.value);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      input.value = field.mixed ? '' : field.value;
      problems = { ...problems, [field.name]: '' };
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault();
      const base = Number(input.value || field.value);
      if (!Number.isFinite(base)) return;
      const next = base + (e.key === 'ArrowUp' ? 1 : -1) * view.nudgeStep * (e.shiftKey ? 10 : 1);
      if (field.positive && next <= 0) return;
      input.value = number(next);
      write(field, input.value);
    }
  }

  function blur(field: Field, e: FocusEvent): void {
    const input = e.currentTarget as HTMLInputElement;
    if (input.value === (field.mixed ? '' : field.value)) return;
    if (!write(field, input.value)) return;
  }
</script>

<h3 class="subheading">Geometry <span class="unit">user units</span></h3>
{#if fields.length > 0}
  <div class="fields" data-testid="geometry">
    {#each fields as field (field.name)}
      <label class="field" class:bad={problems[field.name]}>
        <span class="name">{field.name}</span>
        <input
          type="text"
          inputmode="decimal"
          value={field.mixed ? '' : field.value}
          placeholder={field.mixed ? 'mixed' : ''}
          disabled={!editable}
          aria-invalid={problems[field.name] ? 'true' : undefined}
          onkeydown={(e) => keys(field, e)}
          onblur={(e) => blur(field, e)}
          data-testid="field-{field.name}"
        />
      </label>
    {/each}
  </div>
  {#each fields.filter((f) => problems[f.name]) as f (f.name)}<p class="problem" role="alert" data-testid="field-problem">{problems[f.name]}</p>{/each}
{/if}
<p class="muted note" data-testid="resize-note">
  {#if why}No handles: {why}{:else if nodes.length > 1}Handles scale every selected shape; Shift keeps proportion, Alt resizes from the centre.{:else}Drag a handle: Shift keeps proportion, Alt resizes from the centre, Ctrl ignores snapping; never smaller than one grid step.{/if}
  {#if !why && nodes.some((n) => n.name === 'rect' && (n.attributes.rx !== undefined || n.attributes.ry !== undefined))}Its rx and ry stay as they are, so the corners keep their radius.{/if}
</p>
{#if siblings}
  <p class="muted note" data-testid="order-note">
    Drawn {siblings.at} of {siblings.of} among its siblings. In SVG the order is the element's place among them: Order removes and adds it in one request.
  </p>
{/if}

<style>
  .subheading {
    margin: var(--space-4) 0 var(--space-2);
    font-size: var(--text-xs);
  }
  .unit {
    margin-left: var(--space-1);
    font-weight: 400;
    letter-spacing: 0;
    text-transform: none;
  }
  .fields {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--space-2) var(--space-3);
  }
  .field {
    display: grid;
    grid-template-columns: 3rem minmax(0, 1fr);
    align-items: center;
    gap: var(--space-2);
  }
  .name {
    color: var(--muted);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  input {
    width: 100%;
    min-width: 0;
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    text-align: right;
  }
  input::placeholder {
    color: var(--muted);
    font-style: italic;
  }
  .bad input {
    border-color: var(--fault);
    border-style: dashed;
  }
  .problem {
    margin-top: var(--space-1);
    color: var(--fault);
    font-size: var(--text-xs);
  }
  .note {
    margin-top: var(--space-2);
    font-size: var(--text-xs);
    line-height: 1.4;
  }
</style>
