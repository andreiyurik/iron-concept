<script lang="ts">
  import { Live } from './lib/live.svelte';
  import AlarmList from './lib/AlarmList.svelte';
  import CommandPanel from './lib/CommandPanel.svelte';
  import DevOverlay from './lib/DevOverlay.svelte';
  import TagCard from './lib/TagCard.svelte';
  import type { TagInfo } from './lib/types';

  const live = new Live();
  void live.start();

  interface Group {
    name: string;
    tags: TagInfo[];
  }

  interface Area {
    name: string;
    groups: Group[];
  }

  function objectOf(path: string): string {
    const parts = path.split('.');
    return parts.slice(1, -1).join('.');
  }

  let areas = $derived.by(() => {
    const byArea = new Map<string, Map<string, TagInfo[]>>();
    for (const tag of live.tags) {
      const groups = byArea.get(tag.area) ?? new Map<string, TagInfo[]>();
      const object = objectOf(tag.path);
      groups.set(object, [...(groups.get(object) ?? []), tag]);
      byArea.set(tag.area, groups);
    }
    const out: Area[] = [];
    for (const [name, groups] of byArea) {
      out.push({ name, groups: [...groups].map(([g, tags]) => ({ name: g, tags })) });
    }
    return out;
  });

  let status = $derived(
    { connecting: 'connecting…', live: 'live', reconnecting: 'connection lost — reconnecting…', incompatible: 'incompatible server' }[
      live.connection
    ],
  );
</script>

<header class="top">
  <h1>IRON <span class="site">{live.site}</span></h1>
  <p class="connection {live.connection}" role="status" data-testid="connection">
    {#if live.dev}<span class="dev" data-testid="dev-generation" title="iron dev: configuration {live.dev.config}"
        >dev · configuration {live.dev.generation}</span
      >{/if}
    {status}
  </p>
</header>

{#if live.dev && live.dev.status !== 'ok'}
  <DevOverlay dev={live.dev} />
{/if}

<main>
  {#if live.problem}
    <p class="problem" role="alert">{live.problem}</p>
  {/if}

  <AlarmList alarms={Object.values(live.alarms)} flood={live.flood} onacknowledge={(a) => live.act(a, 'acknowledge')} />

  <CommandPanel states={live.states} />

  {#each areas as area (area.name)}
    <section class="area" aria-labelledby="area-{area.name}" data-testid="area-{area.name}">
      <h2 id="area-{area.name}">{area.name}</h2>
      {#each area.groups as group (group.name)}
        {#if group.name}<h3>{group.name}</h3>{/if}
        <div class="grid">
          {#each group.tags as tag (tag.path)}
            <TagCard {tag} state={live.states[tag.path] ?? null} points={live.series[tag.path] ?? []} now={live.now} />
          {/each}
        </div>
      {/each}
    </section>
  {/each}
</main>

<style>
  .top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 0.6rem 1.25rem;
    border-bottom: 1px solid var(--line);
    background: var(--panel);
  }
  h1 {
    margin: 0;
    font-size: 1.2rem;
    letter-spacing: 0.05em;
  }
  .site {
    font-weight: 400;
    color: var(--muted);
    margin-left: 0.5rem;
  }
  .connection {
    margin: 0;
    font-size: 0.85rem;
  }
  .dev {
    color: var(--muted);
    margin-right: 0.75rem;
  }
  .connection.live {
    color: var(--good);
  }
  .connection.reconnecting,
  .connection.incompatible {
    color: var(--alarm);
    font-weight: 700;
  }
  main {
    padding: 1rem 1.25rem 2rem;
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
  }
  .problem {
    margin: 0;
    color: var(--alarm);
  }
  .area h2 {
    font-size: 1.05rem;
    margin: 0 0 0.5rem;
  }
  .area h3 {
    font-size: 0.95rem;
    color: var(--muted);
    margin: 0.75rem 0 0.4rem;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 0.75rem;
  }
</style>
