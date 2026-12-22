<script lang="ts">
  import type { Point, TagInfo } from './types';
  import { tagLabel } from './display';
  import { fetchPoints } from './history';
  import { align, type Columns, type TrendRange } from './trend';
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

  let loaded = $state<{ key: string; from: number; to: number; data: Columns }>({ key: '', from: 0, to: 0, data: [[]] });
  let lastPoints = new Map<string, Point[]>();
  let unavailable = $state(0);
  let generation = 0;

  let key = $derived(paths.join(','));
  let pens = $derived(key.split(',').map((path) => ({ path, label: (labelOf ?? tagLabel)(path), detail: labelOf ? null : path, unit: byPath.get(path)?.unit ?? null, decimals: byPath.get(path)?.decimals ?? null })));

  async function refresh(wanted: string, chosen: TrendRange): Promise<void> {
    const mine = ++generation;
    const names = wanted.split(',');
    const to = Date.now();
    const from = to - chosen.ms;
    const results = await Promise.all(names.map((path) => fetchPoints(path, from, to, chosen.width)));
    if (mine !== generation) return;
    unavailable = results.filter((r) => r === null).length;
    const kept = results.map((points, index) => points ?? lastPoints.get(names[index]) ?? []);
    lastPoints = new Map(names.map((path, index) => [path, kept[index]]));
    loaded = { key: wanted, from, to, data: align(kept, from, to) };
  }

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
  <TrendChart {pens} data={loaded.data} from={loaded.from} to={loaded.to} {height} />
{:else}
  <p class="muted">Loading history…</p>
{/if}
