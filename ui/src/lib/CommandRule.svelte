<script lang="ts">
  import { shown } from './command';
  import { tagLabel } from './display';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import type { CommandDefinition, RuleDefinition } from './types';

  interface Props {
    def: CommandDefinition;
    rule: RuleDefinition;
    canSwitch: boolean;
    operator?: boolean;
    onswitch: (rule: string) => void;
  }

  let { def, rule: r, canSwitch, operator = false, onswitch }: Props = $props();

  function onDays(days: string[] | null): string {
    return days === null || days.length === 7 ? '' : ` on ${days.join(', ')}`;
  }
</script>

<p class="rule" data-testid="rule-{r.rule}">
  <Badge tone={r.manual ? 'inverted' : 'neutral'}>{r.manual ? 'MANUAL' : 'AUTO'}</Badge>
  <span class="text">
    {#if operator}{tagLabel(r.rule)}{:else}<code>{r.rule}</code>{/if}:
    {#if r.when !== null && operator}
      {shown(r.value, def.unit)}{#if r.release !== null}; after → {shown(r.release, def.unit)}{/if}
    {:else if r.when !== null}
      when <code>{r.when}</code> → {shown(r.value, def.unit)}{#if r.release !== null}; {#if r.until}until <code>{r.until}</code>{:else}after{/if} → {shown(r.release, def.unit)}{/if}
    {:else if r.at !== null}
      at <code>{r.at}</code>{onDays(r.days)} → {shown(r.value, def.unit)}
    {:else}
      from <code>{r.from}</code> to <code>{r.to}</code>{onDays(r.days)} → {shown(r.value, def.unit)}{#if r.release !== null}; after → {shown(r.release, def.unit)}{/if}
    {/if}
  </span>
  {#if canSwitch && !r.manual}
    <Button size="sm" onclick={() => onswitch(r.rule)}>Disable</Button>
  {/if}
</p>

<style>
  .text {
    flex: 1;
    min-width: 12rem;
    overflow-wrap: anywhere;
  }
  .rule {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    font-size: var(--type-body);
  }
</style>
