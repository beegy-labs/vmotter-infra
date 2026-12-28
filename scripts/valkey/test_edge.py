import unittest
import uuid

from edge import render


class Routes(unittest.TestCase):
    def test_sni_and_identity(self):
        service = uuid.uuid4()
        base = f"vk-{service.hex}.seoul"
        row = {
            "id": str(service),
            "hostname": base + ".public.example.test",
            "backend": base + ".private.example.test",
            "address": "10.0.0.4",
            "allowed": ["203.0.113.5/32"],
        }
        alias = dict(row, hostname="cache.example.org")
        for bad in [
            alias,
            dict(row, allowed=["0.0.0.0/0"]),
            dict(row, address="1.1.1.1"),
            dict(row, backend="other.example.org"),
        ]:
            with self.assertRaises(ValueError):
                render("10.0.0.1", [bad])
        with self.assertRaises(ValueError):
            render("10.0.0.1", [row, row])
        cfg = render("10.0.0.1", [row, dict(alias, alias_verified=True)])
        self.assertIn("cache.example.org $route1;", cfg)
        self.assertEqual(cfg.count("ssl_verify_client on;"), 2)
        self.assertEqual(cfg.count("proxy_ssl_verify on;"), 2)
        self.assertIn("203.0.113.5/32 1;", cfg)
        self.assertIn('default "";', cfg)
