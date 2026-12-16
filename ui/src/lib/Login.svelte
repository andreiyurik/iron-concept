<script lang="ts">
  import Button from './kit/Button.svelte';
  let { onlogin }: { onlogin: () => void } = $props();

  let user = $state('');
  let password = $state('');
  let problem = $state('');
  let busy = $state(false);

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    busy = true;
    try {
      const answer = await fetch('/api/v1/login', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ user, password }),
      });
      if (answer.ok) {
        password = '';
        onlogin();
        return;
      }
      const body = (await answer.json()) as { error?: { message?: string } };
      problem = body.error?.message ?? `HTTP ${answer.status}`;
    } catch (e) {
      problem = `Cannot reach the server (${String(e)}).`;
    } finally {
      busy = false;
    }
  }
</script>

<main class="login">
  <form onsubmit={submit} data-testid="login" aria-labelledby="login-heading">
    <h1 id="login-heading"><span class="mark">IRON</span><span class="muted">Log in to the site</span></h1>
    <label>User <span class="k-field" data-size="lg"><input class="k-input" name="user" autocomplete="username" bind:value={user} required /></span></label>
    <label>Password <span class="k-field" data-size="lg"><input class="k-input" name="password" type="password" autocomplete="current-password" bind:value={password} required /></span></label>
    <Button type="submit" variant="primary" size="lg" disabled={busy}>Log in</Button>
    {#if problem}<p class="banner fault-text" role="alert">{problem}</p>{/if}
  </form>
</main>

<style>
  .login {
    display: grid;
    place-items: center;
    min-height: 100vh;
    padding: var(--space-4);
    background: var(--bg);
  }
  form {
    --accent-fill: var(--blue-60);
    --accent-fill-hover: var(--blue-60-hover);
    --accent-fill-active: var(--blue-80);
    --on-accent: var(--grey-0);
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    width: min(100%, 22rem);
    padding: var(--space-6);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  h1 {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin-bottom: var(--space-2);
  }
  .mark {
    font-size: var(--text-value);
    font-weight: var(--weight-bold);
    letter-spacing: 0.12em;
  }
  h1 .muted {
    font-size: var(--text-md);
  }
  label {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    color: var(--muted);
    font-size: var(--type-body);
    font-weight: var(--weight-semibold);
  }
  label .k-field {
    color: var(--text);
    font-weight: var(--weight-regular);
  }
</style>
