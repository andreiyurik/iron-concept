<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { CommandBoard } from './commandboard.svelte';
  import CommandControl from './CommandControl.svelte';
  import { CommandFlow } from './commandflow.svelte';
  import CommandJournal from './CommandJournal.svelte';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import Panel from './kit/Panel.svelte';
  import { humanize, tagLabel } from './display';
  import { link } from './link.svelte';
  import { href } from './route.svelte';
  import type { CommandDefinition, TagInfo, TagState, Words } from './types';

  interface Props {
    states: Record<string, TagState | null>;
    scope?: (def: CommandDefinition) => boolean;
    title?: string;
    tags: Map<string, TagInfo>;
    board?: CommandBoard;
    operator?: boolean;
    words?: Map<string, Words>;
  }

  let { states, tags, scope, title = 'Commands', board = new CommandBoard(), operator = false, words }: Props = $props();

  const flow = new CommandFlow();
  onDestroy(() => flow.close());

  onDestroy(untrack(() => board).start());

  function scopeName(scoped: string): string {
    if (definitions.some((d) => d.command === scoped)) return title;
    return scoped.includes('.') ? tagLabel(scoped) : humanize(scoped);
  }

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
    {#snippet actions()}{#if operator}<a class="k-link" href={href('commands')}>Commands ›</a>{/if}{/snippet}
    <fieldset disabled={link.blind}>
    {#if !operator}<p class="muted write-path">WRITE path · every write is confirmed and journaled</p>{/if}
    {#if board.problem}
      <p class="banner fault-text" role="alert">{board.problem}</p>
    {/if}
    {#if board.switchRefusal}
      <p class="banner fault-text" role="alert" data-testid="manual-error">{board.switchRefusal}</p>
    {/if}
    {#if view && !view.enabled}
      <p class="muted" data-testid="commands-disabled">{view.reason}</p>
    {:else if view}
      {#each manual as m (m.scope)}
        <p class="banner manual" data-testid="manual-scope" data-scope={m.scope}>
          <Badge tone="inverted">MANUAL</Badge>
          <span>{#if operator}{scopeName(m.scope)}{:else}<code>{m.scope}</code>{/if} — rules here send nothing · by {m.identity} at {time(m.ts)}{#if m.reason}: {m.reason}{/if}</span>
          {#if view.manual_allowed}
            <Button size="sm" onclick={() => void board.setManual(m.scope, false)}>Resume automation</Button>
          {/if}
        </p>
      {/each}
      {#if scope && definitions.length === 0}
        <p class="muted" data-testid="no-commands">No command targets this tag.</p>
      {/if}
      {#each definitions as def (def.command)}
        <CommandControl {def} {tags} {words} name={operator ? title : undefined} commands={view.commands} manualAllowed={view.manual_allowed} {states} {flow} onswitch={(rule, on) => void board.setManual(rule, on)} onrefresh={board.load} />
      {/each}
      {#if !operator && (!scope || definitions.length > 0)}
        <h3 class="subheading">Journal</h3>
        {#if journal.length === 0}
          <p class="muted">No commands yet.</p>
        {:else}
          <CommandJournal {journal} />
        {/if}
      {/if}
    {:else if link.blind}
      <p class="muted">No live data: the commands cannot be read.</p>
    {/if}
    </fieldset>
  </Panel>
</div>

<style>
  fieldset {
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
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
