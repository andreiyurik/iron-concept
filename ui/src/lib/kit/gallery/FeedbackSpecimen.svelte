<script lang="ts">
  import Badge from '../Badge.svelte';
  import Button from '../Button.svelte';
  import Divider from '../Divider.svelte';
  import EmptyState from '../EmptyState.svelte';
  import InlineNotice from '../InlineNotice.svelte';
  import StatusBar from '../StatusBar.svelte';
  import StatusSegment from '../StatusSegment.svelte';
  import Toast from '../Toast.svelte';

</script>
<div class="column">
  <div class="row">
    <Badge>NEUTRAL</Badge><Badge tone="accent">ACCENT</Badge><Badge tone="fault">FAULT</Badge><Badge tone="inverted">INVERTED</Badge>
    <Divider vertical />
    <Button size="sm" variant="ghost">Cancel</Button><Button size="sm" variant="primary">Apply</Button>
  </div>
  <InlineNotice kind="info" title="Saved">Edits are written to the project files.</InlineNotice>
  <InlineNotice kind="success">Validation passed with no diagnostics.</InlineNotice>
  <InlineNotice kind="warning" title="Unbound">This element reads no tag.</InlineNotice>
  <InlineNotice kind="error" title="Refused" onclose={() => {}}>The tag does not exist in the project.</InlineNotice>
  <Toast kind="info" onclose={() => {}}>Copied 3 elements</Toast>
  <EmptyState title="Nothing selected" icon="search">
    Select an element on the page to edit its properties.
    {#snippet action()}<Button size="sm">Select all</Button>{/snippet}
  </EmptyState>
  <StatusBar label="Editor status">
    <StatusSegment label="Selection" icon="circle-dot">1 element</StatusSegment>
    <StatusSegment label="Zoom" onclick={() => {}}>100%</StatusSegment>
    <StatusSegment label="Changes" grow>3 unsaved edits</StatusSegment>
    <StatusSegment label="Grid">Grid 10</StatusSegment>
  </StatusBar>
</div>

<style>
  .column {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    width: 100%;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
</style>
