<script>
  import { onMount } from 'svelte';
  let { api, t, readOnly } = $props();
  let rows = $state([]);
  let networks = $state([]);
  let busy = $state(false);
  let loaded = $state(false);
  let creating = $state(false);
  let error = $state('');
  let name = $state('');
  let subnet = $state('');
  let mode = $state('standalone');
  let access = $state('private');
  let memory = $state(2);
  let shards = $state(3);
  let replicas = $state(1);
  let previous;
  const count = $derived(mode === 'cluster' ? shards * (replicas + 1) : 1);
  const states = { requested: 'Requested', provisioning: 'Provisioning', ready: 'Ready', failed: 'Failed' };
  const path = '/api/valkeys';

  async function refresh() {
    if (busy) return;
    busy = true;
    error = '';
    try {
      const [services, choices] = await Promise.all([api(path), api('/api/instance-subnets')]);
      rows = services;
      networks = choices.filter(n => n.valkey_eligible);
      if (!networks.some(n => n.id === subnet)) subnet = networks.length === 1 ? networks[0].id : '';
      loaded = true;
    } catch (e) {
      error = e.message;
    } finally {
      busy = false;
    }
  }

  async function submit(event) {
    event.preventDefault();
    if (busy || readOnly || !subnet) return;
    busy = true;
    error = '';
    try {
      const body = { ...(access === 'public' ? {allowed_cidr:cidr.trim()} : {}), name, subnet_id: subnet, mode, access, memory_gib: memory,
        shards: mode === 'cluster' ? shards : 1, replicas: mode === 'cluster' ? replicas : 0 };
      const key = JSON.stringify(body);
      if (previous?.key !== key) previous = { key, id: crypto.randomUUID() };
      await api(path, { method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ ...body, request_id: previous.id }) });
      previous = undefined;
      creating = false;
      name = ''; cidr = ''; filter = ''; query = '';
      access = 'private';
    } catch (e) {
      error = e.message;
      return;
    } finally {
      busy = false;
    }
    await refresh();
  }

  let filter = $state('');
  let query = $state('');
  let selected = $state('');
  let tab = $state(0);
  let hostname = $state('');
  let cidr = $state('');
  let copied = $state('');
  const tabs = ['Connection details','Custom domain','Access control','Activity'];
  const row = $derived(rows.find(item => item.id === selected));
  const visible = $derived(rows.filter(item => (!filter || filter === item.state) &&
    [item.name,item.endpoint,item.domain?.hostname].some(value => value?.includes(query.trim().toLowerCase()))));
  const domain = $derived(row?.domain);
  let database = $state(0);
  let usePublic = $state(false);
  const external = $derived(tab === 1 || row?.access === 'public' || (usePublic && !!row?.public_route));
  const endpoint = $derived(tab === 1 && domain?.status === 'active' ? domain.hostname :
    usePublic && row?.public_route ? row.public_route.hostname : row?.endpoint);
  const cluster = $derived(row?.mode === 'cluster');
  const cli = $derived('valkey-cli ' + (cluster ? '-c ' : '-n ' + database + ' ') +
    '--tls ' + (external ? '' : '--cacert ca.crt ') +
    '--cert client.crt --key client.key -h ' + endpoint + ' --sni ' + endpoint + ' -p 6379 --user app --askpass');
  const env = $derived('VALKEY_HOST=' + endpoint + '\nVALKEY_PORT=6379\nVALKEY_USERNAME=app\nVALKEY_DATABASE=' +
    (cluster ? 0 : database) + '\nVALKEY_TLS=true\nVALKEY_CLUSTER=' + cluster +
    (external ? '' : '\nVALKEY_CA_CERT=/etc/valkey/ca.crt') +
    '\nVALKEY_CLIENT_CERT=/etc/valkey/client.crt\nVALKEY_CLIENT_KEY=/etc/valkey/client.key');
  function chooseDatabase(value) {
    database = value;
    try { localStorage.setItem('valkey.db.' + row.id, String(value)); } catch { /* storage disabled */ }
  }
  const networkName = id => networks.find(n => n.id === id)?.name ?? '—';
  function open(item) {
    selected = item.id;
    usePublic = false;
    database = 0;
    if (item.mode === 'standalone') {
      try {
        const saved = Number(localStorage.getItem('valkey.db.' + item.id));
        if (Number.isInteger(saved) && saved >= 0 && saved <= 15) database = saved;
      } catch { /* storage disabled */ }
    }
    tab = item.state === 'ready' ? 0 : 3;
    hostname = item.domain?.hostname ?? '';
    error = '';
    copied = '';
  }
  async function copy(value) {
    try { await navigator.clipboard.writeText(value); copied = value; }
    catch (e) { error = e.message; }
  }
  async function change(action) {
    if (busy || readOnly || !row) return;
    if (action === 'cancel' && !window.confirm(t('Cancel this pending request?'))) return;
    busy = true;
    error = '';
    try {
      await api(path, {method:'PATCH', headers:{'Content-Type':'application/json'},
        body:JSON.stringify({action,id:row.id,...(action === 'domain' ? {hostname:hostname.trim()} : {})})});
      if (action === 'cancel') selected = '';
    } catch (e) { error = e.message; return; }
    finally { busy = false; }
    await refresh();
  }
  onMount(() => { void refresh(); });
