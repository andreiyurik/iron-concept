<script lang="ts">
  import type { Connection } from './live.svelte';
  import type { DevStatus } from './types';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import { link } from './link.svelte';

  interface Props {
    site: string;
    simulation: boolean;
    now: number;
    connection: Connection;
    loading: boolean;
    dev: DevStatus | null;
    identity: string;
    role: string;
    suspectSamples: number;
    onlogout: () => void;
  }

  let { site, simulation, now, connection, loading, dev, identity, role, suspectSamples, onlogout }: Props = $props();

  const SIMULATION = 'Simulation: the values are invented, and commands reach no equipment.';

  const STATUS_TEXT: Record<Connection, string> = {
    connecting: 'connecting…',
    live: 'live',
    applying: 'applying…',
    reconnecting: 'connection lost — reconnecting…',
    incompatible: 'incompatible server',
  };

  let lost = $derived(connection === 'reconnecting' || connection === 'incompatible');
  let date = $derived(new Date(now).toLocaleDateString('en-CA'));
  let time = $derived(new Date(now).toLocaleTimeString('en-GB'));
</script>

<header class="top">
  <h1><span class="mark">IRON</span><span class="site" data-testid="site">{site}</span></h1>
  {#if simulation}
    <p class="simulation" title={SIMULATION} data-testid="simulation"><span aria-hidden="true">SIMULATION</span><span class="visually-hidden">{SIMULATION}</span></p>
  {/if}
  <p class="clock" data-testid="clock">
    <time datetime={new Date(now).toISOString()}>{date} <b>{time}</b></time>
    {#if suspectSamples > 0}
      <Badge tone="fault" testid="clock-trust" title="Samples carry a timestamp from a clock that may be wrong"
        >CLOCK SUSPECT · {suspectSamples} {suspectSamples === 1 ? 'tag' : 'tags'}</Badge
      >
    {:else if !link.blind}
      <span class="trust" data-testid="clock-trust" title="No sample is marked clock-suspect">samples trusted</span>
    {/if}
  </p>
  <p class="connection" class:lost role="status" data-testid="connection">
    {#if dev}<span class="dev" data-testid="dev-generation" title="iron dev: configuration {dev.config}"
        >dev · configuration {dev.generation}</span
      >{/if}
    {loading && link.blind ? 'loading the current state…' : STATUS_TEXT[connection]}
  </p>
  <p class="who" data-testid="session">
    <span>{identity} · {role}</span>
    {#if identity !== 'local'}<Button variant="ghost" size="sm" onclick={onlogout}>Log out</Button>{/if}
  </p>
</header>

<style>
  .top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-5);
    min-height: var(--control-lg);
    padding: var(--space-1) var(--space-3);
    border-bottom: 1px solid var(--line);
    background: var(--surface);
    font-size: var(--type-body);
  }
  h1 {
    display: flex;
    align-items: baseline;
    gap: var(--space-3);
    margin-right: auto;
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
  }
  .mark {
    font-weight: var(--weight-bold);
    letter-spacing: 0.12em;
  }
  .site {
    color: var(--muted);
    font-size: var(--text-md);
    font-weight: var(--weight-regular);
  }
  .simulation {
    position: relative;
    padding: var(--space-1) var(--space-2);
    border: 2px dashed var(--text);
    border-radius: var(--radius-xs);
    font: var(--weight-bold) var(--type-body) / 1 var(--font-sans);
    letter-spacing: 0.08em;
    white-space: nowrap;
  }
  .clock,
  .connection,
  .who {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--muted);
  }
  .clock time {
    color: var(--text);
  }
  .connection.lost {
    color: var(--fault);
    font-weight: var(--weight-bold);
  }
</style>
