import contextlib
import json
import os
import shutil
import socket
import ssl
import subprocess as sp
import tempfile
import time
import unittest
import uuid
from pathlib import Path

from bootstrap import client, initialize
from bundle import prepare
from runtime import compile_plan, config


def plan(mode="cluster", access="private", shards=3, replicas=1):
    uid = uuid.uuid4()
    return {
        "id": str(uid),
        "endpoint": f"vk-{uid.hex}.seoul.{access}.example.test",
        "access": access,
        "mode": mode,
        "shards": shards,
        "replicas": replicas,
        "memory_gib": 1,
    }


def addresses(n):
    return [f"10.22.0.{i + 2}" for i in range(n)]


class Layout(unittest.TestCase):
    def test_cluster(self):
        for shards in range(3, 17):
            layout = compile_plan(plan(shards=shards), addresses(shards * 2))
            self.assertEqual(layout["edge_targets"], {})
            self.assertEqual(len(layout["private_dns"]), 1 + shards * 2)
            self.assertEqual(
                [
                    s
                    for node in layout["nodes"]
                    if "slots" in node
                    for s in range(node["slots"][0], node["slots"][1] + 1)
                ],
                list(range(16384)),
            )
            self.assertNotIn(".public.", json.dumps(layout))
            self.assertNotIn(
                "cluster-enabled",
                config(
                    compile_plan(plan("standalone", "private", 1, 0), addresses(1)), 0
                ),
            )

    def test_boundaries(self):
        for values in [
            addresses(5),
            addresses(5) + ["1.1.1.1"],
            addresses(5) + addresses(1),
        ]:
            with self.assertRaises(ValueError):
                compile_plan(plan(), values)
        p = plan(access="public")
        self.assertEqual(len(compile_plan(p, addresses(6))["edge_targets"]), 7)
        p["access"] = "private"
        with self.assertRaises(ValueError):
            compile_plan(p, addresses(6))


def wait_for(check):
    deadline = time.monotonic() + 25
    while not check():
        if time.monotonic() > deadline:
            raise AssertionError("Valkey convergence timed out")
        time.sleep(0.15)


def ports(count):
    with contextlib.ExitStack() as stack:
        sockets = [stack.enter_context(socket.socket()) for _ in range(count)]
        for sock in sockets:
            sock.bind(("127.0.0.1", 0))
        return [s.getsockname()[1] for s in sockets]


def certificate(root, names):
    def openssl(*args):
        sp.run(["openssl", *args], cwd=root, check=True, capture_output=True)

    openssl(
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-days",
        "1",
        "-subj",
        "/CN=test CA",
        "-keyout",
        "ca.key",
        "-out",
        "ca.crt",
        "-addext",
        "basicConstraints=critical,CA:TRUE",
        "-addext",
        "keyUsage=critical,keyCertSign,cRLSign",
        "-addext",
        "subjectKeyIdentifier=hash",
    )
    openssl(
        "req",
        "-new",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-subj",
        "/CN=test",
        "-keyout",
        "server.key",
        "-out",
        "req",
    )
    (root / "ext").write_text(
        "authorityKeyIdentifier=keyid:always\nsubjectKeyIdentifier=hash\nsubjectAltName="
        + ",".join("DNS:" + s for s in names)
        + "\n"
    )
    openssl(
        "x509",
        "-req",
        "-in",
        "req",
        "-CA",
        "ca.crt",
        "-CAkey",
        "ca.key",
        "-CAcreateserial",
        "-days",
        "1",
        "-out",
        "server.crt",
        "-extfile",
        "ext",
    )


