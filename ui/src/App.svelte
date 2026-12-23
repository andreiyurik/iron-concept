<script lang="ts">
  import BlindStrip from './lib/BlindStrip.svelte';
  import { link } from './lib/link.svelte';
  import { Live } from './lib/live.svelte';
  import { areasOf } from './lib/areas';
  import { humanize } from './lib/display';
  import { router } from './lib/route.svelte';
  import { navigation } from './lib/screens';
  import AlarmBanner from './lib/AlarmBanner.svelte';
  import AlarmScreen from './lib/AlarmScreen.svelte';
  import AreaScreen from './lib/AreaScreen.svelte';
  import CommandPanel from './lib/CommandPanel.svelte';
  import DashboardScreen from './lib/DashboardScreen.svelte';
  import DevOverlay from './lib/DevOverlay.svelte';
  import Editor from './lib/editor/Editor.svelte';
  import EditorStart from './lib/editor/EditorStart.svelte';
  import { EDITOR_NEEDS, editorGate } from './lib/editor/gate';
  import Faceplate from './lib/Faceplate.svelte';
  import KitGallery from './lib/kit/gallery/KitGallery.svelte';
  import Login from './lib/Login.svelte';
  import MimicScreen from './lib/MimicScreen.svelte';
  import Nav from './lib/Nav.svelte';
  import Overview from './lib/Overview.svelte';
  import TopBar from './lib/TopBar.svelte';
  import { unsettled } from './lib/unsettled.svelte';
  import UnsettledStrip from './lib/UnsettledStrip.svelte';
  import TrendScreen from './lib/TrendScreen.svelte';

  interface Session {
    identity: string;
    role: string;
  }

  const live = new Live();
  let session = $state<Session | null | undefined>(undefined);
  let selected = $state<string | null>(null);

  async function enter(): Promise<void> {
    const answer = await fetch('/api/v1/session');
    session = answer.ok ? ((await answer.json()) as Session) : null;
    unsettled.sender = session?.identity ?? '';
    if (session) void live.start();
  }
  void enter();

  async function logout(): Promise<void> {
    await fetch('/api/v1/logout', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}' });
    location.reload();
  }

  let areas = $derived(areasOf(live.tags));
  let route = $derived(router.current);
  let [shownName, allTags] = $derived(route.param.split('/'));
  let area = $derived(route.screen === 'area' ? areas.find((a) => a.name === shownName) : undefined);
  let dashboard = $derived(
    route.screen === 'area' || route.screen === 'dashboard' ? live.dashboards.find((d) => d.name === shownName) : undefined,
  );
  let faceplateTag = $derived(selected ? live.byPath.get(selected) : undefined);
  let suspectSamples = $derived(Object.values(live.states).filter((s) => s?.clock_suspect).length);
  let alarms = $derived(Object.values(live.alarms));
  let gate = $derived(editorGate(session?.role ?? '', live.dev !== null, live.connection));

  let shownScreen = $derived(route.screen === 'area' || route.screen === 'dashboard' ? `${route.screen}/${route.param}` : route.screen);
  let previousScreen = '';
  $effect(() => {
    if (shownScreen === previousScreen) return;
    previousScreen = shownScreen;
    selected = null;
  });
</script>

