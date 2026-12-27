<script>
  import { workspaceMenus, parentPage } from './admin-navigation.js';

  let { surface, readOnly, projectUser = false, managedAccount = false, page, titles, select, t, signOut, busy, languagePicker, routeDenied, deniedView, children } = $props();
  let menus = $derived(workspaceMenus(surface, readOnly, projectUser, managedAccount));
  let current = $derived(parentPage[page] ?? page);
  function findGroup(groups, target) {
    return groups.find(([, ...items]) => items.includes(target));
  }

  let mode = $derived(findGroup(menus.monitor, current) ? 'monitor' : 'manage');
  let modes = $derived(Object.keys(menus).filter(key => menus[key].length));
  let groups = $derived(menus[mode] ?? []);
  let group = $derived(findGroup(groups, current));
  let remembered = {};
  let product = $derived(surface === 'admin' ? 'Infra / Admin'
    : surface === 'console' ? 'Infra / Console' : 'Infra');
  let accountRole = $derived(projectUser || readOnly ? 'User' : 'Administrator');
  const menuNumber = index => String(index + 1).padStart(2, '0');
  const labels = { manage: 'Manage', monitor: 'Monitor' };

  function visit(target) {
    if (!target || (target === page && !routeDenied)) return;
    remembered[mode] = current;
    select(target);
  }

  function switchMode(next) {
    if (mode === next) return;
    const previous = remembered[next];
    visit(findGroup(menus[next], previous) ? previous : menus[next][0][1]);
  }
</script>

