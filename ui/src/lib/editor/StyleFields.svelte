<script lang="ts">
  import { shared } from './bindings';
  import { FACE, INK } from './create';
  import type { Node } from './model';
  import type { Operations } from './operations.svelte';
  import RowRefusal from './RowRefusal.svelte';
  import { same, type EditorStore } from './store.svelte';

  let { store, ops, nodes, editable }: { store: EditorStore; ops: Operations; nodes: Node[]; editable: boolean } = $props();

  let act = $derived(ops.bindings.for(nodes.map((n) => n.path)));

  const PAINT: [string, string][] = [
    ['ink, follows the theme', INK],
    ['grey', '#6b7280'],
    ['light grey', '#9ca3af'],
    ['face', FACE],
    ['none', 'none'],
  ];
  const SHAPES = new Set(['rect', 'circle', 'ellipse', 'line', 'path', 'polyline', 'polygon', 'g', 'text', 'tspan', 'use']);
  const TEXTS = new Set(['text', 'tspan', 'g']);

  let single = $derived(nodes.length === 1 ? nodes[0] : null);
  let fields = $derived([
    ...(nodes.every((n) => SHAPES.has(n.name)) ? (['fill', 'stroke'] as const) : []),
    ...(nodes.every((n) => SHAPES.has(n.name) && n.name !== 'text' && n.name !== 'tspan') ? (['stroke-width'] as const) : []),
    ...(nodes.every((n) => TEXTS.has(n.name)) ? (['font-size'] as const) : []),
  ]);
  let editableText = $derived(single && (single.name === 'text' || single.name === 'tspan') && single.children.length === 0 ? single : null);
  let refusal = $derived(store.refusals.find((r) => nodes.some((n) => same(r.target, n.path)) && (r.field === 'style' || r.field === 'text')));

  function write(attribute: string, value: string): void {
    const text = value.trim();
    const now = shared(nodes, attribute);
    if (!now.mixed && (now.value ?? '') === text) return;
    void act.set('style', attribute, text === '' ? null : text, attribute);
  }

  function keys(attribute: string, e: KeyboardEvent): void {
    const input = e.currentTarget as HTMLInputElement;
    if (e.key === 'Enter') {
      e.preventDefault();
      write(attribute, input.value);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      const now = shared(nodes, attribute);
      input.value = now.mixed ? '' : (now.value ?? '');
    }
  }

  function setText(e: Event): void {
    const input = e.currentTarget as HTMLInputElement;
    if (editableText && input.value !== editableText.text) void ops.bindings.setText(editableText.path, input.value);
  }
</script>

{#if editableText || fields.length > 0}
  <h3 class="subheading">{editableText ? 'Text and style' : 'Style'}</h3>
  <div class="style" data-testid="style-fields">
    {#if editableText}
      <label class="row"
        ><span class="name">text</span>
        <input type="text" value={editableText.text} disabled={!editable} onkeydown={(e) => e.key === 'Enter' && (e.preventDefault(), setText(e))} onblur={setText} data-testid="text-content" />
      </label>
      {#if editableText.attributes['data-iron-tag']}<p class="muted note">Shown until the first live value replaces it.</p>{/if}
    {/if}
    {#each fields as attribute (attribute)}
      {@const now = shared(nodes, attribute)}
      <div class="row">
        <span class="name">{attribute}</span>
        <span class="value">
          {#if attribute === 'fill' || attribute === 'stroke'}
            <span class="swatches" role="group" aria-label="{attribute} colours">
              {#each PAINT as [label, paint] (paint)}
                <button type="button" class="swatch" class:on={!now.mixed && now.value === paint} style={paint === INK ? 'background: var(--text)' : paint === 'none' ? '' : `background: ${paint}`} aria-label="{attribute}: {label}" aria-pressed={!now.mixed && now.value === paint} title="{label} ({paint})" disabled={!editable} onclick={() => write(attribute, paint)} data-paint data-testid="swatch-{attribute}-{paint}"></button>
              {/each}
            </span>
          {/if}
          <input type="text" class="mono" value={now.mixed ? '' : (now.value ?? '')} placeholder={now.mixed ? 'mixed' : 'inherited'} aria-label={attribute} disabled={!editable} spellcheck="false" onkeydown={(e) => keys(attribute, e)} onblur={(e) => (now.mixed ? e.currentTarget.value !== '' : e.currentTarget.value !== (now.value ?? '')) && write(attribute, e.currentTarget.value)} data-testid="style-{attribute}" />
        </span>
      </div>
    {/each}
    <p class="muted note">Ink follows the theme; an empty field inherits. A value is checked by the server before it is written.</p>
    <RowRefusal {refusal} />
  </div>
{/if}

<style>
  .subheading {
    margin: var(--space-4) 0 var(--space-2);
    font-size: var(--text-xs);
  }
  .style {
    display: grid;
    gap: var(--space-2);
  }
  .row {
    display: grid;
    grid-template-columns: 5.25rem minmax(0, 1fr);
    align-items: center;
    gap: var(--space-2);
  }
  .name {
    color: var(--muted);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    white-space: nowrap;
  }
  .value {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }
  .swatches {
    display: flex;
    gap: 3px;
  }
  .swatch {
    width: 1.125rem;
    min-height: 1.125rem;
    height: 1.125rem;
    padding: 0;
    border: 1px solid var(--line);
    background: linear-gradient(to top right, transparent calc(50% - 1px), var(--muted) 50%, transparent calc(50% + 1px)), var(--surface);
  }
  .swatch.on {
    outline: 2px solid var(--text);
    outline-offset: 1px;
  }
  input {
    flex: 1;
    width: 100%;
    min-width: 0;
    font-size: var(--text-xs);
  }
  .mono {
    font-family: var(--font-mono);
  }
  .note {
    font-size: var(--text-xs);
    line-height: 1.4;
  }
</style>
