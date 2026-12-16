<script lang="ts">
  import type { Diagnostic } from './types';
  import Badge from './kit/Badge.svelte';

  let { d, compact = false }: { d: Diagnostic; compact?: boolean } = $props();
</script>

{#if !compact}<p class="where">
  <Badge>{d.severity}</Badge>
  <code class="code">{d.code}</code>
  <code data-testid="diagnostic-location">{d.location.file}:{d.location.line}:{d.location.col}</code>
  {#if d.location.path}<span class="path">{d.location.path}</span>{/if}
</p>{/if}
<p class="what">{d.message}{#if d.requirement}<span class="req">&nbsp;· {d.requirement}</span>{/if}</p>
<p class="hint"><strong>hint:</strong> {d.hint}</p>

<style>
  .where {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    align-items: center;
  }
  .code {
    color: var(--fault);
    font-weight: 700;
  }
  .path,
  .req,
  .hint {
    color: var(--muted);
  }
  .path {
    font-family: var(--font-mono);
    font-size: var(--text-sm);
  }
  .hint {
    font-size: var(--text-sm);
  }
</style>