</script>

{#snippet badge(item)}
  <span class="badge" class:ok={item.state === 'ready'} class:bad={item.state === 'failed'}>● {t(states[item.state])}</span>
{/snippet}
{#snippet clipboard(value)}
  <button class="secondary" onclick={() => copy(value)}>{t(copied === value ? 'Copied' : 'Copy')}</button>
{/snippet}
{#snippet line(label,value,canCopy=false)}
  <div class="line"><span>{t(label)}</span><strong>{value}</strong>{#if canCopy}{@render clipboard(value)}{/if}</div>
{/snippet}
<section class="vk">
  <div class="bar">
    {#if row}<h2>{row.name}</h2>{@render badge(row)}
    {:else if creating}<h2>{t('Request Valkey')}</h2>
    {:else}<p>{t('Dedicated VMs · TLS required · Port 6379')}</p>{/if}
    <div class="spacer"></div>
    {#if !creating}<button class="secondary" disabled={busy} onclick={refresh}>{t('Refresh')}</button>{/if}
    {#if row}<button class="secondary" disabled={busy} onclick={() => { selected=''; error=''; }}>{t('Back to list')}</button>
    {:else if !readOnly && !creating}
      <button class="primary" disabled={busy || !networks.length} onclick={() => creating = true}>＋ {t('Request Valkey')}</button>
    {/if}
  </div>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if loaded && !networks.length}<p>{t('A subnet with managed Edge DNS is required.')}</p>{/if}
  {#if creating}
    <form onsubmit={submit}>
      <fieldset class="panel" disabled={busy}>
        <h3>{t('Basic settings')}</h3>
        <label>{t('Name')}<input required pattern={/^[a-z][a-z0-9\-]{0,46}[a-z0-9]$/.source} maxlength="48" placeholder="orders-cache" bind:value={name} /></label>
        <div class="pair">
          <label>{t('VPC / Subnet')}<select required bind:value={subnet}>
            <option value="" disabled>{t('Select a subnet')}</option>
            {#each networks as network}<option value={network.id}>{network.name} · {network.prefix}</option>{/each}
          </select></label>
          <label>{t('Topology')}<select bind:value={mode}>
            <option value="standalone">{t('Single node')}</option><option value="cluster">{t('Cluster mode')}</option>
          </select></label>
        </div>
        {#if mode === 'cluster'}
          <div class="pair">
            <label>{t('Shards')}<input type="number" min="3" max="16" required bind:value={shards} /></label>
            <label>{t('Replicas per shard')}<select bind:value={replicas}><option value={1}>1</option><option value={2}>2</option></select></label>
          </div>
          <p>{t('Use a cluster client with access to every node hostname.')}</p>
        {/if}
        <div>{t('Memory per node')}</div>
        <div class="sizes">{#each [1,2,4] as size}
          <label class:chosen={memory === size}><input type="radio" bind:group={memory} value={size} />{size} GiB</label>
        {/each}</div>
        <label>{t('Endpoint access')}<select bind:value={access}>
          <option value="private">{t('Private only')}</option><option value="public">{t('Public via Edge')}</option>
        </select></label>
        {#if access === 'public'}
          <label>{t('Allowed IPv4 CIDR')}<input required placeholder="203.0.113.18/32" bind:value={cidr} /></label>
        {/if}
        <p class="hint">{t(access === 'private' ? 'Private DNS only. No public endpoint.' : 'Public access requires separate Edge activation.')}</p>
      </fieldset>
      <aside class="panel">
        <h3>{t('Request summary')}</h3>
        {@render line('Topology',Number.isInteger(count) ? count + ' VM' : '—')}
        {@render line('Memory per node',memory+' GiB')}
        {@render line('Port','6379 · TLS')}
        {@render line('Endpoint access',t(access === 'private' ? 'Private only' : 'Public via Edge'))}
        <p>{t('Submitting a request does not start a VM.')}</p>
        <div class="bar">
          <button type="button" class="secondary" disabled={busy} onclick={() => { creating=false;error=''; }}>{t('Cancel')}</button>
          <button class="primary" disabled={busy || !subnet}>{t('Submit request')}</button>
        </div>
      </aside>
    </form>
  {:else if row}
    <p>{networkName(row.subnet_id)}　·　{t(row.mode === 'cluster' ? 'Cluster mode' : 'Single node')}　·　{row.shards * (row.replicas+1)} VM × {row.memory_gib} GiB</p>
    <div class="bar">{#each tabs as title,i}
      <button class="link" class:chosen={tab===i} onclick={() => tab=i}>{t(title)}</button>
    {/each}</div>
    <div class="panel">
      <h3>{t(tabs[tab])}</h3>
      {#if tab===0}
        {@render line('Default address',row.endpoint || t('Endpoint not active'),!!row.endpoint)}
        {#if row.public_route}{@render line('Public via Edge',row.public_route.hostname,true)}{/if}
        {@render line('Port','6379 · mTLS')}
        {#if row.endpoint}{@render line('Username','app')}{/if}
      {:else if tab===1}
        {#if row.access==='private' && !row.public_route}<p>{t('Private DNS only. No public endpoint.')}</p>
        {:else if domain?.status === 'active'}
          {@render line('Custom domain',domain.hostname,true)}
          {@render line('Default address',row.public_route?.hostname ?? row.target,true)}
        {:else}
          {#if !readOnly && domain?.status!=='verified'}
            <div class="bar"><input aria-label={t('Custom domain')} placeholder="cache.example.com" bind:value={hostname} />
              {#if domain && hostname===domain.hostname}
                <button class="primary" disabled={busy} onclick={() => change('verify')}>{t('Check DNS')}</button>
              {:else}
                <button class="primary" disabled={busy || !hostname.trim()} onclick={() => change('domain')}>{t('Get DNS records')}</button>
              {/if}
            </div>
          {/if}
          {#if domain}
            {@render line('CNAME',domain.hostname)}
            {@render line('Target',row.public_route?.hostname ?? row.target,true)}
            {@render line('TXT','_vmotter.'+domain.hostname)}
            {@render line('Value','vmotter-verify='+domain.challenge,true)}
            <p class="hint" class:bad={domain.status.endsWith('_error')}>{t(({verified:'DNS verified. TLS activation pending.',cname_error:'Check the CNAME target.',txt_error:'Check the TXT verification value.'})[domain.status] || 'Waiting for DNS verification')}</p>
          {/if}
        {/if}
      {:else if tab===2}
        {@render line('VPC / Subnet',networkName(row.subnet_id))}
        {@render line('Endpoint access',row.public_route ? 'VPC + Edge' : t(row.access==='private'?'Private only':'Public via Edge'))}
        {#if row.public_route}
          {@render line('Public via Edge',row.public_route.hostname,true)}
          {@render line('Allowed IPv4 CIDR',row.public_route.allowed)}
        {/if}
        {#if row.allowed_cidr}{@render line('Allowed IPv4 CIDR',row.allowed_cidr)}{/if}
      {:else}
        {@render line('Requested',new Date(row.created_at).toLocaleString())}
        {@render line('Status',t(states[row.state]))}
        {#if domain?.checked_at}{@render line('Check DNS',new Date(domain.checked_at).toLocaleString())}{/if}
        {#if row.state==='requested'}
          <p>{t('Submitting a request does not start a VM.')}</p>
          {#if !readOnly}<button class="secondary" disabled={busy} onclick={() => change('cancel')}>{t('Cancel request')}</button>{/if}
        {/if}
      {/if}
    </div>
    {#if endpoint && (tab===0 || (tab===1 && domain?.status==='active'))}
      <div class="panel">
        <div class="bar">
          {#if tab === 0 && row.public_route}
            <label>{t('Endpoint access')}
              <select bind:value={usePublic}>
                <option value={false}>VPC</option>
                <option value={true}>{t('Public via Edge')}</option>
              </select>
            </label>
          {/if}
          {#if !cluster}
            <label>Database (0–15)
              <select value={database} onchange={event => chooseDatabase(Number(event.currentTarget.value))}>
                {#each Array.from({length:16}, (_,i) => i) as index}
                  <option value={index}>DB {index}</option>
                {/each}
              </select>
            </label>
          {/if}
        </div>
        <div class="bar"><h3>.env</h3><div class="spacer"></div>{@render clipboard(env)}</div>
        <code>{env}</code>
        <p>VALKEY_PASSWORD · Secret</p>
      </div>
      <div class="panel"><div class="bar"><h3>Valkey CLI</h3><div class="spacer"></div>{@render clipboard(cli)}</div><code>{cli}</code></div>
    {/if}
  {:else if loaded}
    <div class="panel summary">
      {#each [['Total',rows.length],['Ready',rows.filter(r=>r.state==='ready').length],['Provisioning',rows.filter(r=>['requested','provisioning'].includes(r.state)).length],['Custom domain',rows.filter(r=>r.domain?.status==='active').length]] as metric}
        <div><p>{t(metric[0])}</p><strong>{metric[1]}</strong></div>
      {/each}
    </div>
    <div class="panel">
      <div class="bar">
        <h3>{t('Instances')}</h3><div class="spacer"></div>
        <input type="search" placeholder={t('Search name or address')} aria-label={t('Search name or address')} bind:value={query} />
        <select aria-label={t('Status')} bind:value={filter}><option value="">{t('All statuses')}</option>
          {#each Object.entries(states) as [id,title]}<option value={id}>{t(title)}</option>{/each}
        </select>
      </div>
      <div class="entry labels"><span>{t('Name')}</span><span>{t('Memory per node')}</span><span>{t('Default address')}</span><span>{t('Status')}</span></div>
      {#each visible as item (item.id)}
        <article class="entry">
          <div><button class="link" onclick={() => open(item)}>{item.name}</button><p>{networkName(item.subnet_id)}</p></div>
          <div>{item.memory_gib} GiB<p>{item.shards * (1 + item.replicas)} VM</p></div>
          <div>{item.endpoint || t('Endpoint not active')}<p>TLS · 6379</p></div>
          <div>{@render badge(item)}</div>
          <button class="link" onclick={() => open(item)}>{t(item.state==='ready'?'Connection details':'Activity')} ›</button>
        </article>
      {:else}<p class="empty">{t(rows.length ? 'No results' : 'No Valkey instances in this account.')}</p>{/each}
    </div>
  {/if}
</section>
<style>
  .vk {min-width:0; color:var(--ink,#1d3044); font-size:14px; overflow-wrap:anywhere}
  .panel {background:var(--panel,white);border:1px solid var(--line,#dae3e6);border-radius:9px;padding:22px;margin:16px 0;min-width:0}
  .bar,.sizes,.summary {display:flex;align-items:center;flex-wrap:wrap;gap:12px}
  .bar {margin:12px 0}
  .spacer {flex:1}
  h2,h3 {margin:0}
  h3 {font-size:16px}
  p,.line span,.labels {color:var(--muted,#536980);font-size:13px}
  p {margin:7px 0;line-height:1.6}
  .summary>div {flex:1;padding:0 12px;border-left:1px solid var(--line,#dae3e6)}
  .summary>div:first-child {border:none}
  .summary strong {font-size:22px}
  .summary>div:nth-child(2) strong,.link {color:#086b58}
  .entry,.line {display:grid;align-items:center;gap:12px;padding:16px 12px;border-bottom:1px solid var(--line,#dae3e6)}
  .entry {grid-template-columns:1.2fr 1fr 2.4fr 1fr 1fr}
  .line {grid-template-columns:minmax(90px,27%) 1fr auto;padding:15px 0}
  .labels {background:#f5f7f9;border:0;border-radius:6px;padding-block:10px}
  .entry:last-child {border:none}
  .link {border:0;background:transparent;font-weight:650;padding:6px 0;text-align:left}
  .bar .link {padding:10px 14px}
  .badge {display:inline-block;padding:6px 12px;font-size:12px;color:#895100;background:#fff2d8;border-radius:24px}
  .hint,.ok,.chosen {background:#e3f3ec;color:#076552}
  .hint {padding:14px;border-radius:6px}
  .bad,p[role=alert] {background:#fff0ee;color:#a33328;padding:12px}
  form,.pair {display:grid;grid-template-columns:1.9fr 1fr;align-items:start;gap:20px}
  .pair {grid-template-columns:repeat(2,minmax(0,1fr))}
  fieldset,label {display:grid;gap:10px;min-width:0}
  fieldset {gap:18px}
  input,select {width:100%;min-width:0}
  .bar input,.bar select {width:auto;max-width:100%}
  .sizes label {flex:1;display:flex;align-items:center;padding:15px 10px;border:1px solid #d6dfe5;border-radius:6px}
  .sizes .chosen {border-color:#15866f}
  input[type=radio] {width:16px;height:16px;accent-color:#086b58}
  code {display:block;background:#0b3735;color:#c3f698;padding:18px;border-radius:7px;white-space:pre-wrap}
  .empty {text-align:center;padding:30px 0}
  @media(max-width:900px){
    form,.pair {grid-template-columns:minmax(0,1fr);gap:0}
    .pair {gap:14px}
    .panel {padding:14px}
    .summary>div {flex-basis:40%}
    .entry {grid-template-columns:1fr 1fr}
    .labels,.spacer {display:none}
    .sizes {gap:4px}
    .sizes label {padding:10px 4px;font-size:12px}
    .bar input {flex:1;min-width:130px}
  }
</style>
