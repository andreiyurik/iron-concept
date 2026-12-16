<script lang="ts">
  import { COLOR_MAP, removalChanges, shared } from './bindings';
  import type { Node } from './model';
  import { number } from './numbers';
  import type { Operations } from './operations.svelte';
  import RemoveButton from './RemoveButton.svelte';
  import RowRefusal from './RowRefusal.svelte';
  import type { Refusal } from './store.svelte';
  import { gradient, parseStops, placeOf, stopProblem, stopsText, withStop, type ColorStop } from './stops';

  interface Props {
    ops: Operations;
    nodes: Node[];
    value: number | null;
    editable: boolean;
    refusal: Refusal | undefined;
  }

  let { ops, nodes, value, editable, refusal }: Props = $props();

  let act = $derived(ops.bindings.for(nodes.map((n) => n.path)));

  let map = $derived(shared(nodes, COLOR_MAP));
  let stops = $derived(map.mixed || map.value === null ? null : parseStops(map.value));
  let draft = $state.raw<ColorStop[] | null>(null);
  let shown = $derived(draft ?? stops ?? []);
  let problem = $derived(draft ? stopProblem(draft) : null);
  let now = $derived(stops && value !== null && !stopProblem(stops) ? { at: placeOf(stops, value) } : null);

  $effect(() => {
    void map.value;
    draft = null;
  });

  function edited(next: ColorStop[]): void {
    draft = next;
    if (stopProblem(next)) return;
    const text = stopsText(next);
    if (text !== map.value) void act.set('color-map', COLOR_MAP, text, 'colour map');
  }

  function at(i: number, text: string): void {
    const n = text.trim() === '' ? Number.NaN : Number(text);
    edited(shown.map((s, k) => (k === i ? { ...s, at: n } : s)));
  }

  function colour(i: number, hex: string): void {
    edited(shown.map((s, k) => (k === i ? { ...s, color: hex.toLowerCase() } : s)));
  }
</script>

<tr data-testid="row-color-map">
  <th scope="row" class="when">value</th>
  <td class="effect">colour</td>
  <td class="value">
    {#if stops && !stopProblem(stops)}
      <span class="strip" style="background: {gradient(stops)}" role="img" data-paint aria-label="Colour map from {number(stops[0].at)} to {number(stops[stops.length - 1].at)}" data-testid="color-strip">
        {#if now}<span class="marker" style="left: {now.at * 100}%" title="now: {value === null ? '' : number(value)}" data-testid="color-now"></span>{/if}
      </span>
    {:else}
      <span class="muted">{map.mixed ? 'mixed' : 'not a valid map'}</span>
    {/if}
  </td>
  <td class="now"><RemoveButton what="the colour map" {editable} onremove={() => void act.change('color-map', (n) => `removal of the colour map of ${n}`, () => removalChanges('color-map'))} /></td>
</tr>
<tr class="detail">
  <td></td>
  <td colspan="3">
    {#if !map.mixed}
      <div class="stops-head" aria-hidden="true"><span>value</span><span>colour</span></div>
      <ol class="stops" aria-label="Colour stops, values ascending">
        {#each shown as stop, i (i)}
          <li>
            <input type="text" inputmode="decimal" class="mono" aria-label="Value of stop {i + 1}" value={Number.isFinite(stop.at) ? number(stop.at) : ''} disabled={!editable} onchange={(e) => at(i, e.currentTarget.value)} data-testid="stop-value-{i}" />
            <input type="color" aria-label="Colour of stop {i + 1}" value={stop.color} disabled={!editable} onchange={(e) => colour(i, e.currentTarget.value)} data-paint data-testid="stop-colour-{i}" />
            <code class="hex">{stop.color}</code>
            <button type="button" class="quiet" disabled={!editable || shown.length <= 2} onclick={() => edited(shown.filter((_, k) => k !== i))} aria-label="Remove stop {i + 1}" title={shown.length <= 2 ? 'A colour map keeps at least two stops' : 'Remove this stop'}>×</button>
          </li>
        {/each}
      </ol>
      <button type="button" class="add-stop" disabled={!editable} onclick={() => edited(withStop(shown))} data-testid="stop-add">+ stop</button>
      {#if problem}<p class="problem" role="alert" data-testid="stop-problem">{problem}; nothing was written.</p>{/if}
      <p class="muted note">Colours blend between stops; below the first and above the last, the end colour holds.{#if now}&nbsp;Now {value === null ? '' : number(value)}.{/if}</p>
    {/if}
    <RowRefusal {refusal} />
  </td>
</tr>
