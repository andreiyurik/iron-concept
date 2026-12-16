<script lang="ts">
  import PropertyGroup from '../kit/PropertyGroup.svelte';
  import PropertyRow from '../kit/PropertyRow.svelte';
  import { shared } from './bindings';
  import { FACE, INK } from './create';
  import { groups } from './groups.svelte';
  import Hint from './Hint.svelte';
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
  <PropertyGroup title={editableText ? 'Text and style' : 'Style'} bind:open={groups.style}>
    <div class="data" data-testid="style-fields">
      {#if editableText}
        <PropertyRow label="text">
          {#snippet children(id)}
            <span class="k-field" data-size="sm" aria-disabled={!editable}>
              <input class="k-input" type="text" {id} value={editableText.text} disabled={!editable} onkeydown={(e) => e.key === 'Enter' && (e.preventDefault(), setText(e))} onblur={setText} data-testid="text-content" />
            </span>
            {#if editableText.attributes['data-iron-tag']}<Hint label="About the text" text="Shown until the first live value replaces it." />{/if}
          {/snippet}
        </PropertyRow>
      {/if}
      {#each fields as attribute (attribute)}
        {@const now = shared(nodes, attribute)}
        <PropertyRow label={attribute} hint={attribute === 'fill' || attribute === 'stroke' ? 'Ink follows the theme; an empty field inherits. A value is checked by the server before it is written.' : undefined}>
          {#snippet children(id)}
            {#if attribute === 'fill' || attribute === 'stroke'}
              <span class="swatches" role="group" aria-label="{attribute} colours">
                {#each PAINT as [label, paint] (paint)}
                  <button type="button" class="swatch" class:on={!now.mixed && now.value === paint} class:none={paint === 'none'} style={paint === INK ? 'background: var(--text)' : paint === 'none' ? '' : `background: ${paint}`} aria-label="{attribute}: {label}" aria-pressed={!now.mixed && now.value === paint} title="{label} ({paint})" disabled={!editable} onclick={() => write(attribute, paint)} data-paint data-testid="swatch-{attribute}-{paint}"></button>
                {/each}
              </span>
            {/if}
            <span class="k-field" data-size="sm" aria-disabled={!editable}>
              <input class="k-input mono" type="text" {id} value={now.mixed ? '' : (now.value ?? '')} placeholder={now.mixed ? 'mixed' : 'inherited'} disabled={!editable} spellcheck="false" onkeydown={(e) => keys(attribute, e)} onblur={(e) => (now.mixed ? e.currentTarget.value !== '' : e.currentTarget.value !== (now.value ?? '')) && write(attribute, e.currentTarget.value)} data-testid="style-{attribute}" />
            </span>
          {/snippet}
        </PropertyRow>
      {/each}
    </div>
    <div class="span"><RowRefusal {refusal} /></div>
  </PropertyGroup>
{/if}

<style>
  .data {
    display: contents;
  }
  .span {
    grid-column: 1 / -1;
  }
  .swatches {
    display: flex;
    flex-basis: 100%;
    gap: var(--space-1);
  }
  .swatch {
    width: 1rem;
    min-width: 1rem;
    height: 1rem;
    min-height: 1rem;
    padding: 0;
    border: 1px solid var(--border-control);
    border-radius: var(--radius-xs);
    background: var(--surface);
    cursor: pointer;
  }
  .swatch.none {
    background: linear-gradient(to top right, transparent calc(50% - 1px), var(--muted) 50%, transparent calc(50% + 1px)), var(--field);
  }
  .swatch.on {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .swatch:disabled {
    cursor: default;
    opacity: 0.5;
  }
  .mono {
    font-family: var(--font-mono);
  }
</style>