@unittest.skipUnless(
    shutil.which("valkey-server") and shutil.which("valkey-cli"),
    "Valkey tools required",
)
class Live(unittest.TestCase):
    def test_private_cluster(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.ExitStack() as stack:
            root = Path(tmp)
            base = root / "material"
            layout = prepare(dict(plan(), state="provisioning"), addresses(6), base)
            app = base / "app"
            admin = base / "bootstrap"
            password = (app / "password").read_text().strip()
            bootstrap_password = (admin / "password").read_text().strip()
            self.assertNotEqual(password, bootstrap_password)
            self.assertNotIn("bootstrap", (base / "node-1/final.acl").read_text())
            self.assertNotIn(password, (base / "node-1/users.acl").read_text())
            numbers = ports(12)
            servers = []

            def stop(proc):
                if proc.poll() is None:
                    proc.terminate()
                    try:
                        proc.wait(3)
                    except sp.TimeoutExpired:
                        proc.kill()
                        proc.wait()

            for i, node in enumerate(layout["nodes"]):
                folder = root / str(i)
                folder.mkdir()
                # Map six distinct VM addresses to loopback ports for this test only.
                data = (
                    (base / f"node-{i + 1}/valkey.conf")
                    .read_text()
                    .replace(node["address"], "127.0.0.1")
                    .replace("/etc/valkey", str(base / f"node-{i + 1}"))
                    .replace("/var/lib/valkey", str(folder))
                )
                data = data.replace(" 16379\n", f" {numbers[i + 6]}\n").replace(
                    " 6379\n", f" {numbers[i]}\n"
                )
                (folder / "valkey.conf").write_text(
                    data + "cluster-node-timeout 1500\n"
                )
                log = stack.enter_context((folder / "log").open("w"))
                proc = sp.Popen(
                    ["valkey-server", "valkey.conf"], cwd=folder, stdout=log, stderr=log
                )
                servers.append(proc)
                stack.callback(stop, proc)

            def cmd(i, *args):
                if servers[i].poll() is not None:
                    raise AssertionError((root / str(i) / "log").read_text()[-1000:])
                result = sp.run(
                    [
                        "valkey-cli",
                        "--tls",
                        "--cert",
                        "client.crt",
                        "--key",
                        "client.key",
                        "--cacert",
                        "ca.crt",
                        "--sni",
                        layout["nodes"][i]["host"],
                        "--user",
                        "app",
                        "--raw",
                        "-h",
                        "127.0.0.1",
                        "-p",
                        str(numbers[i]),
                        *map(str, args),
                    ],
                    cwd=app,
                    env=dict(os.environ, VALKEYCLI_AUTH=password),
                    check=False,
                    capture_output=True,
                    text=True,
                    timeout=4,
                )
                return result.stdout.strip()

            wait_for(lambda: all(cmd(i, "PING") == "PONG" for i in range(6)))
            ctx = ssl.create_default_context(cafile=str(admin / "ca.crt"))
            ctx.load_cert_chain(admin / "client.crt", admin / "client.key")
            for index, node in enumerate(layout["nodes"]):
                node.update(
                    address="127.0.0.1", port=numbers[index], bus=numbers[index + 6]
                )
            command = client(ctx, "bootstrap", bootstrap_password)
            initialize(layout, command)
            with self.assertRaisesRegex(ValueError, "existing"):
                initialize(layout, command)
            with self.assertRaises(ssl.SSLCertVerificationError):
                command(
                    dict(layout["nodes"][0], host="other.private.example.test"), "PING"
                )
            for index, name in enumerate(
                [n["host"] for n in layout["nodes"]] + [layout["endpoint"]]
            ):
                with (
                    socket.create_connection(
                        ("127.0.0.1", numbers[index % 6]), timeout=3
                    ) as sock,
                    ctx.wrap_socket(sock, server_hostname=name) as tls,
                ):
                    self.assertEqual(tls.server_hostname, name)
            key = next(
                str(i)
                for i in range(100)
                if int(cmd(0, "cluster", "keyslot", i)) < 5461
            )
            self.assertIn("NOPERM", cmd(0, "CONFIG", "GET", "dir"))
            self.assertIn("NOPERM", cmd(0, "CLUSTER", "RESET"))
            redirect = cmd(1, "GET", key)
            self.assertIn("MOVED ", redirect)
            self.assertIn(layout["nodes"][0]["host"] + ":" + str(numbers[0]), redirect)
            self.assertEqual(cmd(0, "SET", key, "persist"), "OK")

            def replicated():
                with (
                    socket.create_connection(
                        ("127.0.0.1", numbers[3]), timeout=3
                    ) as sock,
                    ctx.wrap_socket(
                        sock, server_hostname=layout["nodes"][3]["host"]
                    ) as conn,
                ):
                    from bootstrap import request

                    request(conn, "AUTH", "app", password)
                    request(conn, "READONLY")
                    return request(conn, "EXISTS", key) == "1"

            wait_for(replicated)
            servers[0].kill()
            servers[0].wait()
            wait_for(lambda: cmd(3, "GET", key) == "persist")
            self.assertIn(layout["nodes"][3]["host"], cmd(1, "cluster", "shards"))


if __name__ == "__main__":
    unittest.main()
