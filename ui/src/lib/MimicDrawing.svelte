<script lang="ts">
  import { untrack } from 'svelte';
  import { commandLabel } from './titles.svelte';
  import { CommandBoard } from './commandboard.svelte';
  import CommandConfirm from './CommandConfirm.svelte';
  import { CommandFlow } from './commandflow.svelte';
  import Mimic from './Mimic.svelte';
  import { link } from './link.svelte';
  import { getInBackground } from './session';
  import type { TagInfo, TagState } from './types';

  interface Props {
    name: string;
    generation: number;
    states: Record<string, TagState | null>;
    tags: Map<string, TagInfo>;
    board?: CommandBoard;
  }

  let { name, generation, states, tags, board = new CommandBoard() }: Props = $props();

  let svg = $state('');
  let problem = $state('');
  let commands = $state.raw<string[]>([]);
  const flow = new CommandFlow();
  let drawings = 0;

  let sends = $derived(commands.length > 0);
  let refusals = $derived([...new Set(commands.map((command) => board.refusal(command)).filter((why) => why !== ''))]);

  function drawn(root: SVGSVGElement): void {
    commands = [...new Set([...root.querySelectorAll('[data-iron-command]')].map((e) => e.getAttribute('data-iron-command') ?? ''))];
  }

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
    void link.epoch;
    void loadDrawing(name);
  });

  $effect(() => {
    if (sends) return untrack(() => board.start());
  });
</script>

{#if problem}<p class="banner fault-text" role="alert">{problem}</p>{/if}
<Mimic {svg} {states} {tags} onask={flow.ask} refusal={(command, value) => (flow.blocks(command, value) ? 'This command is being sent.' : board.refusal(command))} onrender={drawn} />
{#each refusals as why (why)}<p class="muted" data-testid="mimic-refusal">Buttons are off: {why}</p>{/each}
<CommandConfirm {flow} name={commandLabel} unitOf={(command) => board.definition(command)?.unit ?? null} />
