import test from 'node:test';
import assert from 'node:assert/strict';
import { countInstanceStates, filterInstances, instanceState, isProvisioning, launchProgress } from './instance-state.js';

test('a successful install waits for the address, Edge and DNS', () => {
  const vm = { status: 'succeeded', can_edit_dns: true, ssh_tls_state: 'waiting_for_address' };
  assert.equal(launchProgress(vm), 'Waiting for DHCP');
  vm.private_ip = '192.0.2.1';
  for (const state of ['unconfirmed', 'waiting_for_application']) {
    vm.ssh_tls_state = state;
    assert.equal(launchProgress(vm), 'Waiting for Edge application');
    assert.equal(instanceState(vm), 'Provisioning');
  }
  vm.ssh_tls_state = 'applied';
  assert.equal(launchProgress(vm), 'Waiting for public DNS');
  for (const dns of ['public_dns_linked', 'public_dns_wildcard']) {
    const ready = { ...vm, [dns]: true };
    assert.equal(launchProgress(ready), null);
    assert.equal(instanceState(ready), 'Ready');
  }
});

test('private instances do not wait for public access and terminal errors stop progress', () => {
  const vm = { status: 'succeeded' };
  assert.equal(instanceState(vm), 'Ready');
  for (const ssh_tls_state of ['failed', 'not_configured']) {
    const error = { ...vm, ssh_tls_state };
    assert.equal(launchProgress(error), null);
    assert.notEqual(instanceState(error), 'Ready');
  }
  assert.equal(instanceState({ ...vm, deletion_state: 'pending', ssh_tls_state: 'unconfirmed' }), 'Deleting');
  assert.equal(instanceState({ status: 'failed' }), 'Failed');
});

test('summary and pending badges agree while filtering by the displayed status', () => {
  const rows = [
    { status: 'queued', name: 'First' },
    { status: 'running', name: 'Second' },
    { status: 'succeeded', name: 'Third', ssh_tls_state: 'waiting_for_address' },
    { status: 'succeeded', name: 'Fourth' },
    { status: 'succeeded', name: 'Fifth', deletion_state: 'pending' },
  ];
  const counts = countInstanceStates(rows);
  assert.deepEqual([...counts], [['Queued', 1], ['Provisioning', 2], ['Ready', 1], ['Deleting', 1]]);
  assert.deepEqual(rows.filter(row => isProvisioning(instanceState(row))), rows.slice(0, 3));
  assert.deepEqual(filterInstances(rows, ' THI ', 'Provisioning', row => [row.name]), [rows[2]]);
  assert.deepEqual(filterInstances(rows, 'Fourth', 'Deleting', row => [row.name]), []);
});
