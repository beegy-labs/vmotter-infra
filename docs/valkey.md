# Managed Valkey development guide

The console accepts service requests under **Manage → Valkey**. A service belongs to an account and a managed subnet. It has no Kubernetes resource owner. A VM or a VKS workload with private routing, DNS and policy access to that subnet can act as a client.

This is a development milestone. A request records desired state. The VM provisioner, operating credentials, verified public DNS and ongoing reconciliation are not connected yet. Do not enable production access based on a request.

## Request and placement

POST /api/valkeys accepts JSON like the following. Supply a fresh request UUID for each new service and reuse it for retries. Choose a subnet with valkey_eligible from GET /api/instance-subnets.

```json
{
  "name": "orders-cache",
  "request_id": "5b673e5b-bfd2-45af-8b07-120e53298a50",
  "subnet_id": "765d5e76-a919-47f5-9575-0102539071a6",
  "access": "private",
  "mode": "cluster",
  "memory_gib": 2,
  "shards": 3,
  "replicas": 1
}
```

GET /api/valkeys is scoped to the signed-in account. The service endpoint is hidden until ready. Private is the default. Standalone uses one shard and zero replicas. Cluster accepts 3–16 shards and 1–2 replicas per shard. These are local implementation limits. Memory is the Valkey data limit per member. Budget additional VM memory for the process, replication, persistence and copy-on-write.

Public requests must include allowed_cidr, a canonical IPv4 network with prefix 1–32. This records the intended allowlist. An Edge operator must enforce it before publishing the route. PATCH /api/valkeys accepts an id and an action. Use cancel to withdraw a pending unassigned request. For public services use domain with hostname to obtain a CNAME target and a TXT challenge, then verify to check DNS using the controller resolver. The controller needs /usr/bin/dig. Allow ten seconds between checks. A verified domain still needs an operator to recheck DNS, provision TLS and test routing before setting active.

## Operator handoff

1. An operator or future reconciler must reserve one dedicated internal VM per member in the selected subnet. Each replica should run on a different physical host from its primary. Keep VMs isolated from ordinary guest administration. Never accept a network target supplied by a tenant.
2. Bind job, VM and port UUIDs in vmotter.valkey_members with primary ordinals first, followed by each replica group in shard order. Set provisioning only after validating ownership. The vmotter.valkey_bootstrap_plans view supplies plan and assignments JSON columns only for complete sets of live, matching VM, NIC and lease evidence. Keep exports private and recheck identity immediately before applying.
3. Run `python3 scripts/valkey/runtime.py plan.json assignments.json new-output-directory` to compile the layout and VM configurations offline. Assignments are an ordered JSON array of private IPv4 strings from the view. Raw compiler input is not proof of authorization.
4. Stage per-node certificate and key, service CA, ACL file and replication include using the platform secret provider. Required paths appear in the generated configurations. Use individual node certificates covering node and seed DNS names, separate client credentials, no default user, and distinct bootstrap, replication and application privileges. Never copy test credentials or the test ACL into a service. Allow client TCP 6379 only from approved sources. Allow bus TCP 16379 only between cluster members. Deny direct public access to both VM ports.
5. The first-boot tool accepts plan.json and assignments.json followed by --ca, --cert, --key and --confirm-service-id. It requires a dedicated bootstrap account and prompts for its password. It verifies the server identity over TLS before authentication. On partial initialization, preserve all data, inspect membership and stop automatic retries. Remove bootstrap access once initialization is complete.
6. Before promotion verify each client path, ACL, failover and recovery. The Edge DNS feature emits records only for ready private services with fresh evidence in the same subnet. Use staged DNS probes before customer activation. Retire DNS and sessions before releasing addresses. Automated promotion, withdrawal and lifecycle management remain pending.

## Addressing

The configuration endpoint seeds cluster discovery. Each member has a stable hostname ending in the same zone, including replicas after failover. Clients must support hostname redirects, TLS and cluster discovery. Separate the cluster bus from client traffic. A public CNAME can alias the seed only. All advertised member names also need trusted certificates and routable endpoints. Private clients should resolve the private zone via the managed subnet resolver, including through CoreDNS when using VKS. No VKS ingress, public IP or NodePort is required. Check worker routes, egress policy and the VM firewall independently.

