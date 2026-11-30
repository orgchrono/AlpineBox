import http.client
import importlib.machinery
import importlib.util
import json
import threading
import unittest
from pathlib import Path
from unittest import mock

REPO_ROOT = Path(__file__).resolve().parents[2]
WEB_HUB_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "btv-web-hub"

loader = importlib.machinery.SourceFileLoader("btv_web_hub", str(WEB_HUB_PATH))
spec = importlib.util.spec_from_loader("btv_web_hub", loader)
btv_web_hub = importlib.util.module_from_spec(spec)
loader.exec_module(btv_web_hub)


class TestBtvWebHub(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = btv_web_hub.ReusableServer(("127.0.0.1", 0), btv_web_hub.HubHandler)
        cls.port = cls.server.server_address[1]
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def test_head_get_and_clock_return_200(self):
        for method, path in (("HEAD", "/"), ("GET", "/"), ("GET", "/clock"), ("GET", "/leds"), ("HEAD", "/leds")):
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=3)
            conn.request(method, path)
            resp = conn.getresponse()
            body = resp.read()
            conn.close()
            self.assertEqual(resp.status, 200, f"{method} {path} returned {resp.status}")
            if method == "GET":
                self.assertIn(b"<html", body.lower())
                if path == "/":
                    self.assertIn(b"Configurar LEDs", body)
                elif path == "/leds":
                    self.assertIn(b"Painel de LEDs Nura", body)
                    self.assertIn(b"intensity", body)
                    self.assertIn(b"breathe", body)
                    self.assertIn(b"candle", body)
                    self.assertIn(btv_web_hub.CSRF_TOKEN.encode("utf-8"), body)

    def test_api_leds_get_returns_valid_json(self):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=3)
        conn.request("GET", "/api/leds")
        resp = conn.getresponse()
        body = resp.read()
        conn.close()
        self.assertEqual(resp.status, 200)
        data = json.loads(body.decode("utf-8"))
        self.assertIn("preset", data)
        self.assertIn("intensity_pct", data)
        self.assertIn("effects", data)

    def test_post_action_and_leds_reject_missing_or_wrong_csrf_token(self):
        cases = (
            ("/action", "op=theme_next&token=wrong", "application/x-www-form-urlencoded"),
            ("/leds/apply", "preset=cinema&token=wrong", "application/x-www-form-urlencoded"),
            ("/api/leds", '{"intensity_pct": 50}', "application/json"),
            ("/api/leds", '{"intensity_pct": 50, "token": "wrong"}', "application/json"),
        )
        for path, body, ctype in cases:
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=3)
            conn.request("POST", path, body=body, headers={"Content-Type": ctype})
            resp = conn.getresponse()
            resp.read()
            conn.close()
            self.assertEqual(resp.status, 403, f"POST {path} expected 403, got {resp.status}")

    def test_authorized_api_leds_and_form_apply(self):
        calls = []

        def fake_apply(patch):
            calls.append(patch)
            st = btv_web_hub._offline_default_leds_status()
            st.update(patch)
            return True, st

        with mock.patch.object(btv_web_hub, "apply_leds_patch", side_effect=fake_apply):
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=3)
            conn.request(
                "POST",
                "/api/leds",
                body=json.dumps({"intensity_pct": 40, "effect": "candle"}),
                headers={
                    "Content-Type": "application/json",
                    "X-CSRF-Token": btv_web_hub.CSRF_TOKEN,
                },
            )
            resp = conn.getresponse()
            body = json.loads(resp.read().decode("utf-8"))
            conn.close()
            self.assertEqual(resp.status, 200)
            self.assertTrue(body["ok"])
            self.assertEqual(body["intensity_pct"], 40)
            self.assertEqual(body["effect"], "candle")
            self.assertEqual(calls[-1], {"intensity_pct": 40, "effect": "candle"})

            conn2 = http.client.HTTPConnection("127.0.0.1", self.port, timeout=3)
            conn2.request(
                "POST",
                "/leds/apply",
                body=f"token={btv_web_hub.CSRF_TOKEN}&preset=cinema&intensity_pct=60&effect=breathe",
                headers={"Content-Type": "application/x-www-form-urlencoded"},
            )
            resp2 = conn2.getresponse()
            resp2.read()
            conn2.close()
            self.assertEqual(resp2.status, 303)
            self.assertEqual(calls[-1], {"preset": "cinema", "effect": "breathe", "intensity_pct": 60})


if __name__ == "__main__":
    unittest.main()
