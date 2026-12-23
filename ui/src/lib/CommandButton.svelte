<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { feedbackText } from './command';
  import type { CommandBoard } from './commandboard.svelte';
  import CommandConfirm from './CommandConfirm.svelte';
  import { CommandFlow } from './commandflow.svelte';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import NotCurrent from './NotCurrent.svelte';
  import type { CommandChoice, TagInfo, TagState, Words } from './types';

  interface Props {
    command: string;
    buttons: CommandChoice[];
    title: string;
    board: CommandBoard;
    states: Record<string, TagState | null>;
    tags: Map<string, TagInfo>;
    words: Map<string, Words>;
  }

  let { command, buttons, title, board, states, tags, words }: Props = $props();

  const flow = new CommandFlow();
  onDestroy(untrack(() => board).start());

  let def = $derived(board.definition(command));
  let refused = $derived(board.refusal(command));

  function labelOf(value: number | boolean | null): string | undefined {
    return buttons.find((b) => b.value === value)?.label;
  }
</script>

<article class="card" data-testid="button-{command}">
  <header>
    <h4>{title}</h4>
    <NotCurrent />
    {#each def?.rules ?? [] as rule (rule.rule)}
      <Badge tone={rule.manual ? 'inverted' : 'neutral'} title={rule.rule}>{rule.manual ? 'MANUAL' : 'AUTO'}</Badge>
    {/each}
  </header>
  <div class="buttons">
    {#each buttons as button, index (index)}
      <Button size="lg" disabled={refused !== '' || flow.pending !== null || flow.sending} onclick={() => flow.ask(command, button.value)} testid="ask-{button.value}">{button.label}…</Button>
    {/each}
  </div>
  {#if refused}
    <p class="muted">{refused}</p>
  {:else if def?.feedback_tag}
    <p class="muted">Now: <strong data-testid="now">{feedbackText(def, states, tags, words)}</strong></p>
  {/if}
  <div><CommandConfirm {flow} name={() => title} unitOf={() => def?.unit ?? null} {labelOf} /></div>
</article>

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--control-sm);
  }
  h4 {
    flex: 1;
    font-size: var(--type-body);
    font-weight: var(--weight-semibold);
    line-height: 1.25;
    overflow-wrap: anywhere;
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .buttons > :global(.k-btn) {
    flex: 1 1 6rem;
  }
</style>
