<script lang="ts">
  import { Live } from './lib/live.svelte';
  import AlarmList from './lib/AlarmList.svelte';
  import CommandPanel from './lib/CommandPanel.svelte';
  import DevOverlay from './lib/DevOverlay.svelte';
  import Login from './lib/Login.svelte';
  import MimicScreen from './lib/MimicScreen.svelte';
  import TagCard from './lib/TagCard.svelte';
  import type { TagInfo } from './lib/types';

  interface Session {
    identity: string;
    role: string;
  }

  const live = new Live();
  let session = $state<Session | null | undefined>(undefined);

  async function enter(): Promise<void> {
    const answer = await fetch('/api/v1/session');
    session = answer.ok ? ((await answer.json()) as Session) : null;
    if (session) void live.start();
  }
  void enter();

  async function logout(): Promise<void> {
    await fetch('/api/v1/logout', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}' });
    location.reload();
  }

  interface Group {
    name: string;
    tags: TagInfo[];
  }

  interface Area {
    name: string;
    count: number;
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
      const grouped = [...groups].map(([g, tags]) => ({ name: g, tags }));
      out.push({ name, count: grouped.reduce((n, g) => n + g.tags.length, 0), groups: grouped });
    }
    return out;
  });

  let status = $derived(
    { connecting: 'connecting…', live: 'live', reconnecting: 'connection lost — reconnecting…', incompatible: 'incompatible server' }[
      live.connection
    ],
  );
</script>

{#if session === null}
  <Login onlogin={enter} />
{:else if session}
  <div class="chrome">
    <header class="top">
      <h1><span class="mark">IRON</span> <span class="site">{live.site}</span></h1>
      <p class="connection" class:lost={live.connection === 'reconnecting' || live.connection === 'incompatible'} role="status" data-testid="connection">
        {#if live.dev}<span class="dev" data-testid="dev-generation" title="iron dev: configuration {live.dev.config}"
            >dev · configuration {live.dev.generation}</span
          >{/if}
        {status}
      </p>
      <p class="who" data-testid="session">
        <span>{session.identity} · {session.role}</span>
        {#if session.identity !== 'local'}<button type="button" onclick={logout}>Log out</button>{/if}
      </p>
    </header>
    {#if live.dev && live.dev.status !== 'ok'}
      <DevOverlay dev={live.dev} />
    {/if}
  </div>

  <main>
    {#if live.problem}
      <p class="banner fault-text" role="alert">{live.problem}</p>
    {/if}

    <AlarmList alarms={Object.values(live.alarms)} flood={live.flood} onacknowledge={(a) => live.act(a, 'acknowledge')} />

    <MimicScreen states={live.states} generation={live.dev?.generation ?? 0} />

    {#each areas as area (area.name)}
      <section class="panel area" aria-labelledby="area-{area.name}" data-testid="area-{area.name}">
        <h2 class="panel-title" id="area-{area.name}">
          {area.name}
          <span class="muted">{area.count} {area.count === 1 ? 'tag' : 'tags'}</span>
        </h2>
        {#each area.groups as group (group.name)}
          {#if group.name}<h3 class="subheading">{group.name}</h3>{/if}
          <div class="grid">
            {#each group.tags as tag (tag.path)}
              <TagCard {tag} state={live.states[tag.path] ?? null} points={live.series[tag.path] ?? []} now={live.now} />
            {/each}
          </div>
        {/each}
      </section>
    {/each}

    <CommandPanel states={live.states} />
  </main>
{/if}

<style>
  .chrome {
    position: sticky;
    top: 0;
    z-index: 20;
  }
  .top {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-2) var(--space-5);
    padding: var(--space-3) var(--space-5);
    border-bottom: 1px solid var(--line);
    background: var(--surface);
  }
  h1 {
    font-size: var(--text-lg);
    font-weight: 600;
  }
  .mark {
    font-weight: 800;
    letter-spacing: 0.12em;
  }
  .site {
    margin-left: var(--space-2);
    color: var(--muted);
  }
  .connection,
  .who {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .connection.lost {
    color: var(--fault);
    font-weight: 700;
  }
  main {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
    max-width: 1600px;
    margin: 0 auto;
    padding: var(--space-5);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 210px), 1fr));
    gap: var(--space-3);
  }
  @media (max-width: 640px) {
    main {
      padding: var(--space-3);
      gap: var(--space-4);
    }
    .top {
      padding: var(--space-2) var(--space-3);
    }
  }
</style>
