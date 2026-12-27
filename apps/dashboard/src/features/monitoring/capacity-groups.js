import { sumMeasurements } from '../../shared/format/format-metrics.js';

const categories = [
  ['managed', 'Managed VKS workers', '#126353'],
  ['control', 'VKS control plane', '#44988a'],
  ['shared', 'Legacy shared workers', '#4b72ac'],
  ['monitoring', 'Monitoring', '#8464a0'],
  ['instance', 'Regular VMs', '#657487'],
  ['unclassified', 'Unclassified', '#b97521'],
];

const valid = value => Number.isSafeInteger(value) && value >= 0;

export function currentCapacity(observation) {
  return observation?.state === 'current' ? observation.capacity ?? null : null;
}

function breakdown(samples) {
  const totals = new Map(categories.map(([key, label, color]) =>
    [key, { key, label, color, count: 0, vcpus: 0, memory: 0 }]));
  let inactive = 0;
  let vmCount = 0;
  for (const { capacity, rows } of samples) {
    // Reject partial snapshots per host. Opposite discrepancies can cancel in a fleet total.
    if (!Array.isArray(rows)) return null;
    const seen = new Set();
    let accounted = 0;
    for (const row of rows) {
      const group = totals.get(row?.category);
      const stopped = row?.inactive_vcpus ?? 0;
      if (!group || seen.has(group.key) || ![row.count, row.vcpus, row.memory_mib, stopped].every(valid)
          || stopped > row.vcpus || row.count === 0 || row.vcpus < row.count) return null;
      seen.add(group.key);
      group.count += row.count;
      group.vcpus += row.vcpus;
      group.memory += row.memory_mib;
      accounted += row.vcpus;
      inactive += stopped;
      vmCount += row.count;
    }
    if (accounted !== capacity.allocated_vcpus) return null;
  }
  const groups = [...totals.values()].filter(group => group.count);
  return { groups, inactive, vmCount, unclassified: totals.get('unclassified').vcpus };
}

export function capacitySummary(servers = []) {
  const samples = [];
  for (const server of servers) {
    const capacity = currentCapacity(server.observation);
    if (capacity) samples.push({ capacity, rows: server.capacity_groups });
  }
  const capacities = samples.map(sample => sample.capacity);
  const total = field => sumMeasurements(capacities, field);
  const assigned = total('allocated_vcpus');
  const details = valid(assigned) ? breakdown(samples) : null;
  return {
    reporting: samples.length,
    assigned,
    budget: total('allocatable_vcpus'),
    available: total('available_vcpus'),
    availableMemory: total('available_memory_mib'),
    ...(details ?? { groups: null, inactive: null, vmCount: null, unclassified: null }),
  };
}
