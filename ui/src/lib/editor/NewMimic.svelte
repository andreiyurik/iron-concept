<script lang="ts">
  import DiagnosticText from '../DiagnosticText.svelte';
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
    <input
      type="text"
      value={shownName}
      oninput={(e) => ((name = e.currentTarget.value), (edited = true))}
      spellcheck="false"
      autocomplete="off"
      aria-invalid={problem ? 'true' : undefined}
      aria-describedby="new-mimic-name-note"
      data-testid="new-mimic-name"
    />
  </label>
  <p id="new-mimic-name-note" class="note" class:problem role={problem ? 'alert' : undefined} data-testid="new-mimic-name-note">
    {problem ?? `Written as config/mimics/${shownName}.svg; the screen is #/mimics/${shownName}.`}
  </p>
  <fieldset>
    <legend>Page, in user units</legend>
    {#each PRESETS as p (p.label)}
      <label class="choice"
        ><input type="radio" name="page" value="{p.width}x{p.height}" bind:group={preset} />
        <span class="shape" style="width: {(p.width / 1920) * 2.5}rem; height: {(p.height / 1920) * 2.5}rem" aria-hidden="true"></span>
        <span class="size">{p.width} × {p.height}</span> <span class="muted">{p.label}</span></label
      >
    {/each}
    <label class="choice"><input type="radio" name="page" value="custom" bind:group={preset} data-testid="new-mimic-custom" /> <span class="shape custom-shape" aria-hidden="true"></span> <span class="size">custom</span></label>
    {#if custom}
      <div class="custom">
        <input type="text" inputmode="numeric" aria-label="Page width" bind:value={width} data-testid="new-mimic-width" /> ×
        <input type="text" inputmode="numeric" aria-label="Page height" bind:value={height} data-testid="new-mimic-height" />
      </div>
      {#if sizeProblem}<p class="note problem" role="alert">The width and height take {sizeProblem}.</p>{/if}
    {/if}
  </fieldset>
  <div class="actions">
    <button type="submit" class="primary" disabled={problem !== null || sizeProblem !== null || busy} data-testid="new-mimic-create">{busy ? 'Creating…' : 'Create and open'}</button>
    <span class="muted">The server writes the empty SVG: a root, its viewBox, a title.</span>
  </div>
  {#if failure}<p class="banner" role="alert">{failure}</p>{/if}
  {#each refused as d, i (i)}<div class="banner"><DiagnosticText {d} /></div>{/each}
</form>

<style>
  .new {
    display: grid;
    gap: var(--space-2);
    max-width: 30rem;
  }
  h2 {
    font-size: var(--text-lg);
  }
  .field {
    display: grid;
    gap: var(--space-1);
    font-size: var(--text-sm);
    font-weight: 600;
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
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    font-size: var(--text-sm);
  }
  legend {
    padding: 0 var(--space-1);
    font-weight: 600;
  }
  .choice input {
    margin: 0;
  }
  .choice {
    align-items: center;
    gap: var(--space-2);
    min-height: 1.75rem;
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
  .choice {
    display: grid;
    grid-template-columns: 1.25rem 2.75rem 6.5rem auto;
  }
  .size {
    font-variant-numeric: tabular-nums;
  }
  .custom {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding-left: calc(1.25rem + 2.75rem + var(--space-4));
  }
  .custom input {
    width: 6rem;
    text-align: right;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    margin-top: var(--space-2);
  }
  .actions .muted {
    font-size: var(--text-xs);
  }
</style>
