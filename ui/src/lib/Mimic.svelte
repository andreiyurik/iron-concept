<script lang="ts">
  import { untrack } from 'svelte';
  import { FrameBatch } from './frame';
  import { byTag, collect, show, type Binding } from './mimic';
  import type { TagInfo, TagState } from './types';

  type Ask = (command: string, value: number | boolean) => void;

  interface Props {
    svg: string;
    states: Record<string, TagState | null>;
    tags: Map<string, TagInfo>;
    onask: Ask;
    interactive?: boolean;
    refusal?: (command: string, value: number | boolean) => string;
    onrender?: (root: SVGSVGElement) => void;
  }

  let { svg, states, tags, onask, interactive = true, refusal = () => '', onrender }: Props = $props();

  let host: HTMLDivElement;
  const authored = new WeakMap<Element, { label: Element; text: string }>();
  let problem = $state('');
  let commands = $state.raw(new Map<Element, NonNullable<Binding['command']>>());

  function parse(text: string): SVGSVGElement | null {
    const document = new DOMParser().parseFromString(text, 'image/svg+xml');
    return document.querySelector('parsererror') ? null : (document.documentElement as unknown as SVGSVGElement);
  }

  function authoredLabel(element: Element): Element | undefined {
    const texts = [element, ...element.querySelectorAll('text, tspan')].filter((e) => ['text', 'tspan'].includes(e.tagName));
    return texts.filter((e) => e.childElementCount === 0 && e.textContent?.trim() && !e.hasAttribute('data-iron-tag') && !e.hasAttribute('data-iron-quality')).at(-1);
  }

  function promiseQuestion(element: Element, asks: boolean): void {
    const label = authored.get(element)?.label ?? authoredLabel(element);
    if (!label) return;
    const text = authored.get(element)?.text ?? label.textContent ?? '';
    authored.set(element, { label, text });
    label.textContent = asks && !text.trimEnd().endsWith('…') ? `${text.trimEnd()}…` : text;
  }

  function arm(element: Element, command: NonNullable<Binding['command']>, why: string): void {
    const refused = interactive && why !== '';
    promiseQuestion(element, interactive);
    element.classList.toggle('iron-command-refused', refused);
    if (refused) element.setAttribute('aria-disabled', 'true');
    else element.removeAttribute('aria-disabled');
    if (!interactive) {
      for (const name of ['role', 'tabindex', 'aria-label']) element.removeAttribute(name);
      element.classList.remove('iron-command');
      return;
    }
    element.setAttribute('role', 'button');
    element.setAttribute('tabindex', '0');
    element.setAttribute('aria-label', `${command.name} = ${command.value}`);
    element.classList.toggle('iron-command', !refused);
  }

  $effect(() => {
    const root = parse(svg);
    if (!root) {
      problem = 'This mimic could not be displayed: the server sent markup the browser cannot read.';
      host.replaceChildren();
      commands = new Map();
      return;
    }
    problem = '';
    host.replaceChildren(root);
    const bounds = collect(root);
    commands = new Map(bounds.flatMap((b) => (b.binding.command ? [[b.element, b.binding.command] as const] : [])));
    const index = byTag(bounds);
    const frame = new FrameBatch<string, TagState | null>((changes) => {
      for (const [path, state] of changes) show(index.get(path) ?? [], state, tags.get(path));
    });
    untrack(() => {
      for (const [path, list] of index) show(list, states[path] ?? null, tags.get(path));
    });
    const stop = $effect.root(() => {
      for (const path of index.keys()) $effect(() => frame.queue(path, states[path] ?? null));
    });
    untrack(() => onrender?.(root));
    return () => {
      frame.close();
      stop();
    };
  });

  $effect(() => {
    for (const [element, command] of commands) arm(element, command, refusal(command.name, command.value));
  });

  function commandAt(target: EventTarget | null): NonNullable<Binding['command']> | undefined {
    for (let at = target instanceof Element ? target : null; at && at !== host; at = at.parentElement) {
      const command = commands.get(at);
      if (command) return command;
    }
    return undefined;
  }

  function ask(target: EventTarget | null): void {
    if (!interactive) return;
    const command = commandAt(target);
    if (command && refusal(command.name, command.value) === '') onask(command.name, command.value);
  }

  $effect(() => {
    const click = (e: MouseEvent) => ask(e.target);
    const key = (e: KeyboardEvent) => {
      if ((e.key !== 'Enter' && e.key !== ' ') || e.ctrlKey || e.metaKey || e.altKey) return;
      e.preventDefault();
      ask(e.target);
    };
    host.addEventListener('click', click);
    host.addEventListener('keydown', key);
    return () => {
      host.removeEventListener('click', click);
      host.removeEventListener('keydown', key);
    };
  });
