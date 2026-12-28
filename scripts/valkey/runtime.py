"""Compile a DBaaS plan and trusted VM assignments. Never accepts raw config directives."""

import argparse
import ipaddress
import json
import re
import uuid
from pathlib import Path


def require(ok, message):
    if not ok:
        raise ValueError(message)


def compile_plan(plan, addresses):
    cluster = plan["mode"] == "cluster"
    shards, replicas = plan["shards"], plan["replicas"]
    require(
        type(shards) is int
        and type(replicas) is int
        and (
            3 <= shards <= 16 and 1 <= replicas <= 2
            if cluster
            else plan["mode"] == "standalone" and (shards, replicas) == (1, 0)
        ),
        "invalid topology",
    )
    require(
        plan["memory_gib"] in (1, 2, 4) and type(plan["memory_gib"]) is int,
        "invalid memory",
    )
    require(len(addresses) == shards * (1 + replicas), "one VM per member required")
    ips = [ipaddress.IPv4Address(ip) for ip in addresses]
    require(
        len(set(ips)) == len(ips)
        and all(
            any(
                ip in ipaddress.ip_network(cidr)
                for cidr in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")
            )
            for ip in ips
        ),
        "distinct private VM addresses required",
    )
    base = "vk-" + uuid.UUID(plan["id"]).hex
    label, zone = plan["endpoint"].split(".", 1)
    require(
        label == base
        and len(zone) <= 209
        and all(
            re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", part)
            for part in zone.split(".")
        ),
        "invalid DNS name",
    )
    private = plan["access"] == "private"
    require(
        (private or plan["access"] == "public")
        and len(zone.split(".")) >= 3
        and zone.split(".")[1] == plan["access"],
        "access and DNS zone disagree",
    )
    members = []
    dns = {}
    for i, ip in enumerate(ips):
        shard, replica = i % shards, i // shards
        host = f"{base}-n{i + 1}.{zone}" if cluster else plan["endpoint"]
        node = {
            "index": i,
            "host": host,
            "address": str(ip),
            "shard": shard,
            "replica": replica,
            "certificate_names": sorted({host, plan["endpoint"]}),
        }
        if not replica and cluster:
            node["slots"] = [16384 * shard // shards, 16384 * (shard + 1) // shards - 1]
        members.append(node)
        dns[host] = [str(ip)]
    dns[plan["endpoint"]] = [str(ip) for ip in ips[:shards]]
    return {
        "endpoint": plan["endpoint"],
        "port": 6379,
        "nodes": members,
        "memory_gib": plan["memory_gib"],
        "private_dns": dns if private else {},
        "edge_targets": {} if private else dns,
        "peer_ports": [6379, 16379] if cluster else [],
    }


def config(layout, index):
    """Secret include supplies masteruser and masterauth for replication, never in the plan."""
    member = layout["nodes"][index]
    lines = [
        f"bind {member['address']}",
        "protected-mode yes",
        "port 0",
        "tls-port 6379",
        "tls-cert-file /etc/valkey/server.crt",
        "tls-key-file /etc/valkey/server.key",
        "tls-ca-cert-file /etc/valkey/ca.crt",
        "tls-auth-clients yes",
        "aclfile /etc/valkey/users.acl",
        "dir /var/lib/valkey",
        "appendonly yes",
        "appendfsync everysec",
        "maxmemory-policy noeviction",
        f"maxmemory {layout['memory_gib'] * 1024}mb",
    ]
    if layout["peer_ports"]:
        lines += [
            "cluster-enabled yes",
            "cluster-config-file nodes.conf",
            "cluster-port 16379",
            "cluster-announce-bus-port 16379",
            "cluster-announce-tls-port 6379",
            "tls-cluster yes",
            "tls-replication yes",
            f"cluster-announce-ip {member['address']}",
            f"cluster-announce-hostname {member['host']}",
            "cluster-preferred-endpoint-type hostname",
            "include /etc/valkey/replication.conf",
        ]
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("plan", type=Path)
    parser.add_argument(
        "assignments",
        type=Path,
        help="ordered JSON array of reserved private IPv4 addresses",
    )
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    layout = compile_plan(
        json.loads(args.plan.read_text()), json.loads(args.assignments.read_text())
    )
    args.output.mkdir(mode=0o700)
    (args.output / "layout.json").write_text(json.dumps(layout, indent=2) + "\n")
    for node in layout["nodes"]:
        (args.output / f"node-{node['index'] + 1}.conf").write_text(
            config(layout, node["index"])
        )
