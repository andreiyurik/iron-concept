<script lang="ts">
  import { CommandFlow } from './commandflow.svelte';
  import CommandConfirm from './CommandConfirm.svelte';
  import Tabs from './kit/Tabs.svelte';
  import { href, router } from './route.svelte';
  import Panel from './kit/Panel.svelte';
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

  let tabName = $state('');
  let tabs = $derived(listed.map((m) => ({ id: m.name, label: m.title })));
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
    if (current) tabName = current.name;
  });

  $effect(() => {
    if (current && tabName && tabName !== current.name) router.go('mimics', tabName);
  });

  $effect(() => {
    void generation;
    void loadList();
  });

  $effect(() => {
    if (current) void loadDrawing(current.name);
  });
</script>

{#snippet drawing()}
  {#if problem}<p class="banner fault-text" role="alert">{problem}</p>{/if}
  <Mimic {svg} {states} onask={flow.ask} />
  <CommandConfirm {flow} />
{/snippet}

{#if listed.length === 0}
  <section class="empty" data-testid="no-mimics">
    <p class="muted">This project has no mimics.{#if !editable} Under iron dev, the editor creates one.{/if}</p>
    {#if editable}<a class="k-btn" data-variant="secondary" data-size="md" href={href('edit')} data-testid="mimic-new">New mimic</a>{/if}
  </section>
{:else if current}
  <div data-testid="mimic-screen">
    <Panel title={current.title}>
      {#snippet actions()}
        <span class="muted">process mimic</span>
        {#if editable}
          <a class="k-btn" data-variant="secondary" data-size="sm" href={href('edit', current.name)} data-testid="mimic-edit">Edit</a>
          <a class="k-btn" data-variant="ghost" data-size="sm" href={href('edit')} data-testid="mimic-new">New mimic</a>
        {/if}
      {/snippet}
      {#if listed.length > 1}
        <Tabs {tabs} bind:selected={tabName} label="Mimics" testid="mimic-tab">
          {#snippet children()}{@render drawing()}{/snippet}
        </Tabs>
      {:else}
        {@render drawing()}
      {/if}
    </Panel>
  </div>
{/if}

<style>
  .empty {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding: var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
</style>
