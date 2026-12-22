<script lang="ts">
  import CommandConfirm from './CommandConfirm.svelte';
  import { CommandFlow } from './commandflow.svelte';
  import Mimic from './Mimic.svelte';
  import { getInBackground } from './session';
  import type { TagState } from './types';

  let { name, generation, states }: { name: string; generation: number; states: Record<string, TagState | null> } = $props();

  let svg = $state('');
  let problem = $state('');
  const flow = new CommandFlow();
  let drawings = 0;

  async function loadDrawing(name: string): Promise<void> {
    const asked = ++drawings;
    try {
      const answer = await getInBackground(`/api/v1/mimics/${encodeURIComponent(name)}`);
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      const text = await answer.text();
      if (asked !== drawings) return;
      svg = text;
      problem = '';
    } catch (e) {
      if (asked === drawings) problem = `Cannot read the mimic ${name} (${String(e)}).`;
    }
  }

  $effect(() => {
    void generation;
    void loadDrawing(name);
  });
</script>

{#if problem}<p class="banner fault-text" role="alert">{problem}</p>{/if}
<Mimic {svg} {states} onask={flow.ask} />
<CommandConfirm {flow} />
