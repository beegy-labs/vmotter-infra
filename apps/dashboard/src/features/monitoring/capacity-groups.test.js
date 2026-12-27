import test from 'node:test';
import assert from 'node:assert/strict';
import { capacitySummary } from './capacity-groups.js';

function host(cpu, groups, state = 'current') {
  return { observation: { state, capacity: { allocated_vcpus: cpu } }, capacity_groups: groups };
}
function group(category, vcpus, count = 1) {
  return { category, count, vcpus, memory_mib: vcpus * 2048 };
}

test('reconciles allocations across hosts and counts the control plane separately', () => {
  const one = host(20, [group('control', 2), group('managed', 12, 2), group('shared', 6)]);
  const two = host(16, [group('instance', 2), group('managed', 6), group('monitoring', 2), group('shared', 6)]);
  const summary = capacitySummary([one, two, host(4, [], 'stale'), host(4, [], 'failed')]);
  assert.equal(summary.assigned, 36);
  assert.deepEqual(summary.groups.map(g => [g.key, g.vcpus]), [
    ['managed', 18], ['control', 2], ['shared', 12], ['monitoring', 2], ['instance', 2],
  ]);
  assert.equal(summary.groups[0].memory, 36864);
  assert.equal(summary.groups[0].count, 3);
});

test('shows unmapped and stopped domains without counting a stopped VM twice', () => {
  const s = capacitySummary([host(2, [{ ...group('unclassified', 2), inactive_vcpus: 2 }])]);
  assert.equal(s.inactive, 2);
  assert.equal(s.assigned, 2);
  assert.equal(s.groups[0].key, 'unclassified');
});

test('missing, unsupported or conflicting data cannot create a false zero', () => {
  assert.equal(capacitySummary([]).assigned, null);
  assert.deepEqual(capacitySummary([host(0, [])]).groups, []);
  for (const rows of [null, [], [null], [group('other', 2)], [group('shared', 3)], [group('instance', -1)]]) {
    const result = capacitySummary([host(2, rows), host(6, [group('managed', 6)])]);
    assert.equal(result.assigned, 8);
    assert.equal(result.groups, null);
  }
});

test('fleet totals and counts use the same current host samples', () => {
  const a = host(6, [group('managed', 6)]);
  Object.assign(a.observation.capacity, { allocatable_vcpus: 22, available_vcpus: 16, available_memory_mib: 8192 });
  const summary = capacitySummary([a, host(10, [], 'stale'), {}]);
  assert.equal(summary.reporting, 1);
  assert.equal(summary.budget, 22);
  assert.equal(summary.available, 16);
  assert.equal(summary.availableMemory, 8192);
  assert.equal(summary.vmCount, 1);
  assert.equal(summary.unclassified, 0);
});

test('a mismatched host or duplicate category cannot leak partial totals', () => {
  const stopped = { ...group('instance', 2), inactive_vcpus: 2 };
  for (const hosts of [
    [host(4, [stopped]), host(2, [group('managed', 4)])],
    [host(4, [stopped, stopped])],
    [host(2, [stopped]), host(4, null)],
  ]) {
    const summary = capacitySummary(hosts);
    for (const key of ['groups', 'inactive', 'vmCount', 'unclassified']) assert.equal(summary[key], null);
  }
});
