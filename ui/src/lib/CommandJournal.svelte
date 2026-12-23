<script lang="ts">
  import { shown, unsuccessful } from './command';
  import { COMMAND_STATE_WORDS, dateTime, sentence } from './display';
  import Badge from './kit/Badge.svelte';
  import type { CommandEntry } from './types';

  let { journal }: { journal: CommandEntry[] } = $props();

  function detailOf(entry: CommandEntry): string | null {
    return entry.events.find((e) => e.kind === 'final')?.detail ?? null;
  }
</script>

<div class="k-scroll">
  <table class="k-table">
    <thead>
      <tr><th scope="col">Time</th><th scope="col">Command</th><th scope="col">Value</th><th scope="col">State</th><th scope="col">Reason</th><th scope="col">Who</th></tr>
    </thead>
    <tbody>
      {#each journal as c (c.id)}
        <tr data-testid="journal-row" data-command={c.command} data-state={c.state}>
          <td class="num">{dateTime(c.issued_at)}</td>
          <td><code>{c.command}</code></td>
          <td class="num" data-testid="journal-value">{shown(c.value, null)}</td>
          <td class:fault-text={unsuccessful(c)}>{COMMAND_STATE_WORDS[c.state]}{#if !c.final}<span class="muted">&nbsp;(open)</span>{/if}</td>
          <td class:fault-text={unsuccessful(c)}>
            {#if c.explanation}
              {@const detail = detailOf(c)}
              <details><summary>{sentence(c.explanation)}</summary><code>{c.reason}</code>{#if detail}<p class="detail">{detail}</p>{/if}</details>
            {:else if c.outcome_unknown}Outcome unknown.{/if}
            {#if c.corrections > 0}<span data-testid="journal-correction"><Badge tone="fault">{c.corrections} correction(s)</Badge></span>{/if}
          </td>
          <td>{c.identity} ({c.role})</td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .detail {
    max-width: 40ch;
    font-weight: var(--weight-regular);
  }
</style>
