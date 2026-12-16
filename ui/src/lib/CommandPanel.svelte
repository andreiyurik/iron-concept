<script lang="ts">
  import { onDestroy } from 'svelte';
  import CommandControl from './CommandControl.svelte';
  import CommandJournal from './CommandJournal.svelte';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import Panel from './kit/Panel.svelte';
  import { getInBackground } from './session';
  import type { CommandDefinition, CommandsView, TagState } from './types';

  let { states, scope }: { states: Record<string, TagState | null>; scope?: (def: CommandDefinition) => boolean } = $props();

  const OPEN_POLL_MS = 500;
  const IDLE_POLL_MS = 3000;

  let view = $state<CommandsView | null>(null);
  let problem = $state('');
  let confirming = $state<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let stopped = false;

  async function load(): Promise<boolean> {
    try {
      const answer = await getInBackground('/api/v1/commands');
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      view = (await answer.json()) as CommandsView;
      problem = '';
      return true;
    } catch (e) {
      problem = `Cannot read the command journal (${String(e)}); retrying.`;
      return false;
    }
  }

  function manualScopesOf(def: CommandDefinition): string[] {
    return [def.command.split('.')[0], def.command, ...def.rules.map((r) => r.rule)];
  }

  let definitions = $derived((view?.definitions ?? []).filter((def) => !scope || scope(def)));
  let manual = $derived(
    (view?.manual ?? []).filter((m) => !scope || definitions.some((d) => manualScopesOf(d).includes(m.scope))),
  );
  let journal = $derived((view?.commands ?? []).filter((c) => !scope || definitions.some((d) => d.command === c.command)));

  function anyOpen(): boolean {
    return (view?.commands ?? []).some((c) => !c.final);
  }

  async function poll(): Promise<void> {
    await load();
    if (stopped) return;
    timer = setTimeout(() => void poll(), anyOpen() ? OPEN_POLL_MS : IDLE_POLL_MS);
  }

  void poll();

  onDestroy(() => {
    stopped = true;
    if (timer) clearTimeout(timer);
  });

  async function setManual(scope: string, manual: boolean): Promise<void> {
    problem = '';
    try {
      const answer = await fetch('/api/v1/manual', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ scope, manual }),
      });
      if (!answer.ok) {
        const body = (await answer.json()) as { error?: { code: string; message: string } };
        problem = body.error ? `${body.error.code}: ${body.error.message}` : `HTTP ${answer.status}`;
      }
    } catch (e) {
      problem = `No answer from the server (${String(e)}); manual mode may not have changed.`;
    }
    await load();
  }

  function time(ts: number): string {
    return new Date(ts).toLocaleTimeString();
  }
</script>

<div data-testid="command-panel">
  <Panel title="Commands">
    <p class="muted write-path">WRITE path · every write is confirmed and journaled</p>
    {#if problem}
      <p class="banner fault-text" role="alert">{problem}</p>
    {/if}
    {#if view && !view.enabled}
      <p class="muted" data-testid="commands-disabled">{view.reason}</p>
    {:else if view}
      {#each manual as m (m.scope)}
        <p class="banner manual" data-testid="manual-scope" data-scope={m.scope}>
          <Badge tone="inverted">MANUAL</Badge>
          <span><code>{m.scope}</code> — rules here send nothing · by {m.identity} at {time(m.ts)}{#if m.reason}: {m.reason}{/if}</span>
          {#if view.manual_allowed}
            <Button size="sm" onclick={() => void setManual(m.scope, false)}>Resume automation</Button>
          {/if}
        </p>
      {/each}
      {#if scope && definitions.length === 0}
        <p class="muted" data-testid="no-commands">No command targets this tag.</p>
      {/if}
      {#each definitions as def (def.command)}
        <CommandControl {def} commands={view.commands} manualAllowed={view.manual_allowed} {states} bind:confirming onswitch={(rule, on) => void setManual(rule, on)} onrefresh={load} />
      {/each}
      {#if !scope || definitions.length > 0}
        <h3 class="subheading">Journal</h3>
        {#if journal.length === 0}
          <p class="muted">No commands yet.</p>
        {:else}
          <CommandJournal {journal} />
        {/if}
      {/if}
    {/if}
  </Panel>
</div>

<style>
  .write-path {
    margin-bottom: var(--space-3);
  }
  .manual {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    margin-bottom: var(--space-3);
    border-left-color: var(--text);
  }
</style>
