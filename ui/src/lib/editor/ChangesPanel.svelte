<script lang="ts">
  import { lineDiff } from './diff';
  import { pastTense } from './steps';
  import type { EditorStore } from './store.svelte';

  let { store, onclose }: { store: EditorStore; onclose: () => void } = $props();

  let diff = $derived(store.opened === null ? null : lineDiff(store.opened, store.text));
  let steps = $derived([...store.undoStack].reverse());

  function sign(kind: string): string {
    return kind === 'added' ? '+' : kind === 'removed' ? '−' : ' ';
  }
</script>

<section class="changes" id="changes-panel" aria-labelledby="changes-heading" data-testid="changes-panel">
  <header>
    <h2 class="subheading" id="changes-heading">Changes in this session</h2>
    <span class="muted">{store.file} now, against the file as it was {store.outsideAt ? `at ${store.outsideAt}, when it changed outside the editor` : 'when this editor opened it'}. Git’s diff against HEAD is still <code>git diff</code>.</span>
    <button type="button" class="quiet" onclick={onclose} data-testid="changes-close">Close</button>
  </header>
  <div class="body">
    <div class="steps">
      <h3>Steps <span class="muted">{steps.length}</span></h3>
      {#if steps.length === 0}
        <p class="muted">Nothing changed yet{store.outsideChange ? ' through the editor since the file was reloaded' : ''}.</p>
      {:else}
        <ol reversed data-testid="changes-steps">
          {#each steps as step, i (i)}<li class:last={i === 0}>{pastTense(step.label)}{#if i === 0}<span class="muted">&nbsp;· Ctrl+Z undoes it</span>{/if}</li>{/each}
        </ol>
      {/if}
    </div>
    <div class="diff" data-testid="changes-diff">
      {#if store.outsideAt}
        <p class="muted outside" data-testid="changes-outside">The file changed outside the editor at {store.outsideAt}: this list counts from there.</p>
      {/if}
      {#if diff?.tooLarge}
        <p class="muted" data-testid="changes-too-large">Too large to compare line by line: the file changed between line {diff.tooLarge.firstLine} and line {diff.tooLarge.lastBefore} before, line {diff.tooLarge.lastAfter} now.</p>
      {:else if !diff || diff.hunks.length === 0}
        <p class="muted">The file is as it was when the session opened it.</p>
      {:else}
        <p class="muted summary" data-testid="changes-count">{diff.added} line{diff.added === 1 ? '' : 's'} added, {diff.removed} removed</p>
        {#each diff.hunks as hunk, h (h)}
          <table class="hunk" aria-label="Lines {hunk.lines[0].after ?? hunk.lines[0].before} and on">
            <tbody>
              {#each hunk.lines as line, k (k)}
                <tr class={line.kind} data-kind={line.kind}>
                  <td class="n">{line.before ?? ''}</td>
                  <td class="n">{line.after ?? ''}</td>
                  <td class="sign" aria-label={line.kind === 'same' ? 'unchanged' : line.kind}>{sign(line.kind)}</td>
                  <td class="text"><code>{line.text}</code></td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/each}
      {/if}
    </div>
  </div>
</section>

<style>
  .changes {
    display: flex;
    flex-direction: column;
    max-height: 38vh;
    min-height: 0;
    border-top: 1px solid var(--line);
    background: var(--surface);
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--space-2) var(--space-3);
    padding: var(--space-2) var(--space-4);
    border-bottom: 1px solid var(--line);
  }
  header .subheading {
    margin: 0;
    font-size: var(--text-xs);
  }
  header .muted {
    flex: 1;
    font-size: var(--text-xs);
  }
  .quiet {
    background: transparent;
  }
  .body {
    display: grid;
    grid-template-columns: 22rem minmax(0, 1fr);
    min-height: 0;
    overflow: hidden;
  }
  .steps,
  .diff {
    min-height: 0;
    padding: var(--space-2) var(--space-4) var(--space-3);
    overflow: auto;
  }
  .steps {
    border-right: 1px solid var(--line);
  }
  h3 {
    margin-bottom: var(--space-1);
    font-size: var(--text-sm);
  }
  ol {
    margin: 0;
    padding-left: var(--space-5);
    font-size: var(--text-sm);
  }
  li {
    padding: 2px 0;
  }
  li.last {
    font-weight: 600;
  }
  .summary {
    margin-bottom: var(--space-1);
    font-size: var(--text-xs);
  }
  .hunk {
    width: auto;
    min-width: 100%;
    margin-bottom: var(--space-2);
    border: 1px solid var(--line);
    font-size: var(--text-xs);
  }
  .hunk td {
    padding: 0 var(--space-2);
    border: none;
    white-space: pre;
  }
  .n {
    width: 2.5rem;
    color: var(--muted);
    text-align: right;
    user-select: none;
  }
  .sign {
    width: 1rem;
    font-family: var(--font-mono);
    font-weight: 700;
  }
  .added {
    background: var(--surface-2);
  }
  .removed {
    background: var(--bg);
  }
  .removed .text code {
    text-decoration: line-through;
    text-decoration-color: var(--muted);
  }
</style>
