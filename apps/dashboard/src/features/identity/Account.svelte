<script>
  import { onMount } from 'svelte';
  import PageHeader from '../../shared/ui/PageHeader.svelte';
  let { api, t, surface, managed, changePassword, passwordMax, passwordMin, busy, currentPassword = $bindable(), newPassword = $bindable(), confirmPassword = $bindable() } = $props();
  let account = $state(null);
  let error = $state('');
  onMount(async () => {
    if (!managed || surface === 'admin') return;
    try {
      account = await api('/api/account');
    } catch (failure) {
      error = failure.message;
    }
  });
</script>

<div class="account-page">
  <PageHeader><h1>{t("Account")}</h1></PageHeader>
  {#if error}<p class="error" role="alert">{t(error)}</p>{/if}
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
</div>

<style>
  .account-page { max-width: 704px; --account-inset: clamp(16px, 4.167vw, 32px); }
  .account-page h1 { font-size: 26px; line-height: 34px; }
  .account-card summary { min-height: 44px; padding-inline: var(--account-inset); }
  .account-card summary:focus-visible { outline-offset: -3px; }
  .account-form { display: grid; gap: 16px; padding: var(--account-inset); }
  .account-form label { min-width: 0; }
  .account-card :is(input, button) { min-height: var(--control-height); border-radius: var(--control-radius); }
  .account-card button { white-space: normal; }
  .account-form button { justify-self: start; }
  .account-form small { color: var(--muted); }
  @media (max-width: 960px) {
    .account-page { margin-inline: auto; }
  }
</style>
