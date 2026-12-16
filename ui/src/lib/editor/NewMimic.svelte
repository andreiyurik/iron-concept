<script lang="ts">
  import DiagnosticText from '../DiagnosticText.svelte';
  import Button from '../kit/Button.svelte';
  import InlineNotice from '../kit/InlineNotice.svelte';
  import { router } from '../route.svelte';
  import type { Diagnostic } from '../types';
  import { createMimic } from './api';
  import { DEFAULT_PRESET, nameProblem, PRESETS, sideProblem, suggestedName } from './newmimic';

  interface Props {
    taken: string[];
    areas: string[];
    initial?: string;
    heading?: string;
  }

  let { taken, areas, initial, heading = 'New mimic' }: Props = $props();

  let name = $state('');
  let edited = $state(false);
  let preset = $state(`${DEFAULT_PRESET.width}x${DEFAULT_PRESET.height}`);
  let width = $state(String(DEFAULT_PRESET.width));
  let height = $state(String(DEFAULT_PRESET.height));
  let busy = $state(false);
  let failure = $state('');
  let refused = $state.raw<Diagnostic[]>([]);

  let shownName = $derived(edited ? name : (initial ?? suggestedName(areas, taken)));
  let problem = $derived(nameProblem(shownName, taken));
  let custom = $derived(preset === 'custom');
  let sizeProblem = $derived(custom ? (sideProblem(width) ?? sideProblem(height)) : null);
  let page = $derived<[number, number]>(custom ? [Number(width), Number(height)] : (preset.split('x').map(Number) as [number, number]));

  async function create(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    if (problem || sizeProblem || busy) return;
    busy = true;
    failure = '';
    refused = [];
    const target = shownName;
    const checked = await createMimic(target, page, true);
    const answer = checked.kind === 'accepted' ? await createMimic(target, page, false) : checked;
    busy = false;
    if (answer.kind === 'accepted') router.go('edit', target);
    else if (answer.kind === 'refused') refused = answer.diagnostics;
    else failure = answer.kind === 'stale' ? `config/mimics/${target}.svg already exists: open it, or choose another name.` : answer.message;
  }
</script>

<form class="new" onsubmit={create} aria-labelledby="new-mimic-heading" data-testid="new-mimic">
  <h2 id="new-mimic-heading">{heading}</h2>
  <label class="field">
    <span>Name</span>
    <span class="k-field" data-size="md" aria-invalid={problem ? 'true' : undefined}>
    <input
      class="k-input"
      type="text"
      value={shownName}
      oninput={(e) => ((name = e.currentTarget.value), (edited = true))}
      spellcheck="false"
      autocomplete="off"
      aria-invalid={problem ? 'true' : undefined}
      aria-describedby="new-mimic-name-note"
      data-testid="new-mimic-name"
    />
    </span>
  </label>
  <p id="new-mimic-name-note" class="note" class:problem role={problem ? 'alert' : undefined} data-testid="new-mimic-name-note">
    {problem ?? `Written as config/mimics/${shownName}.svg; the screen is #/mimics/${shownName}.`}
  </p>
  <fieldset>
    <legend>Page, in user units</legend>
    {#each PRESETS as p (p.label)}
      <label class="choice" class:on={preset === `${p.width}x${p.height}`}
        ><input type="radio" name="page" value="{p.width}x{p.height}" bind:group={preset} />
        <span class="shape" style="width: {(p.width / 1920) * 2.5}rem; height: {(p.height / 1920) * 2.5}rem" aria-hidden="true"></span>
        <span class="size">{p.width} × {p.height}</span> <span class="muted">{p.label}</span></label
      >
    {/each}
    <label class="choice" class:on={custom}><input type="radio" name="page" value="custom" bind:group={preset} data-testid="new-mimic-custom" /> <span class="shape custom-shape" aria-hidden="true"></span> <span class="size">custom</span></label>
    {#if custom}
      <div class="custom">
        <span class="k-field" data-size="md"><input class="k-input" type="text" inputmode="numeric" aria-label="Page width" bind:value={width} data-testid="new-mimic-width" /></span> ×
        <span class="k-field" data-size="md"><input class="k-input" type="text" inputmode="numeric" aria-label="Page height" bind:value={height} data-testid="new-mimic-height" /></span>
      </div>
      {#if sizeProblem}<p class="note problem" role="alert">The width and height take {sizeProblem}.</p>{/if}
    {/if}
  </fieldset>
  <div class="actions">
    <Button variant="primary" size="lg" type="submit" disabled={problem !== null || sizeProblem !== null || busy} testid="new-mimic-create">{busy ? 'Creating…' : 'Create and open'}</Button>
    <span class="muted">The server writes the empty SVG: a root, its viewBox, a title.</span>
  </div>
  {#if failure}<InlineNotice kind="error">{failure}</InlineNotice>{/if}
  {#each refused as d, i (i)}<InlineNotice kind="error"><DiagnosticText {d} /></InlineNotice>{/each}
</form>

<style>
  .new {
    display: grid;
    gap: var(--space-2);
  }
  h2 {
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
  }
  .field {
    display: grid;
    gap: var(--space-1);
    font-size: var(--type-body);
    font-weight: var(--weight-semibold);
  }
  .field input {
    font-family: var(--font-mono);
  }
  .note {
    color: var(--muted);
    font-size: var(--text-xs);
  }
  .note.problem {
    color: var(--fault);
  }
  fieldset {
    display: grid;
    gap: var(--space-1);
    margin: var(--space-2) 0 0;
    padding: 0;
    border: 0;
    font-size: var(--type-body);
  }
  legend {
    margin-bottom: var(--space-1);
    padding: 0;
    font-weight: var(--weight-semibold);
  }
  .choice {
    display: grid;
    grid-template-columns: 1.25rem 2.75rem 6.5rem auto;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--control-lg);
    padding: 0 var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--field);
    cursor: pointer;
  }
  .choice:hover {
    border-color: var(--text);
  }
  .choice.on {
    border-color: var(--accent);
    background: var(--accent-wash);
  }
  .choice input {
    margin: 0;
    accent-color: var(--accent);
  }
  .shape {
    flex: none;
    border: 1px solid var(--muted);
    border-radius: 1px;
    background: var(--surface-2);
  }
  .custom-shape {
    width: 1rem;
    height: 1rem;
    border-style: dashed;
  }
  .size {
    font-variant-numeric: tabular-nums;
  }
  .custom {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding-left: var(--space-3);
  }
  .custom .k-field {
    width: 6rem;
  }
  .actions {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-2);
    margin-top: var(--space-3);
  }
  .actions .muted {
    font-size: var(--text-xs);
  }
</style>
