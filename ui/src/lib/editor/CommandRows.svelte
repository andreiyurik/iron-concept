<script lang="ts">
  import type { CommandDefinition } from '../types';
  import { COMMAND, COMMAND_VALUE, commandSummary, commandValueProblem, defaultCommandValue, MIXED, removalChanges, shared } from './bindings';
  import CommandList from './CommandList.svelte';
  import type { Node } from './model';
  import type { Operations } from './operations.svelte';
  import RemoveButton from './RemoveButton.svelte';
  import RowRefusal from './RowRefusal.svelte';
  import type { Refusal } from './store.svelte';

  interface Props {
    ops: Operations;
    nodes: Node[];
    commands: CommandDefinition[];
    editable: boolean;
    refusal: Refusal | undefined;
    picking: boolean;
  }

  let { ops, nodes, commands, editable, refusal, picking = $bindable(false) }: Props = $props();

  let act = $derived(ops.bindings.for(nodes.map((n) => n.path)));

  let opener = $state<HTMLButtonElement | null>(null);
  let command = $derived(shared(nodes, COMMAND));
  let sent = $derived(shared(nodes, COMMAND_VALUE));
  let definition = $derived(!command.mixed && command.value ? commands.find((c) => c.command === command.value) : undefined);
  let problem = $state('');

  $effect(() => {
    void nodes;
    problem = '';
  });

  function choose(path: string): void {
    const chosen = commands.find((c) => c.command === path);
    picking = false;
    opener?.focus();
    if (!chosen) return;
    const keep = definition && definition.type === chosen.type && !sent.mixed && sent.value !== null && !commandValueProblem(chosen, sent.value);
    void act.bindCommand(chosen.command, keep ? (sent.value as string) : defaultCommandValue(chosen));
  }

  function value(text: string): void {
    if (!definition) return;
    const why = commandValueProblem(definition, text);
    problem = why ? `${why}; nothing was written.` : '';
    if (!why && text.trim() !== sent.value) void act.set('command-value', COMMAND_VALUE, text.trim(), 'value sent');
  }
</script>

{#if command.value || command.mixed}
  <tr data-testid="row-command">
    <th scope="row" class="when">click</th>
    <td class="effect">sends</td>
    <td class="value">
      <button type="button" class="pick mono" bind:this={opener} disabled={!editable} aria-expanded={picking} onclick={() => (picking = !picking)} title="Choose the command" data-testid="command-control"
        >{command.mixed ? 'mixed' : command.value}</button
      >
    </td>
    <td class="now"><RemoveButton what="the command" {editable} onremove={() => void act.change('command', (n) => `removal of the command of ${n}`, () => removalChanges('command'))} /></td>
  </tr>
  <tr class="detail">
    <td></td>
    <td colspan="3">
      <label class="sendvalue"
        ><span class="muted">value</span>
        {#if definition?.type === 'bool'}
          <select disabled={!editable} value={sent.mixed ? MIXED : (sent.value ?? '')} onchange={(e) => value(e.currentTarget.value)} data-testid="command-value">
            {#if sent.mixed}<option value={MIXED} disabled>mixed</option>{/if}
            <option value="true">true</option>
            <option value="false">false</option>
          </select>
        {:else}
          <input type="text" inputmode="decimal" class="mono" value={sent.mixed ? '' : (sent.value ?? '')} placeholder={sent.mixed ? 'mixed' : ''} disabled={!editable || !definition} aria-invalid={problem ? 'true' : undefined} onkeydown={(e) => e.key === 'Enter' && value(e.currentTarget.value)} onblur={(e) => e.currentTarget.value !== sent.value && value(e.currentTarget.value)} data-testid="command-value" />
        {/if}</label
      >
      {#if problem}<p class="problem" role="alert" data-testid="command-problem">{problem}</p>{/if}
      <p class="muted note" data-testid="command-summary">
        {definition ? commandSummary(definition) : command.mixed ? 'Elements send different commands.' : `${command.value} is not declared in config/commands/.`}. Edit mode never sends it: in Run mode a click asks to confirm, then sends.
      </p>
      <RowRefusal {refusal} />
    </td>
  </tr>
{/if}
{#if picking}
  <tr class="detail">
    <td colspan="4">
      <div class="picker" data-testid="command-picker">
        <CommandList id="command-pick" {commands} label="Command for the click" autofocus onchoose={choose} onescape={() => ((picking = false), opener?.focus())} />
      </div>
    </td>
  </tr>
{/if}
