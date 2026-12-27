export const READY_STATE = 'Ready';
const statuses = { queued: 'Queued', running: 'Provisioning', succeeded: READY_STATE, failed: 'Failed' };

export function launchProgress(job) {
  if (!job || job.status !== 'succeeded') return 'Waiting for the VM to be created.';
  if ((job.can_edit_dns && !job.private_ip) || job.ssh_tls_state === 'waiting_for_address') return 'Waiting for DHCP';
  if (['waiting_for_application', 'unconfirmed'].includes(job.ssh_tls_state)) return 'Waiting for Edge application';
  if (job.ssh_tls_state === 'applied' && !job.public_dns_linked && !job.public_dns_wildcard) return 'Waiting for public DNS';
  return null;
}

export function instanceState(job) {
  if (job.deletion_state === 'deleted') return 'Deleted';
  if (job.deletion_state === 'failed') return 'Deletion failed';
  if (job.deletion_state) return 'Deleting';
  if (job.status === 'succeeded') {
    if (launchProgress(job)) return statuses.running;
    if (job.ssh_tls_state === 'failed') return 'Policy application failed';
    if (job.ssh_tls_state === 'not_configured') return 'Public SSH listener is not configured on the Edge.';
  }
  return statuses[job.status] ?? job.status;
}

export function isProvisioning(state) {
  return state === statuses.queued || state === statuses.running;
}

export function countInstanceStates(rows) {
  const counts = new Map();
  for (const row of rows) {
    const state = instanceState(row);
    counts.set(state, (counts.get(state) ?? 0) + 1);
  }
  return counts;
}

export function filterInstances(rows, search, status, fields) {
  const query = search.trim().toLowerCase();
  return rows.filter(row =>
    (!status || instanceState(row) === status) &&
    fields(row).some(value => value?.toLowerCase().includes(query))
  );
}
