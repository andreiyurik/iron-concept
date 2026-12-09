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
  <h1>IRON</h1>
  <form onsubmit={submit} data-testid="login">
    <label>User <input name="user" autocomplete="username" bind:value={user} required /></label>
    <label>Password <input name="password" type="password" autocomplete="current-password" bind:value={password} required /></label>
    <button type="submit" disabled={busy}>Log in</button>
    {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  </form>
</main>

<style>
  .login {
    max-width: 20rem;
    margin: 4rem auto;
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }
  .problem {
    margin: 0;
    color: var(--alarm);
  }
</style>