</script>

{#if problem}<p class="banner fault-text" role="alert">{problem}</p>{/if}
<div class="mimic" bind:this={host} data-testid="mimic"></div>

<style>
  .mimic {
    overflow: auto;
    color: var(--text);
    fill: var(--text);
  }
  .mimic :global(svg) {
    display: block;
    width: 100%;
    height: auto;
    max-height: 75vh;
  }
  .mimic :global(.iron-command) {
    cursor: pointer;
  }
  .mimic :global(.iron-command-refused) {
    cursor: not-allowed;
    opacity: 0.5;
  }
  .mimic :global([role='button']:focus-visible) {
    outline: 2px solid var(--text);
    outline-offset: 2px;
  }
  .mimic :global([data-quality='BAD']:not(text, tspan)),
  .mimic :global([data-quality='UNKNOWN']:not(text, tspan)),
  .mimic :global(:is([data-quality='BAD'], [data-quality='UNKNOWN']) :is(rect, circle, ellipse, path, polygon, polyline, line)) {
    fill: none !important;
    stroke: var(--fault) !important;
    stroke-width: 2px !important;
    stroke-dasharray: 6 3 !important;
    vector-effect: non-scaling-stroke;
  }
  .mimic :global([data-quality='UNCERTAIN']:not(text, tspan, g)),
  .mimic :global([data-quality='UNCERTAIN'] :is(rect, circle, ellipse, path, polygon, polyline, line)) {
    stroke: var(--fault) !important;
    stroke-width: 2px !important;
    stroke-dasharray: 1 4 !important;
    stroke-linecap: round !important;
    vector-effect: non-scaling-stroke;
  }
  .mimic :global(text[data-quality='BAD']),
  .mimic :global(text[data-quality='UNKNOWN']),
  .mimic :global(tspan[data-quality='BAD']),
  .mimic :global(tspan[data-quality='UNKNOWN']) {
    fill: var(--fault) !important;
    stroke: none !important;
  }
  .mimic :global(:is([data-quality='BAD'], [data-quality='UNKNOWN'], [data-quality='UNCERTAIN']) text) {
    fill: var(--text) !important;
    stroke: none !important;
  }
  .mimic :global(.state-on) {
    fill: var(--state-on) !important;
  }
  .mimic :global(.state-off) {
    fill: var(--state-off) !important;
  }
  .mimic :global(.fill-green-500) {
    fill: var(--mimic-green) !important;
  }
  .mimic :global(.fill-red-500) {
    fill: var(--mimic-red) !important;
  }
  .mimic :global(.fill-amber-500) {
    fill: var(--mimic-amber) !important;
  }
  .mimic :global(.fill-gray-400) {
    fill: var(--mimic-gray) !important;
  }
  .mimic :global(.iron-animate-spin) {
    animation: iron-spin 1s linear infinite;
    transform-box: fill-box;
    transform-origin: center;
  }
  .mimic :global(.iron-animate-pulse) {
    animation: iron-pulse 1s ease-in-out infinite;
  }
  .mimic :global(.iron-animate-flow) {
    stroke-dasharray: 8 4;
    animation: iron-flow 0.6s linear infinite;
  }
  @keyframes iron-spin {
    to {
      transform: rotate(360deg);
    }
  }
  @keyframes iron-pulse {
    50% {
      opacity: 0.4;
    }
  }
  @keyframes iron-flow {
    to {
      stroke-dashoffset: -12;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .mimic :global([class*='iron-animate-']) {
      animation: none;
    }
  }
</style>
