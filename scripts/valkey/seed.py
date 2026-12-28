"""Render NoCloud user data for one new private VM. Never log the result."""

import argparse
import base64
import gzip
import hashlib
import json
import os
import uuid
from pathlib import Path

from runtime import require

UNIT = """[Unit]
Description=VMOtter managed Valkey
After=network-online.target
Wants=network-online.target
StartLimitIntervalSec=120
StartLimitBurst=6

[Service]
Type=simple
User=vmotter-valkey
Group=vmotter-valkey
StateDirectory=valkey
StateDirectoryMode=0700
WorkingDirectory=/var/lib/valkey
ExecStart=/usr/local/bin/valkey-server /etc/valkey/valkey.conf
Restart=on-failure
RestartSec=5
TimeoutStopSec=120
UMask=0077
NoNewPrivileges=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectSystem=strict
ProtectHome=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
CapabilityBoundingSet=

[Install]
WantedBy=multi-user.target
"""


# Extracted from the linux/amd64 Valkey 9.2.2 Alpine manifest
# sha256:15a8c5f03d7c1398ea55cc3863900137d7ce9e96ddd97cf519fd8256fdb73135.
RUNTIME = {
    "ld-musl-x86_64.so.1": "cc3e02006173e4d7c11c5d37deded8749cfe7786f71a70a5c87fa6f509714647",
    "libcrypto.so.3": "562391bace1db9f892b4c99fbba2d682b0035eb0374fe7e90e073c7189297c19",
    "libgcc_s.so.1": "5ea51dd885b6fc691eccc569d0bda739204204f6161e97075b26dc9c050d1ca1",
    "libssl.so.3": "8209a47c8a56c45ff5499e34b4e4a583520eb920ed3da76650bd3185ffe1b31c",
    "valkey-server": "a858180a2135e2d57537b7b510a5a1640ac35188a9a9c881ba8aa2a3991ea9dc",
}


def offline_files(directory):
    for name, expected in RUNTIME.items():
        source = directory / name
        require(source.is_file() and not source.is_symlink(), "missing runtime " + name)
        data = source.read_bytes()
        require(
            hashlib.sha256(data).hexdigest() == expected, "unexpected runtime " + name
        )
        yield {
            "path": "/opt/vmotter-valkey/" + name,
            "owner": "root:root",
            "permissions": "0755"
            if name in ("ld-musl-x86_64.so.1", "valkey-server")
            else "0644",
            "encoding": "gzip+base64",
            "content": base64.b64encode(
                gzip.compress(data, compresslevel=6, mtime=0)
            ).decode("ascii"),
        }


def render(root, service_id, ordinal, runtime_directory=None):
    require(str(uuid.UUID(service_id)) == service_id, "invalid service ID")
    require((root / "complete").read_text().strip() == service_id, "wrong bundle")
    require(1 <= ordinal <= 48, "invalid ordinal")
    node = root / f"node-{ordinal}"
    server_config = (node / "valkey.conf").read_text()
    cluster = "cluster-enabled yes\n" in server_config
    require(cluster or ordinal == 1, "unexpected standalone member")
    files = []
    for name in [
        "valkey.conf",
        "users.acl",
        "ca.crt",
        "server.crt",
        "server.key",
        *(["replication.conf"] if cluster else []),
    ]:
        source = "final.acl" if name == "users.acl" and not cluster else name
        files.append(
            {
                "path": "/etc/valkey/" + name,
                "content": (node / source).read_text(),
                "permissions": "0640",
                "owner": "root:vmotter-valkey",
            }
        )
    users = []
    unit = UNIT
    if runtime_directory is not None:
        users.append(
            {
                "name": "vmotter-valkey",
                "system": True,
                "lock_passwd": True,
                "no_create_home": True,
                "shell": "/usr/sbin/nologin",
            }
        )
        # Write service secrets after cloud-init has created the locked account.
        for file in files:
            file["defer"] = True
        files.extend(offline_files(runtime_directory))
        unit = UNIT.replace(
            "/usr/local/bin/valkey-server",
            "/opt/vmotter-valkey/ld-musl-x86_64.so.1 --library-path /opt/vmotter-valkey /opt/vmotter-valkey/valkey-server",
        )
    files.append(
        {
            "path": "/etc/systemd/system/vmotter-valkey.service",
            "content": unit,
            "permissions": "0644",
            "owner": "root:root",
        }
    )
    # Without the offline payload the base image supplies the account and binary.
    # No package repositories or public egress are needed during first boot.
    return (
        "#cloud-config\n"
        + json.dumps(
            {
                "users": users,
                "disable_root": True,
                "ssh_pwauth": False,
                "write_files": files,
                "runcmd": [
                    ["systemctl", "daemon-reload"],
                    ["systemctl", "enable", "--now", "vmotter-valkey.service"],
                ],
            }
        )
        + "\n"
    )


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser()
    parser.add_argument("bundle", type=Path)
    parser.add_argument("ordinal", type=int)
    parser.add_argument("output", type=Path)
    parser.add_argument("--confirm-service-id", required=True)
    parser.add_argument("--runtime-directory", type=Path)
    args = parser.parse_args()
    data = render(
        args.bundle, args.confirm_service_id, args.ordinal, args.runtime_directory
    )
    with args.output.open("x") as output:
        output.write(data)
