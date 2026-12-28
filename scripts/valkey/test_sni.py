"""Exercise public routing against real isolated TLS-only Valkey processes."""

import contextlib
import json
import os
import secrets
import shutil
import socket
import ssl
import subprocess as sp
import tempfile
import unittest
from pathlib import Path

from bootstrap import request
from runtime import compile_plan, config
from test_runtime import addresses, certificate, plan, ports, wait_for

EDGE = Path(__file__).resolve().parents[2] / "target/debug/examples/valkey_sni"


def stop(proc):
    proc.terminate()
    try:
        proc.wait(3)
    except sp.TimeoutExpired:
        proc.kill()
        proc.wait()


@unittest.skipUnless(
    EDGE.exists() and shutil.which("valkey-server"),
    "build valkey_sni and install Valkey first",
)
class SharedListener(unittest.TestCase):
    def test_isolation(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.ExitStack() as stack:
            root = Path(tmp)
            alias = "cache.example.test"
            routes, hosts, passwords = [], [], []
            trust = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
            for index, port in enumerate(ports(2)):
                layout = compile_plan(plan("standalone", "public", 1, 0), addresses(1))
                host = layout["endpoint"]
                hosts.append(host)
                password = secrets.token_hex(20)
                passwords.append(password)
                folder = root / str(index)
                folder.mkdir()
                names = [host] if index else [host, alias]
                certificate(folder, names)
                trust.load_verify_locations(cafile=str(folder / "ca.crt"))
                for ext in ["crt", "key"]:
                    for role in ["client", "front"]:
                        shutil.copy(
                            folder / ("server." + ext), folder / (role + "." + ext)
                        )
                (folder / "users.acl").write_text(
                    f"user default off\nuser app on >{password} ~* +get +set +ping\n"
                )
                data = (
                    config(layout, 0)
                    .replace("10.22.0.2", "127.0.0.1")
                    .replace("/etc/valkey", str(folder))
                    .replace("/var/lib/valkey", str(folder))
                    .replace("tls-port 6379", f"tls-port {port}")
                )
                (folder / "valkey.conf").write_text(data)
                proc = sp.Popen(
                    ["valkey-server", "valkey.conf"], cwd=folder, stdout=sp.DEVNULL
                )
                stack.callback(stop, proc)

                def listening(proc=proc, port=port):
                    if proc.poll() is not None:
                        raise RuntimeError("Valkey exited")
                    try:
                        with socket.create_connection(("127.0.0.1", port), timeout=1):
                            return True
                    except ConnectionRefusedError:
                        return False

                wait_for(listening)
                for name in names:
                    routes.append(
                        [
                            name,
                            {
                                "port": port,
                                "backend_name": host,
                                "identity": str(folder),
                            },
                        ]
                    )
            (root / "routes.json").write_text(json.dumps(routes))
            listen = os.environ.get("VALKEY_TEST_PORT", "0")
            edge = sp.Popen(
                [EDGE, root / "routes.json", listen], stdout=sp.PIPE, text=True
            )
            stack.callback(edge.stdout.close)
            stack.callback(stop, edge)
            target = ("127.0.0.1", int(edge.stdout.readline()))

            if listen != "0":
                self.assertEqual(target[1], int(listen))

            def call(name, password, *args):
                with (
                    socket.create_connection(target, timeout=3) as sock,
                    trust.wrap_socket(sock, server_hostname=name) as tls,
                ):
                    request(tls, "AUTH", "app", password)
                    return request(tls, *args)

            for i in range(2):
                self.assertEqual(call(hosts[i], passwords[i], "SET", "same", i), "OK")
            self.assertEqual(call(alias, passwords[0], "GET", "same"), "0")
            self.assertEqual(call(hosts[1], passwords[1], "GET", "same"), "1")
            with self.assertRaises(RuntimeError):
                call(hosts[1], passwords[0], "PING")
            with self.assertRaises((ConnectionError, ssl.SSLError)):
                call("unknown.example.test", passwords[0], "PING")
            with socket.create_connection(target, timeout=3) as sock:
                sock.sendall(b"PING\r\n")
                sock.shutdown(socket.SHUT_WR)
                # rustls returns a fatal TLS alert before closing the connection.
                alert = sock.makefile("rb")
                with alert:
                    self.assertEqual(alert.read(6), bytes([21, 3, 3, 0, 2, 2]))
                    self.assertEqual(len(alert.read()), 1)
            with (
                socket.create_connection(target, timeout=3) as sock,
                self.assertRaises((ConnectionError, ssl.SSLError)),
            ):
                trust.wrap_socket(sock, server_hostname="127.0.0.1")


if __name__ == "__main__":
    unittest.main()
