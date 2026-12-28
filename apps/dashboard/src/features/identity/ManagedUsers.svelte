<script>
  import { onMount } from 'svelte';
  let { api, t, passwordMin, passwordMax } = $props();
  const usersApi = '/api/users';
  let users = $state([]);
  let selected = $state('');
  let username = $state('');
  let password = $state('');
  let role = $state('');
  let enabled = $state(true);
  let busy = $state(false);
  let error = $state('');
  let user = $derived(users.find(item => item.id === selected));

  async function load() {
    users = await api(usersApi);
  }

  onMount(() => {
    load().catch(failure => { error = failure.message; });
  });

  function edit(event) {
    selected = event.currentTarget.value;
    const existing = users.find(item => item.id === selected);
    role = existing?.installation_role ?? '';
    enabled = existing?.enabled ?? true;
    password = '';
  }

  async function submit(path, method, payload) {
    busy = true;
    error = '';
    try {
      const result = await api(path, {
        method, headers: { 'Content-Type': 'application/json' },
        ...(payload && { body: JSON.stringify(payload) }),
      });
      password = '';
      await load();
      if (result?.id) selected = result.id;
    } catch (failure) {
      error = failure.message;
      if (failure.status === 409) {
        try { await load(); } catch {}
      }
    } finally {
      busy = false;
    }
  }

  function save(event) {
    event.preventDefault();
    const installation_role = role || null;
    if (user) {
      void submit(usersApi + '/' + user.id, 'PATCH', {
        version: user.version, enabled, installation_role, password: password || null,
      });
    } else {
      void submit(usersApi, 'POST', { username, password, installation_role });
    }
  }
</script>

<section class="panel">
  <div class="panel-heading"><h2>{t('Users')}</h2></div>
  {#if error}<p class="error" role="alert">{t(error)}</p>{/if}
  <form class="create-form" onsubmit={save}>
    <label>{t('User')}
      <select value={selected} onchange={edit} disabled={busy}>
        <option value="">{t('New user')}</option>
        {#each users as item (item.id)}<option value={item.id}>{item.username}</option>{/each}
      </select>
    </label>
    {#if !user}
      <label>{t('Username')} <input bind:value={username} minlength="2" maxlength="100" required /></label>
    {/if}
    <label>{t('Installation role')}
      <select bind:value={role}>
        <option value="">{t('Console user')}</option>
        <option value="admin">{t('Administrator')}</option>
        <option value="viewer">{t('Viewer')}</option>
      </select>
    </label>
    {#if user}
      <label><input type="checkbox" bind:checked={enabled} /> {t('Enabled')}</label>
    {/if}
    <label>{t(user ? 'New password' : 'Password')}
      <input type="password" bind:value={password} minlength={passwordMin} maxlength={passwordMax}
        required={!user} autocomplete="new-password" />
    </label>
    <button class="primary" disabled={busy}>{t(user ? 'Save user' : 'Create user')}</button>
  </form>
</section>
