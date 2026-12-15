<script lang="ts">
  import type { Connection } from './live.svelte';
  import type { DevStatus } from './types';

  interface Props {
    site: string;
    now: number;
    connection: Connection;
    dev: DevStatus | null;
    identity: string;
    role: string;
    suspectSamples: number;
    onlogout: () => void;
  }

  let { site, now, connection, dev, identity, role, suspectSamples, onlogout }: Props = $props();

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
  <h1><span class="mark">IRON</span> <span class="site" data-testid="site">{site}</span></h1>
  <p class="clock" data-testid="clock">
    <time datetime={new Date(now).toISOString()}>{date} <b>{time}</b></time>
    {#if suspectSamples > 0}
      <span class="badge fault" data-testid="clock-trust" title="Samples carry a timestamp from a clock that may be wrong"
        >CLOCK SUSPECT · {suspectSamples} {suspectSamples === 1 ? 'tag' : 'tags'}</span
      >
    {:else}
      <span class="trust" data-testid="clock-trust" title="No sample is marked clock-suspect">samples trusted</span>
    {/if}
  </p>
  <p class="connection" class:lost role="status" data-testid="connection">
    {#if dev}<span class="dev" data-testid="dev-generation" title="iron dev: configuration {dev.config}"
        >dev · configuration {dev.generation}</span
      >{/if}
    {STATUS_TEXT[connection]}
  </p>
  <p class="who" data-testid="session">
    <span>{identity} · {role}</span>
    {#if identity !== 'local'}<button type="button" onclick={onlogout}>Log out</button>{/if}
  </p>
</header>

<style>
  .top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-5);
    padding: var(--space-1) var(--space-4);
    border-bottom: 1px solid var(--line);
    background: var(--surface);
    font-size: var(--text-sm);
  }
  h1 {
    margin-right: auto;
    font-size: var(--text-md);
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
  .clock,
  .connection,
  .who {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    color: var(--muted);
  }
  .clock time {
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }
  .connection.lost {
    color: var(--fault);
    font-weight: 700;
  }
  .who button {
    min-height: 1.5rem;
  }
</style>