{#if routeDenied}
  {@render deniedView()}
{:else}
<div class="workspace-layout" class:profile={page === 'profile'}>
  <a class="admin-skip" href="#workspace-content">{t('Skip to content')}</a>
  <aside class="workspace-sidebar">
    <div class="workspace-brand">
      <span class="brand-tile"><img class="brand-mark" src="/vmotter-mark.png?v=2" alt="" /></span>
      <div><strong>VMOtter</strong><small>{product}</small></div>
    </div>
    <nav class="mode-nav" aria-label={t('Workspace')}>
      {#each modes as item (item)}
        <button type="button" aria-pressed={item === mode} onclick={() => switchMode(item)}>{t(labels[item])}</button>
      {/each}
    </nav>
    <nav class="destinations" aria-label={t('Navigation')}>
      {#each groups as entry, index (entry[1])}
        <button type="button" aria-current={group === entry ? 'page' : undefined} onclick={() => visit(entry[1])}>
          <span class="menu-number" aria-hidden="true">{menuNumber(index)}</span>
          {t(entry[0])}
        </button>
      {/each}
    </nav>
    <div class="workspace-account">
      <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true">
        <circle cx="12" cy="7" r="4" /><path d="M3 21a9 9 0 0 1 18 0" />
      </svg>
      <div><strong>{t(accountRole)}</strong>{#if readOnly}<small>{t('Read only')}</small>{/if}</div>
    </div>
  </aside>
  <div class="workspace-shell">
    <header class="workspace-bar">
      <div class="location">
        <span>{t(labels[mode])}</span>
        {#if page !== 'instances'}<span aria-hidden="true">/</span><strong>{t(group?.[0] ?? titles[page])}</strong>{/if}
        {#if readOnly}<span class="pill">{t('Read only')}</span>{/if}
      </div>
      <select class="compact" aria-label={t('Navigation')} value={group?.[1]} onchange={event => visit(event.currentTarget.value)}>
        {#each groups as entry, index (entry[1])}<option value={entry[1]}>{menuNumber(index)} {t(entry[0])}</option>{/each}
      </select>
      <div class="workspace-actions">
        {@render languagePicker()}
        <button type="button" class="secondary" onclick={signOut} disabled={busy}>{t('Sign out')}</button>
      </div>
    </header>
    {#if group && group.length > 2}
      <nav class="tools" aria-label={t(group[0])}>
        {#each group.slice(1) as target}
          <button type="button" aria-current={current === target ? 'page' : undefined} onclick={() => visit(target)}>{t(titles[target])}</button>
        {/each}
      </nav>
    {/if}
    <main class="workspace" id="workspace-content" tabindex="-1">
      {@render children()}
    </main>
  </div>
</div>
{/if}

<style>
  .workspace-layout {
    color: var(--ink);
    background: var(--canvas);
    font-family: Pretendard, system-ui, sans-serif;
    font-variant-numeric: tabular-nums;
    display: grid;
    grid-template-columns: var(--sidebar-width) minmax(0, 1fr);
    min-height: 100dvh;
  }
  .workspace-sidebar {
    position: sticky;
    top: 0;
    display: flex;
    flex-direction: column;
    padding: 22px 16px;
    height: 100dvh;
    overflow-y: auto;
    background: var(--nav-surface);
    color: var(--nav-ink);
  }
  .workspace-brand, .workspace-account {
    display: flex;
    align-items: center;
    gap: 12px;
    overflow-wrap: anywhere;
  }
  .workspace-brand { min-height: 60px; padding: 7px 10px; font-size: 18px; line-height: 26px; }
  .workspace-brand strong { display: block; }
  .workspace-brand small, .workspace-account small { display: block; color: var(--nav-muted); font-size: 13px; font-weight: 600; line-height: 20px; }
  .brand-tile {
    display: grid;
    place-items: center;
    flex: none;
    width: 40px;
    height: 40px;
    border-radius: var(--radius);
    background: var(--nav-active);
  }
  .brand-tile .brand-mark { width: 36px; height: 36px; }
  .mode-nav {
    display: flex;
    gap: 4px;
    margin-top: 26px;
    padding: 4px;
    border-radius: var(--radius);
    background: var(--nav-line);
  }
  nav button {
    border: 0;
    border-radius: var(--control-radius);
    background: transparent;
    white-space: normal;
    overflow-wrap: anywhere;
    font-weight: 600;
  }
  .mode-nav button {
    flex: 1 1 0;
    min-width: 0;
    min-height: 40px;
    padding: 4px 6px;
    color: var(--nav-muted);
  }
  .mode-nav button { word-break: keep-all; }
  .mode-nav button:hover, .mode-nav button[aria-pressed=true] {
    background: var(--nav-active);
    color: var(--nav-surface);
  }
  .destinations { display: grid; gap: 4px; margin-block: 26px; }
  .destinations button {
    display: grid;
    grid-template-columns: 17px minmax(0, 1fr);
    align-items: center;
    gap: 14px;
    min-height: 48px;
    padding: 8px 16px;
    color: var(--nav-muted);
    font-weight: 500;
    text-align: start;
  }
  .destinations button:is(:hover, [aria-current]) { background: var(--nav-line); color: var(--nav-ink); }
  .destinations button[aria-current] { font-weight: 700; }
  .menu-number { font: 500 14px/22px "IBM Plex Mono", ui-monospace, monospace; }
  [aria-current] .menu-number, .workspace-account svg { color: var(--nav-active); }
  .workspace-sidebar button:focus-visible { outline: 2px solid var(--nav-active); outline-offset: 2px; }
  .mode-nav button[aria-pressed=true]:focus-visible { outline-offset: -4px; outline-color: var(--nav-surface); }
  .workspace-account {
    margin-top: auto;
    min-height: 64px;
    padding: 16px 12px 0;
    border-top: 1px solid var(--nav-line);
  }
  .workspace-account svg { flex: none; }
  .workspace-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 12px;
    min-height: var(--workspace-header-height);
    padding: 12px var(--workspace-gutter);
    border-bottom: 1px solid var(--line);
    background: var(--surface);
  }
  .location, .tools, .workspace-actions { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
  .location { color: var(--muted); overflow-wrap: anywhere; }
  .location > span:first-child { font-size: 13px; }
  .location strong { color: var(--ink); }
  .workspace-actions { justify-content: end; gap: 12px; margin-inline-start: auto; }
  .tools { padding: 12px var(--workspace-gutter) 0; }
  .tools button { min-height: 36px; font-size: 13px; }
  .tools button:is(:hover, [aria-current]) { color: #105949; background: #e1efe9; }
  .tools [aria-current] { font-weight: 700; }
  .compact { display: none; }
  .workspace { width: min(100%, 100rem); padding: 30px var(--workspace-gutter) 30px; }
  .workspace:focus { outline: none; }
  @media (max-width: 960px) {
    .workspace-layout { grid-template-columns: minmax(0, 1fr); }
    .workspace-layout.profile {
      grid-template-rows: auto 1fr;
      --workspace-gutter: clamp(16px, 4.167vw, 32px);
    }
    .profile .workspace-sidebar { min-height: 76px; }
    .workspace-sidebar {
      position: static;
      flex-direction: row;
      justify-content: space-between;
      align-items: center;
      gap: 12px;
      height: auto;
      padding: 8px var(--workspace-gutter);
    }
    .workspace-brand { min-height: auto; padding: 0; }
    .mode-nav { margin: 0; }
    .mode-nav button { min-width: 72px; }
    .destinations, .workspace-account, .location:not(:has(.pill)) { display: none; }
    .location > :not(.pill) { display: none; }
    .compact { display: revert; flex: 1 1 12rem; width: auto; min-width: 0; }
  }
  @media (max-width: 640px) {
    .workspace-brand { font-size: 16px; gap: 8px; }
    .workspace-brand small { font-size: 11px; }
    .brand-tile { width: 32px; height: 32px; }
    .brand-tile .brand-mark { width: 24px; height: 24px; }
    .mode-nav button { min-width: min(68px, 22vw); }
    .workspace-actions { gap: 8px; }
    .compact { flex-basis: 100%; }
    .workspace { padding-block: 20px 24px; }
  }
</style>
