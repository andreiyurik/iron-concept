<script lang="ts">
  import { untrack } from 'svelte';
  import type { Point, Quality, TagInfo } from './types';
  import { tagLabel } from './display';
  import { fetchPoints } from './history';
  import { link } from './link.svelte';
  import { align, qualitiesAt, type Columns, type TrendRange } from './trend';
  import TrendChart from './TrendChart.svelte';

  interface Props {
    paths: string[];
    byPath: Map<string, TagInfo>;
    range: TrendRange;
    follow: boolean;
    height?: number;
    labelOf?: (path: string) => string;
  }

  let { paths, byPath, range, follow, height, labelOf }: Props = $props();

  let loaded = $state<{ key: string; from: number; to: number; data: Columns; qualities: (Quality | null)[][] }>({ key: '', from: 0, to: 0, data: [[]], qualities: [] });
  let lastPoints = new Map<string, Point[]>();
  let unavailable = $state(0);
  let generation = 0;
  let waiting = false;
  let seenEpoch = link.epoch;

  let key = $derived(paths.join(','));
  let pens = $derived(key.split(',').map((path) => ({ path, label: (labelOf ?? tagLabel)(path), detail: labelOf ? null : path, unit: byPath.get(path)?.unit ?? null, tag: byPath.get(path) })));

  async function refresh(wanted: string, chosen: TrendRange): Promise<void> {
    const mine = ++generation;
    waiting = true;
    const names = wanted.split(',');
    const to = Date.now();
    const from = to - chosen.ms;
    const results = await Promise.all(names.map((path) => fetchPoints(path, from, to, chosen.width)));
    if (mine !== generation || link.blind) return;
    waiting = false;
    unavailable = results.filter((r) => r === null).length;
    const kept = results.map((points, index) => points ?? lastPoints.get(names[index]) ?? []);
    lastPoints = new Map(names.map((path, index) => [path, kept[index]]));
    const data = align(kept, from, to);
    loaded = { key: wanted, from, to, data, qualities: qualitiesAt(kept, data[0]) };
  }

  $effect(() => {
    if (link.epoch === seenEpoch) return;
    seenEpoch = link.epoch;
    untrack(() => {
      if (follow || waiting) void refresh(key, range);
    });
  });

  $effect(() => {
    const wanted = key;
    const chosen = range;
    void refresh(wanted, chosen);
    const timer = follow ? setInterval(() => void refresh(wanted, chosen), chosen.refreshMs) : undefined;
    return () => {
      generation++;
      clearInterval(timer);
    };
  });
</script>

{#if unavailable > 0}
  <p class="banner fault-text" role="alert">History could not be read for {unavailable} {unavailable === 1 ? 'pen' : 'pens'}.</p>
{/if}
{#if loaded.key === key}
  <TrendChart {pens} data={loaded.data} qualities={loaded.qualities} from={loaded.from} to={loaded.to} {height} />
{:else}
  <p class="muted">{link.blind ? 'No live data: history cannot be read.' : 'Loading history…'}</p>
{/if}