{#if session === null}
  <Login onlogin={enter} />
{:else if session}
  <div class="shell" class:blind={link.blind}>
    <TopBar
      site={live.site}
      simulation={live.simulation}
      now={live.now}
      connection={live.connection}
      loading={live.loading}
      dev={live.dev}
      identity={session.identity}
      role={session.role}
      {suspectSamples}
      onlogout={logout}
    />
    {#if link.blind && live.connection !== 'connecting'}<BlindStrip now={live.now} />{/if}
    <UnsettledStrip now={live.now} />
    <AlarmBanner {alarms} flood={live.flood} now={live.now} />
    {#if live.dev && live.dev.status !== 'ok'}
      <DevOverlay dev={live.dev} />
    {/if}

    {#if route.screen === 'edit'}
      {#if gate === 'open' && route.param}
        {#key route.param}
          <Editor name={route.param} {live} />
        {/key}
      {:else if gate === 'open'}
        <div class="start"><EditorStart tags={live.tags} /></div>
      {:else}
        <p class="banner gate" role="alert" data-testid="editor-refused">
          {gate === 'wait' ? 'Connecting…' : EDITOR_NEEDS}
        </p>
      {/if}
    {:else}
    <div class="body">
      <Nav items={navigation(areas, live.dashboards)} {route} />
      <main data-testid="screen-{route.screen}">
        {#each [live.problem, live.dashboardsProblem].filter((p) => p !== '') as problem (problem)}
          <p class="banner fault-text" role="alert">{problem}</p>
        {/each}

        {#if dashboard && !(area && allTags === 'all')}
          {#key shownScreen}
            <DashboardScreen {dashboard} {live} {alarms} tagCount={area?.tags.length ?? 0} {selected} onselect={(path) => (selected = path)} />
          {/key}
        {:else if route.screen === 'dashboard'}
          <p class="banner" data-testid="no-dashboard">This project has no dashboard named {shownName}.</p>
        {:else if route.screen === 'area' && area}
          <AreaScreen {area} states={live.states} series={live.series} {alarms} now={live.now} {selected} screen={dashboard ? (dashboard.title ?? humanize(dashboard.name)) : undefined} onselect={(path) => (selected = path)} />
        {:else if route.screen === 'trends'}
          <TrendScreen {areas} byPath={live.byPath} param={route.param} />
        {:else if route.screen === 'alarms'}
          <AlarmScreen
            {alarms}
            flood={live.flood}
            tags={live.byPath}
            states={live.states}
            now={live.now}
            onacknowledge={(a) => live.act(a, 'acknowledge')}
            onselect={(path) => (selected = path)}
          />
        {:else if route.screen === 'mimics'}
          <MimicScreen states={live.states} tags={live.byPath} generation={live.dev?.generation ?? 0} param={route.param} editable={gate === 'open'} />
        {:else if route.screen === 'kit' && live.dev}
          <KitGallery page={route.param} />
        {:else if route.screen === 'commands'}
          <CommandPanel states={live.states} tags={live.byPath} />
        {:else}
          <Overview {areas} states={live.states} {alarms} />
          {#if areas.length === 1 && live.dashboards.length === 0}
            <AreaScreen area={areas[0]} states={live.states} series={live.series} {alarms} now={live.now} {selected} onselect={(path) => (selected = path)} />
          {/if}
        {/if}
      </main>
      {#if faceplateTag}
        <div class="side">
          {#key faceplateTag.path}
          <Faceplate
            tag={faceplateTag}
            tags={live.byPath}
            states={live.states}
            points={live.series[faceplateTag.path] ?? []}
            alarms={alarms.filter((a) => a.tag === faceplateTag.path)}
            now={live.now}
            onclose={() => (selected = null)}
          />
          {/key}
        </div>
      {/if}
    </div>
    {/if}
  </div>
{/if}

<style>
  .shell {
    display: flex;
    flex-direction: column;
    height: 100dvh;
  }
  .gate {
    margin: var(--space-4);
  }
  .start {
    flex: 1;
    overflow: auto;
    padding: 0 var(--space-4);
  }
  .body {
    display: flex;
    flex: 1;
    min-height: 0;
  }
  main {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 0;
    padding: var(--space-3);
    overflow: auto;
  }
  .side {
    flex: none;
    width: 26rem;
    overflow: auto;
    border-left: 1px solid var(--line);
    background: var(--bg);
  }
  @media (max-width: 720px) {
    .body {
      flex-direction: column;
    }
    .side {
      position: fixed;
      inset: 0;
      z-index: 30;
      width: auto;
      border: none;
    }
  }
</style>
