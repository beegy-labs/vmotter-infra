<script>
  import { onMount } from 'svelte';
  import PageHeader from '../../shared/ui/PageHeader.svelte';
  let { api, t, surface, managed, projectUser, changePassword, passwordMax, passwordMin, busy, currentPassword = $bindable(), newPassword = $bindable(), confirmPassword = $bindable() } = $props();
  let account = $state(null);
  let project = $state('');
  let error = $state('');
  let changing = $state(false);
  onMount(async () => {
    if (!managed || surface === 'admin') return;
    try {
      account = await api('/api/account');
      project = account?.project ?? '';
    } catch (failure) {
      error = failure.message;
    }
  });
  async function switchProject(event) {
    event.preventDefault();
    changing = true;
    error = '';
    try {
      await api('/api/account/project', {
        method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ project_id: project }),
      });
      window.location.reload();
    } catch (failure) {
      error = failure.message;
    } finally {
      changing = false;
    }
  }
</script>

<div class="account-page">
  <PageHeader><h1>{t("Account")}</h1></PageHeader>
  {#if error}<p class="error" role="alert">{t(error)}</p>{/if}
  {#if account?.projects.length > 1}
    <section class="panel account-card" aria-labelledby="shared-access-title">
      <h2 id="shared-access-title">{t('Shared access')}</h2>
      <form class="project-form" aria-labelledby="shared-access-title" aria-busy={changing} onsubmit={switchProject}>
        <label>{t('Active account')}
          <select bind:value={project}>
            {#each account.projects as id (id)}
              <option value={id}>{id === account.personal ? t('My account') : t('Shared account') + ' · ' + (id === 'default' ? 'admin' : id)}</option>
            {/each}
          </select>
        </label>
        <button class="primary" type="submit" disabled={changing || !project || project === account.project}>{t('Switch account')}</button>
      </form>
    </section>
  {/if}
  {#if managed || !projectUser}
    <details class="panel account-card setting">
      <summary>{t("Change password")}{#if account?.username} · {account.username}{/if}</summary>
      <form class="account-form" onsubmit={changePassword}>
        <label>{t("Username")}<input name="username" value={account?.username ?? (managed ? "" : "admin")} autocomplete="username" readonly /></label>
        <label>{t("Current password")}<input type="password" bind:value={currentPassword} autocomplete="current-password" maxlength={passwordMax} required /></label>
        <label>{t("New password")}<input type="password" bind:value={newPassword} autocomplete="new-password" aria-describedby="account-password-policy" minlength={passwordMin} maxlength={passwordMax} required /></label>
        <label>{t("Confirm new password")}<input type="password" bind:value={confirmPassword} autocomplete="new-password" minlength={passwordMin} maxlength={passwordMax} required /></label>
        <small id="account-password-policy">{t("Use at least {min} characters. Saving signs you out of all browser sessions.", { min: passwordMin })}</small>
        <button class="primary" type="submit" disabled={busy}>{t("Change password")}</button>
      </form>
    </details>
  {/if}
</div>

<style>
  .account-page { max-width: 704px; --account-inset: clamp(16px, 4.167vw, 32px); }
  .account-page h1 { font-size: 26px; line-height: 34px; }
  .account-card h2 { padding: var(--account-inset) var(--account-inset) 0; font-size: 16px; line-height: 24px; }
  .account-card summary { min-height: 44px; padding-inline: var(--account-inset); }
  .account-card summary:focus-visible { outline-offset: -3px; }
  .project-form, .account-form { display: grid; gap: 16px; padding: var(--account-inset); }
  .project-form { padding-top: 16px; }
  .project-form label, .account-form label { min-width: 0; }
  .project-form select { width: 100%; text-overflow: ellipsis; }
  .account-card :is(input, select, button) { min-height: var(--control-height); border-radius: var(--control-radius); }
  .account-card button { white-space: normal; }
  .account-form button { justify-self: start; }
  .account-form small { color: var(--muted); }
  @media (max-width: 960px) {
    .account-page { margin-inline: auto; }
  }
</style>
