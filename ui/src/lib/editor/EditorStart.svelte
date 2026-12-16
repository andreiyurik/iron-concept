<script lang="ts">
  import { areasOf } from '../areas';
  import { href } from '../route.svelte';
  import type { TagInfo } from '../types';
  import { listMimics, type Listed } from './api';
  import InlineNotice from '../kit/InlineNotice.svelte';
  import NewMimic from './NewMimic.svelte';

  let { tags, missing = null }: { tags: TagInfo[]; missing?: string | null } = $props();

  let listed = $state.raw<Listed[] | null>(null);
  let problem = $state('');

  $effect(() => {
    void listMimics().then((answer) => {
      if (typeof answer === 'string') problem = `Cannot read the mimics (${answer}).`;
      else listed = answer;
    });
  });

  let areas = $derived(areasOf(tags).map((a) => a.name));
</script>

<section class="start" aria-labelledby="start-heading" data-testid="editor-start" data-chrome="engineering">
  <a class="back" href={href('mimics')}>‹ Mimics</a>
  {#if missing}
    <h1 id="start-heading">No mimic named {missing}</h1>
    <p class="muted">config/mimics/{missing}.svg does not exist. Create it here, or open another.</p>
  {:else if listed && listed.length === 0}
    <h1 id="start-heading">No mimic yet: config/mimics/ is empty</h1>
    <p class="muted">A mimic is one SVG file: name it, choose a page, and drop tags onto it. A drawing from Inkscape or Figma, saved as Plain SVG in config/mimics/, opens here too.</p>
  {:else}
    <h1 id="start-heading">Mimics</h1>
  {/if}
  {#if problem}<InlineNotice kind="error">{problem}</InlineNotice>{/if}
  <div class="columns">
    {#if listed}
      <NewMimic taken={listed.map((m) => m.name)} {areas} initial={missing ?? undefined} heading={listed.length === 0 ? 'Create the first mimic' : 'New mimic'} />
    {/if}
    {#if listed && listed.length > 0}
      <nav class="open" aria-label="Open a mimic">
        <h2>Open</h2>
        <ul>
          {#each listed as m (m.name)}<li><a href={href('edit', m.name)} data-testid="open-{m.name}">{m.title}</a> <code class="muted">{m.name}</code></li>{/each}
        </ul>
      </nav>
    {/if}
  </div>
  {#if tags.length === 0}
    <div data-testid="start-no-tags"><InlineNotice kind="info">
      This project has no tags yet, so there is nothing to bind: <code>iron generate tag</code>, <code>iron probe</code>, or a text editor in <code>config/tags/</code> creates them. A mimic can still be created and drawn.
    </InlineNotice></div>
  {/if}
</section>

<style>
  .start {
    display: grid;
    align-content: start;
    gap: var(--space-3);
    width: min(100% - 2rem, 31rem);
    margin: var(--space-6) auto;
    padding: var(--space-5) var(--space-5) var(--space-5);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
    box-shadow: var(--shadow-raised);
  }
  h1 {
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
  }
  .back {
    color: var(--muted);
    font-size: var(--text-sm);
    text-decoration: none;
  }
  .back:hover {
    color: var(--text);
    text-decoration: underline;
  }
  .columns {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-6);
    margin-top: var(--space-2);
  }
  .open h2 {
    font-size: var(--text-md);
  }
  .open ul {
    margin: var(--space-2) 0 0;
    padding: 0;
    list-style: none;
  }
  .open li {
    display: flex;
    gap: var(--space-2);
    align-items: baseline;
    min-height: 1.75rem;
  }
  .open a {
    color: var(--text);
    font-weight: 600;
  }
</style>
