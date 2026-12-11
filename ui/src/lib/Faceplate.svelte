<script lang="ts">
  import type { AlarmView, CommandDefinition, Point, TagInfo, TagState } from './types';
  import { formatLimit, formatValue, STATE_WORDS, tagLabel } from './display';
  import { href } from './route.svelte';
  import CommandPanel from './CommandPanel.svelte';
  import PriorityMark from './PriorityMark.svelte';
  import Sparkline from './Sparkline.svelte';

  interface Props {
    tag: TagInfo;
    states: Record<string, TagState | null>;
    points: Point[];
    alarms: AlarmView[];
    now: number;
    onclose: () => void;
  }

  let { tag, states, points, alarms, now, onclose }: Props = $props();

  let state = $derived(states[tag.path] ?? null);
  let quality = $derived(state ? state.quality : 'UNKNOWN');
  let shown = $derived(formatValue(state));

  function targets(def: CommandDefinition): boolean {
    return def.command === tag.path || def.feedback_tag === tag.path;
  }

  function lifecycle(name: string): string {
    const live = alarms.find((a) => a.alarm === name);
    return live ? STATE_WORDS[live.state] : 'Normal';
  }

  function unacknowledged(name: string): boolean {
    return alarms.find((a) => a.alarm === name)?.unacknowledged ?? false;
  }
</script>

<aside class="faceplate" aria-label="Faceplate {tagLabel(tag.path)}" data-testid="faceplate">
  <header>
    <div>
      <h2>{tagLabel(tag.path)}</h2>
      <code>{tag.path}</code>
    </div>
    <button type="button" onclick={onclose} aria-label="Close faceplate" data-testid="faceplate-close">Close</button>
  </header>
  {#if tag.description}<p class="muted">{tag.description}</p>{/if}

  <p class="value" class:absent={shown === '—'}>
    <span data-testid="faceplate-value">{shown}</span>
    {#if shown !== '—' && tag.unit}<span class="unit">{tag.unit}</span>{/if}
    <span class="badge" class:fault={quality !== 'GOOD'} class:solid={quality === 'BAD'} class:dashed={quality === 'UNKNOWN'}>{quality}</span>
    {#if state?.clock_suspect}<span class="badge fault">CLOCK SUSPECT</span>{/if}
  </p>

  <Sparkline {points} {now} label={tag.path} range={tag.type === 'bool' ? [0, 1] : tag.range} />
  <a class="trend-link" href={href('trends', tag.path)} data-testid="faceplate-trend">Open in Trends ›</a>

  <h3 class="subheading">Alarms</h3>
  {#if tag.alarms.length === 0}
    <p class="muted">This tag has no alarms.</p>
  {:else}
    <table data-testid="faceplate-alarms">
      <tbody>
        {#each tag.alarms as a (a.name)}
          <tr>
            <td><PriorityMark priority={a.priority} unacknowledged={unacknowledged(a.name)} /></td>
            <td>{a.message}{#if a.limit !== null} <span class="muted">limit {formatLimit(a.limit, tag.unit)}</span>{/if}</td>
            <td>{lifecycle(a.name)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}

  <CommandPanel {states} scope={targets} />
</aside>

<style>
  .faceplate {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
    background: var(--surface);
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: start;
    gap: var(--space-3);
  }
  h2 {
    font-size: var(--text-lg);
  }
  .value {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    font-size: 2rem;
    font-weight: 600;
  }
  .value.absent {
    color: var(--muted);
  }
  .unit {
    color: var(--muted);
    font-size: var(--text-md);
    font-weight: 400;
  }
  .trend-link {
    color: var(--text);
    font-size: var(--text-sm);
  }
  .faceplate :global(.panel) {
    padding: var(--space-2) 0;
    border: none;
    box-shadow: none;
    background: none;
  }
</style>
