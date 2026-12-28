"""Prepare private, per-member first-boot material for an approved Valkey plan."""

import argparse
import hashlib
import json
import os
import secrets
import shutil
import subprocess
from pathlib import Path

from runtime import compile_plan, config, require


def openssl(root, *args):
    subprocess.run(
        ["openssl", *args], cwd=root, check=True, capture_output=True, timeout=30
    )


def issue(root, folder, identity, names=()):
    folder.mkdir(mode=0o700)
    shutil.copyfile(root / "ca.crt", folder / "ca.crt")
    role = "server" if names else "client"
    openssl(
        folder,
        "req",
        "-new",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:P-256",
        "-nodes",
        "-subj",
        f"/CN={identity}",
        "-keyout",
        role + ".key",
        "-out",
        "request",
    )
    extensions = (
        "authorityKeyIdentifier=keyid:always\nsubjectKeyIdentifier=hash\n"
        "basicConstraints=critical,CA:FALSE\n"
        "keyUsage=critical,digitalSignature\n"
        "extendedKeyUsage=clientAuth"
    )
    if names:
        extensions += ",serverAuth\nsubjectAltName=" + ",".join(
            "DNS:" + n for n in names
        )
    (folder / "extensions").write_text(extensions + "\n")
    openssl(
        folder,
        "x509",
        "-req",
        "-in",
        "request",
        "-CA",
        "ca.crt",
        "-CAkey",
        str((root / "ca.key").resolve()),
        "-set_serial",
        str(secrets.randbits(150) + 1),
        "-days",
        "90",
        "-extfile",
        "extensions",
        "-out",
        role + ".crt",
    )
    (folder / "request").unlink()
    (folder / "extensions").unlink()


def acl(user, password, rights):
    digest = hashlib.sha256(password.encode()).hexdigest()
    return f"user {user} reset on #{digest} {rights}\n"


def prepare(plan, addresses, output):
    require(plan["state"] == "provisioning", "unapproved service")
    require(plan["access"] == "private", "public TLS requires external issuance")
    layout = compile_plan(plan, addresses)
    output.mkdir(mode=0o700)
    root = output / "issuer"
    root.mkdir(mode=0o700)
    openssl(
        root,
        "req",
        "-x509",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:P-256",
        "-nodes",
        "-days",
        "365",
        "-subj",
        "/CN=" + plan["id"],
        "-addext",
        "basicConstraints=critical,CA:TRUE,pathlen:0",
        "-addext",
        "keyUsage=critical,keyCertSign,cRLSign",
        "-addext",
        "subjectKeyIdentifier=hash",
        "-keyout",
        "ca.key",
        "-out",
        "ca.crt",
    )
    application = secrets.token_hex(32)
    bootstrap = secrets.token_hex(32)
    replication = secrets.token_hex(32)
    for name, password in [("app", application), ("bootstrap", bootstrap)]:
        folder = output / name
        issue(root, folder, name)
        (folder / "password").write_text(password + "\n")
    users = "user default reset off\n"
    users += acl(
        "app",
        application,
        "~* +@read +@write -@dangerous -@admin +ping +hello +auth +select "
        "+client|setname +client|setinfo +command +readonly +readwrite +asking "
        "+cluster|keyslot +cluster|slots +cluster|shards +cluster|nodes +cluster|info",
    )
    if layout["peer_ports"]:
        users += acl("replica", replication, "+ping +replconf +psync")
    startup = users + acl(
        "bootstrap",
        bootstrap,
        "+ping +dbsize +info +cluster|meet +cluster|info +cluster|myid "
        "+cluster|nodes +cluster|addslotsrange +cluster|replicate",
    )
    for node in layout["nodes"]:
        i = node["index"]
        folder = output / f"node-{i + 1}"
        issue(root, folder, f"member-{i + 1}", node["certificate_names"])
        (folder / "valkey.conf").write_text(config(layout, i))
        (folder / "users.acl").write_text(startup)
        (folder / "final.acl").write_text(users)
        if layout["peer_ports"]:
            (folder / "replication.conf").write_text(
                f"masteruser replica\nmasterauth {replication}\n"
            )
    for path in output.rglob("*"):
        if path.is_file():
            path.chmod(0o600)
    (output / "complete").write_text(plan["id"] + "\n")
    return layout


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser()
    parser.add_argument("plan", type=Path)
    parser.add_argument("assignments", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--confirm-service-id", required=True)
    args = parser.parse_args()
    plan = json.loads(args.plan.read_text())
    require(plan["id"] == args.confirm_service_id, "unexpected service")
    prepare(plan, json.loads(args.assignments.read_text()), args.output)
