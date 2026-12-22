<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { CommandBoard } from './commandboard.svelte';
  import CommandControl from './CommandControl.svelte';
  import CommandJournal from './CommandJournal.svelte';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import Panel from './kit/Panel.svelte';
  import type { CommandDefinition, TagState } from './types';

  interface Props {
    states: Record<string, TagState | null>;
    scope?: (def: CommandDefinition) => boolean;
    title?: string;
    withJournal?: boolean;
    shared?: CommandBoard;
  }

  let { states, scope, title = 'Commands', withJournal = true, shared }: Props = $props();

  const board = untrack(() => shared) ?? new CommandBoard();
  let confirming = $state<string | null>(null);

  if (!untrack(() => shared)) onDestroy(board.start());

  function manualScopesOf(def: CommandDefinition): string[] {
    return [def.command.split('.')[0], def.command, ...def.rules.map((r) => r.rule)];
  }

  let view = $derived(board.view);
  let definitions = $derived((view?.definitions ?? []).filter((def) => !scope || scope(def)));
  let manual = $derived(
    (view?.manual ?? []).filter((m) => !scope || definitions.some((d) => manualScopesOf(d).includes(m.scope))),
  );
  let journal = $derived((view?.commands ?? []).filter((c) => !scope || definitions.some((d) => d.command === c.command)));

  function time(ts: number): string {
    return new Date(ts).toLocaleTimeString();
  }
</script>

<div data-testid="command-panel">
  <Panel {title}>
    <p class="muted write-path">WRITE path · every write is confirmed and journaled</p>
    {#if board.problem}
      <p class="banner fault-text" role="alert">{board.problem}</p>
    {/if}
    {#if view && !view.enabled}
      <p class="muted" data-testid="commands-disabled">{view.reason}</p>
    {:else if view}
      {#each manual as m (m.scope)}
        <p class="banner manual" data-testid="manual-scope" data-scope={m.scope}>
          <Badge tone="inverted">MANUAL</Badge>
          <span><code>{m.scope}</code> — rules here send nothing · by {m.identity} at {time(m.ts)}{#if m.reason}: {m.reason}{/if}</span>
          {#if view.manual_allowed}
            <Button size="sm" onclick={() => void board.setManual(m.scope, false)}>Resume automation</Button>
          {/if}
        </p>
      {/each}
      {#if scope && definitions.length === 0}
        <p class="muted" data-testid="no-commands">No command targets this tag.</p>
      {/if}
      {#each definitions as def (def.command)}
        <CommandControl {def} commands={view.commands} manualAllowed={view.manual_allowed} {states} bind:confirming onswitch={(rule, on) => void board.setManual(rule, on)} onrefresh={board.load} />
      {/each}
      {#if withJournal && (!scope || definitions.length > 0)}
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
