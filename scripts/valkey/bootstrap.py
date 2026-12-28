"""First boot of isolated, empty Valkey VMs. Never reset or repair a live cluster."""

import argparse
import getpass
import json
import socket
import ssl
import time
from pathlib import Path

from runtime import compile_plan, require


def request(conn, *args):
    # Bootstrap uses only simple, integer and bulk replies (RESP2).
    values = [str(arg).encode() for arg in args]
    payload = f"*{len(values)}\r\n".encode()
    for value in values:
        payload += f"${len(value)}\r\n".encode() + value + b"\r\n"
    conn.sendall(payload)
    with conn.makefile("rb") as stream:
        header = stream.readline(2048)
        require(header.endswith(b"\r\n"), "invalid Valkey reply")
        if header[:1] in (b"+", b":"):
            return header[1:-2].decode()
        if header[:1] == b"$":
            size = int(header[1:-2])
            require(0 <= size <= 1024 * 1024, "unexpected bootstrap reply size")
            data = stream.read(size + 2)
            require(len(data) == size + 2 and data.endswith(b"\r\n"), "short reply")
            return data[:-2].decode()
        raise RuntimeError(f"Valkey rejected {args[0]}")


def client(ctx, name, password):
    def command(node, *args):
        target = node["address"], node.get("port", 6379)
        with (
            socket.create_connection(target, timeout=4) as sock,
            ctx.wrap_socket(sock, server_hostname=node["host"]) as conn,
        ):
            require(
                request(conn, "AUTH", name, password) == "OK",
                "authentication failed",
            )
            return request(conn, *args)

    return command


def wait_until(predicate):
    deadline = time.monotonic() + 45
    while not predicate():
        if time.monotonic() > deadline:
            raise TimeoutError(
                "cluster did not converge, inspect membership before recovery"
            )
        time.sleep(0.25)


def initialize(layout, command):
    nodes = layout["nodes"]
    if len(nodes) == 1:
        require(command(nodes[0], "PING") == "PONG", "standalone node not ready")
        return

    def info(node):
        return dict(
            line.split(":", 1)
            for line in command(node, "CLUSTER", "INFO").splitlines()
            if ":" in line
        )

    ids = []
    for node in nodes:
        status = info(node)
        require(
            status.get("cluster_known_nodes") == "1"
            and status.get("cluster_slots_assigned") == "0"
            and command(node, "DBSIZE") == "0",
            "refusing to initialize an existing or partial cluster",
        )
        ids.append(command(node, "CLUSTER", "MYID"))
    require(len(set(ids)) == len(nodes), "duplicate node identity")

    for peer in nodes[1:]:
        require(
            command(
                nodes[0],
                "CLUSTER",
                "MEET",
                peer["address"],
                peer.get("port", 6379),
                peer.get("bus", 16379),
            )
            == "OK",
            "peer join rejected",
        )
    wait_until(
        lambda: all(
            info(n).get("cluster_known_nodes") == str(len(nodes)) for n in nodes
        )
    )
    for node in nodes:
        observed = {
            line.split()[0] for line in command(node, "CLUSTER", "NODES").splitlines()
        }
        require(observed == set(ids), "unexpected member before slot assignment")
    for node in nodes:
        if "slots" in node:
            require(
                command(node, "CLUSTER", "ADDSLOTSRANGE", *node["slots"]) == "OK",
                "slot allocation failed",
            )
    wait_until(lambda: all(info(n).get("cluster_state") == "ok" for n in nodes))
    replicas = [n for n in nodes if n["replica"]]
    for node in replicas:
        require(
            command(node, "CLUSTER", "REPLICATE", ids[node["shard"]]) == "OK",
            "replication failed",
        )
    wait_until(
        lambda: all(
            "master_link_status:up" in command(n, "INFO", "replication").splitlines()
            for n in replicas
        )
    )
    require(
        all(info(n).get("cluster_slots_ok") == "16384" for n in nodes),
        "incomplete cluster",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("plan", type=Path)
    parser.add_argument("assignments", type=Path)
    parser.add_argument("--ca", required=True)
    parser.add_argument("--cert", required=True)
    parser.add_argument("--key", required=True)
    parser.add_argument("--confirm-service-id", required=True)
    args = parser.parse_args()
    plan = json.loads(args.plan.read_text())
    require(
        plan["id"] == args.confirm_service_id and plan["state"] == "provisioning",
        "not selected for bootstrap",
    )
    layout = compile_plan(plan, json.loads(args.assignments.read_text()))
    ctx = ssl.create_default_context(cafile=args.ca)
    ctx.load_cert_chain(args.cert, args.key)
    initialize(
        layout, client(ctx, "bootstrap", getpass.getpass("Bootstrap password: "))
    )
    print("Valkey bootstrap verified", plan["id"])