## Reproduce local verification

Use a disposable environment with OpenSSL, Valkey server and CLI with TLS, Python 3.11+ and Rust. Run from the workspace root.

```sh
cargo test -p vmotter-control -p vmotter-edge --lib
cargo build -p vmotter-edge --example valkey_sni
python3 -B -m unittest discover -s scripts/valkey -v
```

Check that both live tests ran. They skip if tools are missing. The example binds only loopback on an ephemeral port. Set VALKEY_TEST_PORT=6379 to exercise the standard port when free. The public test uses two standalone services, one alias and a shared TLS listener. The private test maps six nodes to separate loopback ports. It checks slot coverage, MOVED hostnames, replication and failover. Neither test configures production DNS or networks.

## Private first boot

Run these commands in a protected vault directory outside the source tree. The example assumes a trusted export of a private provisioning plan, a fresh output path and the independently approved service UUID in SERVICE_ID.

```sh
umask 077
python3 "$TOOLS/bundle.py" plan.json assignments.json material --confirm-service-id "$SERVICE_ID"
python3 "$TOOLS/seed.py" material 1 user-data --confirm-service-id "$SERVICE_ID"
```

TOOLS is the absolute path to scripts/valkey. Generate one NoCloud user-data file per ordinal. Pair it with the corresponding private port and instance identity. The clean base image must have a locked vmotter-valkey user and group, a verified TLS-enabled /usr/local/bin/valkey-server and no distribution service listening on port 6379. Restrict the seed, VM disks and cloud-init logs to service operators. Never include the issuer, app or bootstrap directories in a guest image.

The isolated issuer signs 90-day certificates. Rotate them ahead of expiry. Deliver only material/app to the authorized client via a secret manager. The single-node seed omits bootstrap privileges. Verify PING with the app client certificate and password. For clusters use the bootstrap client for the initial cluster handshake, then replace users.acl with each node's final.acl, restart members in a rolling sequence and verify bootstrap access is rejected. Keep the issuer key offline. The bundle generator refuses to reuse an output directory. A partial directory without a complete marker must never be deployed.

For a clean amd64 Ubuntu NoCloud guest without Valkey, pass `--runtime-directory /protected/path/to/runtime` to seed.py. Stage the five regular files listed in seed.RUNTIME from the pinned linux/amd64 manifest in that directory. The renderer checks SHA-256 before packaging. This mode creates a locked system account, embeds the server and its private musl libraries, and defers protected configuration until the account exists. Use an ISO transport capable of the full payload. Never send the user data to a public metadata service. Validate the guest and its service before enabling any DNS record.

## Optional shared public listener

A private single-node service can retain its private address and have an additional public route. An operator must validate the current VM, project and port against valkey_vm_targets and bind the explicit VM UUID in valkey_public_routes. The worker continuously renews Edge access for eligible routes. Use a DNS-only A record or matching regional wildcard pointing to the Edge WAN address. Keep 16379 private.

Render scripts/valkey/edge.py with an explicit Edge IPv4 bind address and an operator-controlled JSON array on stdin. Each entry supplies id, hostname, backend (private DNS name), address and allowed (IPv4 CIDRs). Keep the allowlist synchronized with the controller. NAT loopback may require a separate router address. Verify the source address before adding it. Use the dedicated service account and restrict the runtime socket directory to the nginx master and its workers. Install an Edge-specific client identity for upstream mTLS. Do not stage the issuer key or application password on Edge.

For an alias, verify CNAME and TXT ownership and install the matching certificate chain and private key before supplying alias_verified. Only mark a route verified after testing TLS SNI, client validation and authenticated operations. To withdraw it, remove the listener route and terminate old sessions, disable the controller route and verify expiry before reclaiming any IP. Public clients trust the public certificate chain and present the service client certificate and key. Use a system CA bundle for the public name. The private service CA is used for the private endpoint.
