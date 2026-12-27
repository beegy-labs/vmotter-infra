<script>
  import { formatMebibytes, formatNullableNumber as number } from '../../shared/format/format-metrics.js';
  let { summary, t } = $props();
  const title = $derived(t('vCPU allocation by purpose'));
</script>

<section class="allocation-panel" aria-label={title}>
  <header>
    <h2>{title}</h2>
    <strong>{number(summary.assigned)} vCPU</strong>
  </header>
  <p>{t('Allocation is different from actual CPU utilization.')}</p>
  {#if !summary.groups}
    <p class="warn">{t('A complete breakdown is unavailable for this snapshot.')}</p>
  {:else if !summary.groups.length}
    <p>{t('No vCPUs allocated.')}</p>
  {:else}
    <div class="composition" aria-hidden="true">
      {#each summary.groups as group (group.key)}
        <span style:background={group.color} style:flex-grow={group.vcpus}></span>
      {/each}
    </div>
    <table aria-label={title}>
      <thead><tr>
        <th scope="col">{t('Purpose')}</th><th scope="col">VM</th>
        <th scope="col">vCPU</th><th scope="col">{t('Memory')}</th>
      </tr></thead>
      <tbody>
        {#each summary.groups as group (group.key)}
          <tr>
            <th scope="row"><span class="key" aria-hidden="true" style:background={group.color}></span>{t(group.label)}</th>
            <td>{number(group.count)}</td><td>{number(group.vcpus)}</td><td>{formatMebibytes(group.memory)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if summary.unclassified}
      <p class="warn">{t('Unclassified')} {number(summary.unclassified)} vCPU · {t('No matching management record')}</p>
    {/if}
    {#if summary.inactive}
      <p>{t('Included for stopped VMs')} · {number(summary.inactive)} vCPU</p>
    {/if}
  {/if}
</section>

<style>
  .allocation-panel {
    display: grid; gap: 14px; min-width: 0; margin-block: 16px;
    background: #fff; border: 1px solid #dfe4e9; border-radius: 10px;
    padding: 24px; color: #202730; font-variant-numeric: tabular-nums;
    container-type: inline-size;
  }
  header { display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap; }
  h2 { font-size: 18px; font-weight: 600; line-height: 25px; margin: 0; }
  strong { color: #126353; font-size: 16px; font-weight: 600; white-space: nowrap; }
  p { margin: 0; color: #586573; font-size: 13px; line-height: 20px; }
  .warn { color: #94560f; }
  .composition { display: flex; overflow: hidden; border-radius: 5px; height: 10px; }
  table { width: 100%; border-collapse: collapse; min-width: 0; table-layout: fixed; }
  th, td { text-align: right; color: inherit; padding: 7px 0; background: none;
    font-size: 14px; line-height: 21px; font-weight: 600; border: none; white-space: normal; }
  .allocation-panel tbody th[scope="row"] { border-bottom: 0; }
  th:first-child { text-align: left; font-weight: 500; overflow-wrap: anywhere; }
  thead th { padding-top: 0; color: #586573; font-weight: 500; text-transform: none; letter-spacing: normal; }
  tbody tr:last-child > * { padding-bottom: 0; }
  th:nth-child(2) { width: 13%; }
  th:nth-child(3) { width: 15%; }
  th:nth-child(4) { width: 18%; }
  .key { display: inline-block; width: 9px; height: 9px; border-radius: 2px; margin-inline-end: 8px; }
  @container (max-width: 540px) {
    h2 { font-size: 17px; }
    th, td { font-size: 13px; line-height: 20px; }
    th:nth-child(3) { width: 18%; }
    th:nth-child(4) { width: 26%; }
  }
  @media (max-width: 720px) { .allocation-panel { padding: 16px; } }
</style>
