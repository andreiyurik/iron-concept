<script lang="ts">
  import { shown } from './command';
  import type { CommandBoard } from './commandboard.svelte';
  import CommandConfirm from './CommandConfirm.svelte';
  import { CommandFlow } from './commandflow.svelte';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import type { TagState } from './types';

  interface Props {
    command: string;
    value: number | boolean;
    title: string;
    label: string | null;
    board: CommandBoard;
    states: Record<string, TagState | null>;
  }

  let { command, value, title, label, board, states }: Props = $props();

  const flow = new CommandFlow();

  let def = $derived(board.view?.definitions.find((d) => d.command === command) ?? null);
  let unit = $derived(def?.unit ?? null);
  let feedback = $derived(def?.feedback_tag ? (states[def.feedback_tag] ?? null) : null);
  let refused = $derived.by(() => {
    if (!board.view) return board.problem || 'Reading the commands…';
    if (!board.view.enabled) return board.view.reason ?? 'Commands are not enabled.';
    if (!def) return 'The server has no such command.';
    return def.allowed ? '' : `This command needs the ${def.requires_role} role.`;
  });
  let summary = $derived.by(() => {
    const sends = `sends ${shown(value, unit)}`;
    if (!def?.feedback_tag) return sends;
    return `${sends} · now ${feedback && feedback.quality !== 'BAD' ? shown(feedback.value, unit) : '—'}`;
  });
</script>

<article class="card" data-testid="button-{command}={value}">
  <header>
    <h4 title={command}>{title}</h4>
    {#each def?.rules ?? [] as rule (rule.rule)}
      <Badge tone={rule.manual ? 'inverted' : 'neutral'} title={rule.rule}>{rule.manual ? 'MANUAL' : 'AUTO'}</Badge>
    {/each}
  </header>
  <Button size="lg" disabled={refused !== '' || flow.pending !== null || flow.sending} onclick={() => flow.ask(command, value)} testid="ask">{label ?? `Send ${shown(value, unit)}`}…</Button>
  <p class="muted">
    {refused || summary}
  </p>
  <div><CommandConfirm {flow} {unit} /></div>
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
  .card > :global(.k-btn) {
    justify-content: center;
  }
</style>
