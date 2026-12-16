<script lang="ts">
  import { FILL, MIXED, parseRange, RANGE, removalChanges, shared } from './bindings';
  import type { Node } from './model';
  import { number } from './numbers';
  import type { Operations } from './operations.svelte';
  import RemoveButton from './RemoveButton.svelte';
  import RowRefusal from './RowRefusal.svelte';
  import type { Refusal } from './store.svelte';

  interface Props {
    ops: Operations;
    nodes: Node[];
    value: number | null;
    editable: boolean;
    refusalOf: (field: string) => Refusal | undefined;
  }

  let { ops, nodes, value, editable, refusalOf }: Props = $props();

  let act = $derived(ops.bindings.for(nodes.map((n) => n.path)));

  let direction = $derived(shared(nodes, FILL));
  let range = $derived(shared(nodes, RANGE));
  let bounds = $derived(range.mixed ? null : parseRange(range.value));
  let share = $derived(bounds && value !== null ? Math.min(1, Math.max(0, (value - bounds[0]) / (bounds[1] - bounds[0]))) : null);
  let problem = $state('');

  function writeRange(form: HTMLElement): void {
    const [low, high] = [...form.querySelectorAll('input')].map((i) => i.value.trim());
    const parsed = parseRange(`[${low}, ${high}]`);
    problem = !parsed ? 'the range takes two plain numbers' : parsed[0] >= parsed[1] ? 'the range’s minimum must be below its maximum' : '';
    if (problem) {
      problem += '; nothing was written.';
      return;
    }
    const text = `[${number((parsed as [number, number])[0])}, ${number((parsed as [number, number])[1])}]`;
    if (text !== range.value) void act.set('range', RANGE, text, 'fill range');
  }

  function keys(e: KeyboardEvent): void {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    writeRange((e.currentTarget as HTMLElement).closest('.range') as HTMLElement);
  }
</script>

<tr data-testid="row-fill">
  <th scope="row" class="when">value</th>
  <td class="effect">fill</td>
  <td class="value">
    <select aria-label="Fill direction" disabled={!editable} value={direction.mixed ? MIXED : (direction.value ?? 'vertical')} onchange={(e) => void act.set('fill', FILL, e.currentTarget.value, 'fill direction')} data-testid="fill-direction">
      {#if direction.mixed}<option value={MIXED} disabled>mixed</option>{/if}
      <option value="vertical" title="grows from the bottom">vertical</option>
      <option value="horizontal" title="grows from the left">horizontal</option>
    </select>
  </td>
  <td class="now"><RemoveButton what="the fill" {editable} onremove={() => void act.change('fill', (n) => `removal of the fill of ${n}`, () => removalChanges('fill'))} /></td>
</tr>
<tr class="detail">
  <td></td>
  <td colspan="3">
    <div class="range" role="group" aria-label="Range of the fill">
      <span class="muted">range</span>
      <input type="text" inputmode="decimal" class="mono" aria-label="Range minimum, an empty rect" value={bounds ? number(bounds[0]) : ''} placeholder={range.mixed ? 'mixed' : ''} disabled={!editable} onkeydown={keys} onblur={(e) => writeRange(e.currentTarget.parentElement as HTMLElement)} data-testid="range-min" />
      <span aria-hidden="true">–</span>
      <input type="text" inputmode="decimal" class="mono" aria-label="Range maximum, a full rect" value={bounds ? number(bounds[1]) : ''} placeholder={range.mixed ? 'mixed' : ''} disabled={!editable} onkeydown={keys} onblur={(e) => writeRange(e.currentTarget.parentElement as HTMLElement)} data-testid="range-max" />
      <output class="preview" aria-live="polite" title="How full the live simulated value draws the rect" data-testid="fill-preview"><span class="now-label">now</span> {share === null ? '—' : `${Math.round(share * 100)} % full`}</output>
    </div>
    {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
    <RowRefusal refusal={refusalOf('fill') ?? refusalOf('range')} />
  </td>
</tr>
