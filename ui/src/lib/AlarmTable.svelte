<script lang="ts">
  import type { AlarmView, TagInfo, TagState } from './types';
  import { alarmKey, areaOfTag, dateTime, formatLimit, formatValue, humanize, limitOf, STATE_WORDS, tagLabel } from './display';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import { link } from './link.svelte';
  import PriorityMark from './PriorityMark.svelte';
  import QualityBadge from './QualityBadge.svelte';

  interface Props {
    alarms: AlarmView[];
    tags: Map<string, TagInfo>;
    states: Record<string, TagState | null>;
    now: number;
    onacknowledge: (alarm: AlarmView) => Promise<boolean>;
    onselect: (path: string) => void;
  }

  let { alarms, tags, states, now, onacknowledge, onselect }: Props = $props();

  function flags(a: AlarmView): string[] {
    const out: string[] = [];
    if (a.shelved_until !== null) out.push(`shelved until ${dateTime(a.shelved_until, now)}`);
    if (a.suppressed) out.push('suppressed');
    if (a.out_of_service) out.push('out of service');
    return out;
  }

  function reading(a: AlarmView): string {
    const tag = tags.get(a.tag);
    const value = formatValue(states[a.tag], tag);
    return tag?.unit && value !== '—' ? `${value} ${tag.unit}` : value;
  }

  function limit(a: AlarmView): string {
    const tag = tags.get(a.tag);
    return formatLimit(limitOf(tag, a.alarm), tag);
  }
</script>

<div class="k-scroll">
  <table class="k-table alarms">
    <thead>
      <tr>
        <th scope="col">Time</th><th scope="col">Priority</th><th scope="col">Area / tag</th><th scope="col">Description</th>
        <th scope="col">Value / limit</th><th scope="col">State</th><th scope="col"><span class="visually-hidden">Action</span></th>
      </tr>
    </thead>
    <tbody>
      {#each alarms as a (alarmKey(a))}
        <tr class:unack={a.unacknowledged} data-testid="alarm-{alarmKey(a)}">
          <td class="num time">{a.since === null ? '' : dateTime(a.since, now)}</td>
          <td class="priority"><PriorityMark priority={a.priority} unacknowledged={a.unacknowledged} testid="priority-{alarmKey(a)}" /></td>
          <td class="source">
            <span class="muted">{humanize(areaOfTag(a.tag))} ›</span>
            <button type="button" class="k-link k-focusable" title={a.tag} onclick={() => onselect(a.tag)}>{tagLabel(a.tag)}</button>
            <span class="muted">{a.alarm.replaceAll('_', ' ')}</span>
          </td>
          <td class="message">{a.message}{#each flags(a) as f}<span class="flag"><Badge>{f}</Badge></span>{/each}
            {#if a.operator_action || a.cause || a.consequence}
              <dl class="guidance" data-testid="guidance-{alarmKey(a)}">
                {#if a.operator_action}<div><dt>What to do</dt><dd>{a.operator_action}</dd></div>{/if}
                {#if a.cause}<div><dt>Cause</dt><dd>{a.cause}</dd></div>{/if}
                {#if a.consequence}<div><dt>If left alone</dt><dd>{a.consequence}</dd></div>{/if}
              </dl>
            {/if}
          </td>
          <td class="num reading">{reading(a)} <QualityBadge state={states[a.tag] ?? null} tag={tags.get(a.tag)} />{#if limit(a)} / {limit(a)}{/if}</td>
          <td class="state" data-testid="alarm-state-{alarmKey(a)}" data-state={a.state}>{STATE_WORDS[a.state]}</td>
          <td class="action">
            {#if a.unacknowledged}
              <Button size="sm" disabled={link.blind} label="Acknowledge {a.tag} {a.alarm}" onclick={() => void onacknowledge(a)} testid="ack-{alarmKey(a)}">Acknowledge</Button>
            {/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  tr.unack td {
    font-weight: var(--weight-semibold);
  }
  .flag {
    margin-left: var(--space-2);
  }
  .action {
    text-align: right;
  }
  .guidance {
    margin-top: var(--space-1);
    max-width: 60ch;
    font-weight: var(--weight-regular);
  }
  .guidance dt {
    display: inline;
    color: var(--muted);
  }
  .guidance dt::after {
    content: ': ';
  }
  .guidance dd {
    display: inline;
    margin: 0;
  }
  @media (max-width: 900px) {
    .alarms,
    .alarms tbody {
      display: block;
    }
    .alarms thead {
      display: none;
    }
    .alarms tr {
      display: grid;
      grid-template: 'time priority source action' auto 'message message message message' auto 'reading reading reading state' auto / auto auto 1fr auto;
      align-items: center;
      padding: var(--space-2) 0;
      border-bottom: 1px solid var(--line);
    }
    .alarms tr:last-child {
      border-bottom: 0;
    }
    .alarms td {
      height: auto;
      border-bottom: 0;
    }
    .time {
      grid-area: time;
    }
    .priority {
      grid-area: priority;
    }
    .source {
      grid-area: source;
    }
    .message {
      grid-area: message;
    }
    .reading {
      grid-area: reading;
      white-space: normal;
    }
    .state {
      grid-area: state;
    }
    .action {
      grid-area: action;
    }
  }
</style>
