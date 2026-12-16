<script lang="ts">
  import IconButton from '../kit/IconButton.svelte';

  let { what, editable, onremove }: { what: string; editable: boolean; onremove: () => void } = $props();
</script>

<IconButton icon="delete" size="sm" label="Remove {what}" disabled={!editable} testid="remove-effect" onclick={onremove} />
