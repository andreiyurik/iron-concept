<script lang="ts">
  import type { AlarmView, CommandDefinition, Point, TagInfo, TagState } from './types';
  import { formatLimit, formatValue, STATE_WORDS, tagLabel } from './display';
  import { href } from './route.svelte';
  import CommandPanel from './CommandPanel.svelte';
  import Badge from './kit/Badge.svelte';
  import Button from './kit/Button.svelte';
  import Panel from './kit/Panel.svelte';
  import { link } from './link.svelte';
  import PriorityMark from './PriorityMark.svelte';
  import QualityBadge from './QualityBadge.svelte';
  import Sparkline from './Sparkline.svelte';

  interface Props {
    tag: TagInfo;
    states: Record<string, TagState | null>;
    points: Point[];
    alarms: AlarmView[];
    now: number;
    tags: Map<string, TagInfo>;
    onclose: () => void;
  }

  let { tag, states, points, alarms, now, tags, onclose }: Props = $props();

  let state = $derived(states[tag.path] ?? null);
  let shown = $derived(formatValue(state, tag));

  function targets(def: CommandDefinition): boolean {
    return def.command === tag.path || def.feedback_tag === tag.path;
  }

  function lifecycle(name: string): string {
    const live = alarms.find((a) => a.alarm === name);
    if (live && live.state !== 'NORMAL') return STATE_WORDS[live.state];
    return link.blind ? 'Not known' : STATE_WORDS.NORMAL;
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
      {#if tag.description}<p class="muted">{tag.description}</p>{/if}
    </div>
    <Button variant="ghost" size="sm" icon="close" label="Close faceplate" onclick={onclose} testid="faceplate-close">Close</Button>
  </header>

  <Panel title="Reading">
    {#snippet actions()}<a class="k-link" href={href('trends', tag.path)} data-testid="faceplate-trend">Open in Trends ›</a>{/snippet}
    <p class="value" class:absent={shown === '—'}>
      <span data-testid="faceplate-value">{shown}</span>
      {#if shown !== '—' && tag.unit}<span class="unit">{tag.unit}</span>{/if}
      <QualityBadge {state} {tag} testid="faceplate-quality" />
      {#if state?.clock_suspect}<Badge tone="fault">CLOCK SUSPECT</Badge>{/if}
    </p>
    <Sparkline {points} {now} label={tag.path} range={tag.type === 'bool' ? [0, 1] : tag.range} />
  </Panel>

  <Panel title="Alarms">
    {#if tag.alarms.length === 0}
      <p class="muted">This tag has no alarms.</p>
    {:else}
      <table class="k-table" data-testid="faceplate-alarms">
        <tbody>
          {#each tag.alarms as a (a.name)}
            <tr>
              <td><PriorityMark priority={a.priority} unacknowledged={unacknowledged(a.name)} /></td>
              <td>{a.message}{#if a.limit !== null} <span class="muted">limit {formatLimit(a.limit, tag)}</span>{/if}</td>
              <td>{lifecycle(a.name)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </Panel>

  <CommandPanel {states} {tags} scope={targets} />
</aside>

<style>
  .faceplate {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-3);
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: var(--space-3);
  }
  h2 {
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
  }
  .value {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
    font-size: 2rem;
    font-weight: var(--weight-semibold);
  }
  .value.absent {
    color: var(--muted);
  }
  .unit {
    color: var(--muted);
    font-size: var(--text-md);
    font-weight: var(--weight-regular);
  }
</style>
