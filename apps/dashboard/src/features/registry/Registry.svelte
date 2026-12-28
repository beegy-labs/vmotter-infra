<script>
  import { onMount } from 'svelte';
  let { api, t, readOnly } = $props();
  let data = $state(null), error = $state(''), busy = $state(false);
  let name = $state(''), selected = $state(''), username = $state(''), access = $state('pull');
  let secret = $state(null);
  const repo = $derived(data?.repositories.find(r => r.id === selected));
  const manage = $derived(data?.operator && !readOnly);
  const path = '/api/registry';
  async function sync(body, method = 'POST', credentials = false) {
    if (busy) return;
    busy = true;
    secret = null;
    error = '';
    try {
      if (body) {
        const result = await api(path + (credentials ? '/credentials' : ''), {
          method, headers: {'Content-Type':'application/json'}, body: JSON.stringify(body)
        });
        if (result.token) secret = result;
      }
      data = await api(path);
      selected = data.repositories.find(r => r.name === body?.name)?.id ||
        data.repositories.find(r => r.id === selected)?.id || data.repositories[0]?.id || '';
      name = username = '';
      access = 'pull';
    } catch (e) { error = e.message; }
    finally { busy = false; }
  }
  onMount(() => { void sync(); });
</script>
<div class="vcr">
  {#if error}<p role="alert">{error}</p>{/if}
  {#if data && !data.host}<p>{t('Registry endpoint is not configured.')}</p>{/if}
  {#if manage}
    <form onsubmit={e => {e.preventDefault(); sync({action:'create', name});}}>
      <input aria-label={t('Repository name')} placeholder="verobee-api" bind:value={name} maxlength="63" required pattern="[a-z][a-z0-9]*(-[a-z0-9]+)*" />
      <button class="primary" disabled={busy}>{t('New private repository')}</button>
    </form>
  {/if}
  {#if repo}
    <select aria-label={t('Repository name')} disabled={busy} bind:value={selected} onchange={() => {secret = null; username = ''; access = 'pull';}}>
      {#each data.repositories as item}<option value={item.id}>{item.name}</option>{/each}
    </select>
    {#if data.host}<code>{data.host}/{repo.path}</code>{/if}
    {#if manage}
      <section class="panel">
        <h2>{t('Access control')}</h2>
        <form onsubmit={e => {e.preventDefault(); sync({action:'grant', repository:selected, username, access});}}>
          <input placeholder={t('Account username')} aria-label={t('Account username')} bind:value={username} required />
          <select aria-label={t('Access control')} bind:value={access}><option value="pull">Pull</option><option value="push">Pull + Push</option></select>
          <button disabled={busy}>{t('Save access')}</button>
        </form>
        {#each repo.grants ?? [] as grant}
          <div class="line"><strong>{grant.username}</strong> {grant.push ? 'Pull + Push' : 'Pull'}
            <button disabled={busy} onclick={() => sync({action:'grant', repository:selected, username:grant.username, access:'remove'})}>{t('Remove access')}</button>
          </div>
        {:else}<p>{t('No users have access.')}</p>{/each}
      </section>
    {/if}
    {#if repo.pull}
      <section class="panel">
        <h2>Docker CLI</h2>
        {#if data.host}
          <div class="line">
            <button disabled={busy} onclick={() => sync({repository:selected,push:false},'POST',true)}>{t('Issue pull token')}</button>
            {#if repo.push && !readOnly}<button disabled={busy} onclick={() => sync({repository:selected,push:true},'POST',true)}>{t('Issue push token')}</button>{/if}
          </div>
          {#if secret}
            <p>{t('Copy this password now. It expires in 12 hours.')}</p>
            <code>docker login {data.host} -u {secret.username}</code>
            <input type="password" aria-label="Docker token" readonly value={secret.token} onclick={e => e.currentTarget.select()} />
            <button onclick={() => secret=null}>{t('Close')}</button>
          {/if}
          <code>docker pull {data.host}/{repo.path}:latest</code>
        {/if}
        {#each repo.tokens ?? [] as token}
          <div class="line"><code>{token.id}</code> {token.push ? 'Pull + Push' : 'Pull'} · {new Date(token.expires).toLocaleString()}
            <button disabled={busy} onclick={() => sync({id:token.id},'DELETE',true)}>{t('Revoke token')}</button>
          </div>
        {/each}
      </section>
    {/if}
  {:else if data}<p>{t('No repositories available.')}</p>{/if}
</div>
<style>
  .vcr {display:grid;gap:16px;max-width:960px}
  form,.line {display:flex;flex-wrap:wrap;gap:12px;align-items:center;margin:12px 0}
  .line button {margin-left:auto}
  input {flex:1;min-width:0}
  code {overflow-wrap:anywhere;display:block;margin:10px 0}
  section {padding:20px;min-width:0}
  h2 {font-size:1rem}
</style>
