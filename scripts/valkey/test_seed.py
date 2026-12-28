import json
import shutil
import ssl
import subprocess
import tempfile
import unittest
import uuid
from pathlib import Path

from bootstrap import client
from bundle import prepare
from seed import RUNTIME, offline_files, render
from test_runtime import addresses, plan, ports, wait_for


class FirstBoot(unittest.TestCase):
    def test_offline_runtime_integrity(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            with self.assertRaisesRegex(ValueError, "missing runtime"):
                list(offline_files(directory))
            path = directory / next(iter(RUNTIME))
            path.write_bytes(b"wrong binary")
            with self.assertRaisesRegex(ValueError, "unexpected runtime"):
                list(offline_files(directory))
            path.unlink()
            path.symlink_to(__file__)
            with self.assertRaisesRegex(ValueError, "missing runtime"):
                list(offline_files(directory))

    @unittest.skipUnless(shutil.which("valkey-server"), "Valkey server required")
    def test_private_single(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bundle = root / "vault"
            spec = dict(plan("standalone", "private", 1, 0), state="provisioning")
            layout = prepare(spec, addresses(1), bundle)
            with self.assertRaises(FileExistsError):
                prepare(spec, addresses(1), bundle)
            with self.assertRaises(ValueError):
                render(bundle, str(uuid.uuid4()), 1)
            data = render(bundle, spec["id"], 1)
            app = bundle / "app"
            password = (app / "password").read_text().strip()
            for secret in [
                password,
                "bootstrap",
                "masterauth",
                (app / "client.key").read_text().splitlines()[1],
                (bundle / "issuer/ca.key").read_text().splitlines()[1],
            ]:
                self.assertNotIn(secret, data)
            guest = root / "guest"
            guest.mkdir()
            port = ports(1)[0]
            node = layout["nodes"][0]
            for entry in json.loads(data.split("\n", 1)[1])["write_files"]:
                if entry["path"].endswith(".service"):
                    continue
                self.assertEqual(entry["permissions"], "0640")
                body = entry["content"]
                if entry["path"].endswith("valkey.conf"):
                    body = (
                        body.replace(node["address"], "127.0.0.1")
                        .replace(" 6379\n", f" {port}\n")
                        .replace("/etc/valkey", str(guest))
                        .replace("/var/lib/valkey", str(guest))
                    )
                (guest / Path(entry["path"]).name).write_text(body)
            ctx = ssl.create_default_context(cafile=str(app / "ca.crt"))
            ctx.load_cert_chain(app / "client.crt", app / "client.key")
            command = client(ctx, "app", password)
            node.update(address="127.0.0.1", port=port)

            def ready():
                try:
                    return command(node, "PING") == "PONG"
                except ConnectionRefusedError:
                    return False

            for attempt in range(2):
                with subprocess.Popen(
                    ["valkey-server", "valkey.conf"],
                    cwd=guest,
                    stdout=subprocess.DEVNULL,
                ) as proc:
                    try:
                        wait_for(ready)
                        if not attempt:
                            self.assertEqual(
                                command(node, "SET", "order", "paid"), "OK"
                            )
                        self.assertEqual(command(node, "GET", "order"), "paid")
                        with self.assertRaises(RuntimeError):
                            command(node, "FLUSHALL")
                    finally:
                        proc.terminate()
                        proc.wait(timeout=10)
