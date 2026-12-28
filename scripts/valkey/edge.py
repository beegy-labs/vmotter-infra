"""Render an isolated nginx stream listener from operator-approved routes."""

import ipaddress
import json
import re
import sys
import uuid

from runtime import require


def render(bind, routes):
    bind = ipaddress.IPv4Address(bind)
    require(not bind.is_unspecified and bool(routes), "explicit listener required")
    names = set()
    selectors = []
    servers = []
    for index, row in enumerate(routes):
        service = str(uuid.UUID(row["id"]))
        host = row["hostname"]
        internal = row["backend"]
        address = ipaddress.IPv4Address(row["address"])
        require(
            address.is_private
            and not address.is_loopback
            and not address.is_link_local
            and not address.is_unspecified,
            "invalid target",
        )
        require(
            host not in names
            and re.fullmatch(r"[a-z0-9][a-z0-9.-]{1,251}[a-z0-9]", host),
            "invalid SNI",
        )
        names.add(host)
        require(
            re.fullmatch(
                "vk-" + uuid.UUID(service).hex + r"\.[a-z0-9-]+\.private\.[a-z0-9.-]+",
                internal,
            ),
            "wrong backend",
        )
        default = internal.replace(".private.", ".public.", 1)
        require(
            host == default or row.get("alias_verified") is True, "unverified alias"
        )
        allowed = [ipaddress.IPv4Network(c) for c in row["allowed"]]
        require(
            allowed and all(c.prefixlen > 0 for c in allowed),
            "empty or global allowlist",
        )
        directory = "/etc/vmotter/valkey/" + service
        cert = (
            "/etc/letsencrypt/live/vmotter-seoul-public-ssh"
            if host == default
            else directory + "/" + host
        )
        socket = f"unix:/run/vmotter-valkey/tls-{index}.sock"
        selectors.append(f"    {host} $route{index};")
        rules = " ".join(f"{c} 1;" for c in allowed)
        servers.append(f"""
  geo $allow{index} {{ default 0; {rules} }}
  map $allow{index} $route{index} {{ default ""; 1 {socket}; }}
  server {{
    listen {socket} ssl;
    ssl_certificate {cert}/fullchain.pem;
    ssl_certificate_key {cert}/privkey.pem;
    ssl_client_certificate {directory}/ca.crt;
    ssl_verify_client on;
    ssl_protocols TLSv1.2 TLSv1.3;
    ssl_handshake_timeout 6s;
    ssl_session_tickets off;
    proxy_pass {address}:6379;
    proxy_ssl on;
    proxy_ssl_server_name on;
    proxy_ssl_name {internal};
    proxy_ssl_verify on;
    proxy_ssl_trusted_certificate {directory}/ca.crt;
    proxy_ssl_certificate {directory}/client.crt;
    proxy_ssl_certificate_key {directory}/client.key;
    proxy_connect_timeout 4s;
    proxy_timeout 1h;
  }}""")
    return f"""user vmotter-valkey-edge;
load_module /usr/lib/nginx/modules/ngx_stream_module.so;
pid /run/vmotter-valkey/nginx.pid;
error_log stderr warn;
worker_processes 1;
events {{ worker_connections 2048; }}
stream {{
  log_format audit '$remote_addr $status $bytes_sent';
  access_log syslog:server=unix:/dev/log,tag=vmotter_valkey audit;
  map_hash_bucket_size 128;
  {"".join(servers)}
  map $ssl_preread_server_name $upstream {{
    default "";
{chr(10).join(selectors)}
  }}
  server {{
    listen {bind}:6379;
    ssl_preread on;
    preread_timeout 5s;
    proxy_pass $upstream;
    proxy_timeout 1h;
  }}
}}
"""


if __name__ == "__main__":
    print(render(sys.argv[1], json.load(sys.stdin)))
