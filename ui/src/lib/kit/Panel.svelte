<script lang="ts">
  import type { Snippet } from 'svelte';
  import { dateTime } from '../display';
  import { link } from '../link.svelte';
  import Badge from './Badge.svelte';
  import Icon from './Icon.svelte';

  interface Props {
    title: string;
    collapsible?: boolean;
    open?: boolean;
    plantData?: boolean;
    actions?: Snippet;
    children: Snippet;
  }

  let { title, collapsible = false, open = $bindable(true), plantData = true, actions, children }: Props = $props();

  const bodyId = $props.id();
</script>

<section class="panel-kit">
  <header>
    {#if collapsible}
      <button class="title k-focusable" type="button" aria-expanded={open} aria-controls={bodyId} onclick={() => (open = !open)}>
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size="sm" />
        {title}
      </button>
    {:else}
      <h3 class="title">{title}</h3>
    {/if}
    {#if plantData && link.blind && link.lastKnown !== null}<span class="since"><Badge tone="fault" testid="not-current">NOT CURRENT · {dateTime(link.lastKnown, Date.now())}</Badge></span>{/if}
    {#if actions}<span class="actions">{@render actions()}</span>{/if}
  </header>
  {#if open}
    <div class="body" id={bodyId}>{@render children()}</div>
  {/if}
</section>

<style>
  .panel-kit {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    min-height: var(--control-md);
    padding: 0 var(--space-2) 0 var(--space-3);
    border-bottom: 1px solid var(--line);
  }
  .title {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    min-height: var(--control-sm);
    margin: 0;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--text);
    font: var(--weight-semibold) var(--type-lead) / 1.2 var(--font-sans);
  }
  button.title {
    margin-left: calc(var(--space-1) * -1);
    padding: 0 var(--space-1);
    border-radius: var(--radius-xs);
    cursor: pointer;
  }
  button.title:hover {
    background: var(--hover);
  }
  .since {
    display: inline-flex;
    margin-right: auto;
  }
  .actions {
    display: inline-flex;
    gap: var(--space-1);
  }
  .body {
    padding: var(--space-3);
  }
</style>
