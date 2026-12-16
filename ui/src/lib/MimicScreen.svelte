<script lang="ts">
  import { CommandFlow } from './commandflow.svelte';
  import CommandConfirm from './CommandConfirm.svelte';
  import { href } from './route.svelte';
  import Mimic from './Mimic.svelte';
  import { getInBackground } from './session';
  import type { TagState } from './types';

  interface Listed {
    name: string;
    title: string;
  }

  interface Props {
    states: Record<string, TagState | null>;
    generation: number;
    param: string;
    editable: boolean;
  }

  let { states, generation, param, editable }: Props = $props();

  let listed = $state<Listed[]>([]);
  let svg = $state('');
  let problem = $state('');
  const flow = new CommandFlow();
  let drawings = 0;

  let current = $derived(listed.find((m) => m.name === param) ?? listed[0] ?? null);

  async function loadList(): Promise<void> {
    try {
      const answer = await getInBackground('/api/v1/mimics');
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      listed = ((await answer.json()) as { mimics: Listed[] }).mimics;
    } catch (e) {
      problem = `Cannot read the mimics (${String(e)}).`;
    }
  }

  async function loadDrawing(name: string): Promise<void> {
    const asked = ++drawings;
    try {
      const answer = await getInBackground(`/api/v1/mimics/${encodeURIComponent(name)}`);
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      const text = await answer.text();
      if (asked !== drawings) return;
      svg = text;
      problem = '';
    } catch (e) {
      if (asked === drawings) problem = `Cannot read the mimic ${name} (${String(e)}).`;
    }
  }

  $effect(() => {
    void generation;
    void loadList();
  });

  $effect(() => {
    if (current) void loadDrawing(current.name);
  });
</script>

{#if listed.length === 0}
  <section class="panel empty" data-testid="no-mimics">
    <p class="muted">This project has no mimics.{#if !editable} Under iron dev, the editor creates one.{/if}</p>
    {#if editable}<a class="edit" href={href('edit')} data-testid="mimic-new">New mimic</a>{/if}
  </section>
{:else if current}
  <section class="panel" aria-labelledby="mimic-heading" data-testid="mimic-screen">
    <h2 class="panel-title" id="mimic-heading">
      {current.title}
      <span class="muted">process mimic</span>
      {#if editable}<a class="edit" href={href('edit', current.name)} data-testid="mimic-edit">Edit</a><a class="edit new" href={href('edit')} data-testid="mimic-new">New mimic</a>{/if}
    </h2>
    {#if listed.length > 1}
      <nav class="tabs" aria-label="Mimics">
        {#each listed as m (m.name)}
          <a href="{href('mimics', m.name)}" aria-current={m.name === current.name ? 'page' : undefined}>{m.title}</a>
        {/each}
      </nav>
    {/if}
    {#if problem}<p class="banner fault-text" role="alert">{problem}</p>{/if}
    <Mimic {svg} {states} onask={flow.ask} />
    <CommandConfirm {flow} />
  </section>
{/if}

<style>
  .tabs {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
  }
  .tabs a {
    padding: var(--space-1) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    color: var(--text);
    text-decoration: none;
  }
  .tabs a[aria-current='page'] {
    border-color: var(--text);
    font-weight: 700;
  }
  .edit {
    margin-left: auto;
    padding: var(--space-1) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--text);
    font-size: var(--text-sm);
    font-weight: 600;
    text-decoration: none;
  }
  .edit:hover {
    border-color: var(--muted);
  }
  .edit.new {
    margin-left: 0;
  }
  .empty {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }
</style>
