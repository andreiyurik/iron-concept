<script lang="ts">
  import type { TagInfo } from '../types';
  import { FORMAT, shared } from './bindings';
  import { buildFormat, DECIMALS, formatProblem, parseFormat, preview, unitSuffix, type Decimals } from './format';
  import type { Node } from './model';
  import type { Operations } from './operations.svelte';
  import RowRefusal from './RowRefusal.svelte';
  import type { Refusal } from './store.svelte';

  interface Props {
    ops: Operations;
    nodes: Node[];
    tag: TagInfo | undefined;
    value: number | boolean | null;
    editable: boolean;
    refusal: Refusal | undefined;
  }

  let { ops, nodes, tag, value, editable, refusal }: Props = $props();

  let act = $derived(ops.bindings.for(nodes.map((n) => n.path)));

  let format = $derived(shared(nodes, FORMAT));
  let parts = $derived(format.mixed || format.value === null ? null : parseFormat(format.value));
  let unit = $derived(unitSuffix(tag?.unit ?? null));
  let shown = $derived(format.value !== null && !format.mixed ? preview(format.value, value) : null);
  let problem = $state('');

  function write(text: string): void {
    const why = formatProblem(text);
    problem = why ? `${why}; nothing was written.` : '';
    if (why || (!format.mixed && text === format.value)) return;
    void act.set('format', FORMAT, text, 'format');
  }

  function keys(e: KeyboardEvent): void {
    const input = e.currentTarget as HTMLInputElement;
    if (e.key === 'Enter') {
      e.preventDefault();
      write(input.value);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      input.value = format.mixed ? '' : (format.value ?? '');
      problem = '';
    }
  }

  function decimals(text: string): void {
    if (!parts) return;
    write(buildFormat({ ...parts, decimals: text === 'whole' ? 'whole' : (Number(text) as Decimals) }));
  }

  function withUnit(on: boolean): void {
    if (parts) write(buildFormat({ ...parts, suffix: on ? unit : '' }));
  }
</script>

<tr data-testid="row-format">
  <th scope="row" class="when">value</th>
  <td class="effect">format</td>
  <td class="value" colspan="2">
    <input
      type="text"
      class="mono"
      value={format.mixed ? '' : (format.value ?? '')}
      placeholder={format.mixed ? 'mixed' : '%.1f'}
      disabled={!editable}
      aria-label="Format, printf text"
      aria-invalid={problem ? 'true' : undefined}
      spellcheck="false"
      onkeydown={keys}
      onblur={(e) => (format.mixed ? e.currentTarget.value !== '' : e.currentTarget.value !== (format.value ?? '')) && write(e.currentTarget.value)}
      data-testid="format-text"
    />
  </td>
</tr>
<tr class="detail">
  <td></td>
  <td colspan="3">
    <div class="builder">
      <select aria-label="Decimals" title="Decimals shown: 12 (%d) is a whole number" disabled={!editable || !parts} value={parts ? String(parts.decimals) : ''} onchange={(e) => decimals(e.currentTarget.value)} data-testid="format-decimals">
        {#if !parts}<option value="">custom</option>{/if}
        {#each DECIMALS as d (d)}<option value={String(d)}>{d === 'whole' ? '12 (%d)' : d === 0 ? '12' : `12.${'3456'.slice(0, d)}`}</option>{/each}
      </select>
      <label class="unit" title={tag?.unit ? `Show the tag's unit, ${tag.unit}, after the number` : 'The tag has no unit'}
        ><input type="checkbox" disabled={!editable || !parts || !unit} checked={parts !== null && unit !== '' && parts.suffix === unit} onchange={(e) => withUnit(e.currentTarget.checked)} data-testid="format-unit" />
        <span>unit{tag?.unit ? ` ${tag.unit}` : ''}</span></label
      >
      <output class="preview" aria-live="polite" title="The live simulated value in this format" data-testid="format-preview"><span class="now-label">now</span> {shown ?? '—'}</output>
    </div>
    {#if problem}<p class="problem" role="alert" data-testid="format-problem">{problem}</p>{/if}
    {#if !parts && !format.mixed && format.value !== null}<p class="muted note">A format the builder does not cover: edit its printf text.</p>{/if}
    <RowRefusal {refusal} />
  </td>
</tr>
