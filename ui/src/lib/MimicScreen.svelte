<script lang="ts">
  import { onDestroy } from 'svelte';
  import { describe, shown, submitCommand, unsuccessful } from './command';
  import Mimic from './Mimic.svelte';
  import { getInBackground } from './session';
  import type { CommandEntry, TagState } from './types';

  interface Listed {
    name: string;
    title: string;
  }

  interface Pending {
    command: string;
    value: number | boolean;
    requestId: string;
  }

  const POLL_MS = 500;

  let { states, generation }: { states: Record<string, TagState | null>; generation: number } = $props();

  let listed = $state<Listed[]>([]);
  let chosen = $state(readHash());
  let svg = $state('');
  let problem = $state('');
  let pending = $state<Pending | null>(null);
  let sending = $state(false);
  let refusal = $state('');
  let entry = $state<CommandEntry | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;

  let current = $derived(listed.find((m) => m.name === chosen) ?? listed[0] ?? null);

  function readHash(): string {
    try {
      return decodeURIComponent(location.hash.replace(/^#mimic\//, ''));
    } catch {
      return '';
    }
  }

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
    try {
      const answer = await getInBackground(`/api/v1/mimics/${encodeURIComponent(name)}`);
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      const text = await answer.text();
      if (current?.name !== name) return;
      svg = text;
      problem = '';
    } catch (e) {
      problem = `Cannot read the mimic ${name} (${String(e)}).`;
    }
  }

  $effect(() => {
    void generation;
    void loadList();
  });

  $effect(() => {
    if (current) void loadDrawing(current.name);
  });

  function stopFollowing(): void {
    if (timer) clearTimeout(timer);
    timer = null;
  }

  function ask(command: string, value: number | boolean): void {
    stopFollowing();
    refusal = '';
    entry = null;
    pending = { command, value, requestId: crypto.randomUUID() };
  }

  async function follow(id: string): Promise<void> {
    let followed: CommandEntry;
    try {
      const answer = await getInBackground(`/api/v1/commands/${encodeURIComponent(id)}`);
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      followed = ((await answer.json()) as { command: CommandEntry }).command;
    } catch {
      if (entry?.id === id) refusal = 'Cannot read the command record; it is in the command journal.';
      return;
    }
    if (entry?.id !== id) return;
    entry = followed;
    if (!followed.final) timer = setTimeout(() => void follow(id), POLL_MS);
  }

  async function confirm(): Promise<void> {
    if (!pending) return;
    sending = true;
    const result = await submitCommand(pending.command, pending.value, pending.requestId);
    stopFollowing();
    refusal = result.refusal;
    entry = result.entry;
    if (!result.transportFailed) pending = null;
    sending = false;
    if (result.entry) void follow(result.entry.id);
  }

  function onhash(): void {
    chosen = readHash();
  }

  onDestroy(() => {
    stopFollowing();
  });
</script>

<svelte:window onhashchange={onhash} />

{#if listed.length > 0 && current}
  <section class="panel" aria-labelledby="mimic-heading" data-testid="mimic-screen">
    <h2 class="panel-title" id="mimic-heading">
      {current.title}
      <span class="muted">process mimic</span>
    </h2>
    {#if listed.length > 1}
      <nav class="tabs" aria-label="Mimics">
        {#each listed as m (m.name)}
          <a href="#mimic/{encodeURIComponent(m.name)}" aria-current={m.name === current.name ? 'page' : undefined}>{m.title}</a>
        {/each}
      </nav>
    {/if}
    {#if problem}<p class="banner fault-text" role="alert">{problem}</p>{/if}
    <Mimic {svg} {states} onask={ask} />
    {#if pending}
      <div class="banner confirm" role="alertdialog" aria-label="Confirm {pending.command}" data-testid="mimic-confirm">
        <p>Send <code>{pending.command}</code> = <strong>{shown(pending.value, null)}</strong>. This writes to the device.</p>
        <button type="button" class="primary" onclick={() => void confirm()} disabled={sending} data-testid="mimic-confirm-button">Confirm</button>
        <button type="button" onclick={() => (pending = null)} disabled={sending}>Cancel</button>
      </div>
    {/if}
    {#if refusal}<p class="banner fault-text" role="alert" data-testid="mimic-command-error">{refusal}</p>{/if}
    {#if entry}
      <p class="state" class:fault-text={unsuccessful(entry)} aria-live="polite" data-testid="mimic-command-state" data-state={entry.state}>
        <span class="badge" class:fault={unsuccessful(entry)}>{entry.state}</span>
        <code>{entry.command}</code> = {shown(entry.value, null)} · {describe(entry)}
      </p>
    {/if}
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
  .confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    margin-top: var(--space-3);
    border-left-color: var(--text);
  }
  .confirm p {
    flex-basis: 100%;
  }
  .state {
    margin-top: var(--space-3);
    font-size: var(--text-sm);
  }
</style>
