<script lang="ts">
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
  <form class="panel" onsubmit={submit} data-testid="login" aria-labelledby="login-heading">
    <h1 id="login-heading"><span class="mark">IRON</span> <span class="muted">Log in to the site</span></h1>
    <label>User <input name="user" autocomplete="username" bind:value={user} required /></label>
    <label>Password <input name="password" type="password" autocomplete="current-password" bind:value={password} required /></label>
    <button type="submit" class="primary" disabled={busy}>Log in</button>
    {#if problem}<p class="banner fault-text" role="alert">{problem}</p>{/if}
  </form>
</main>

<style>
  .login {
    display: grid;
    place-items: center;
    min-height: 100vh;
    padding: var(--space-4);
  }
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    width: min(100%, 22rem);
    padding: var(--space-6);
  }
  h1 {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin-bottom: var(--space-2);
    font-size: 1.75rem;
  }
  .mark {
    font-weight: 800;
    letter-spacing: 0.12em;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    color: var(--muted);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  input {
    color: var(--text);
    font-size: var(--text-md);
    font-weight: 400;
  }
  button {
    min-height: 2.75rem;
    font-size: var(--text-md);
  }
</style>
