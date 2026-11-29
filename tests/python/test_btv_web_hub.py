import http.client
import importlib.machinery
import importlib.util
import threading
import unittest
from pathlib import Path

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
        for method, path in (("HEAD", "/"), ("GET", "/"), ("GET", "/clock")):
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=3)
            conn.request(method, path)
            resp = conn.getresponse()
            body = resp.read()
            conn.close()
            self.assertEqual(resp.status, 200, f"{method} {path} returned {resp.status}")
            if method == "GET":
                self.assertIn(b"<html", body.lower())

    def test_post_action_rejects_missing_or_wrong_csrf_token(self):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=3)
        conn.request(
            "POST",
            "/action",
            body="op=theme_next&token=wrong",
            headers={"Content-Type": "application/x-www-form-urlencoded"},
        )
        resp = conn.getresponse()
        resp.read()
        conn.close()
        self.assertEqual(resp.status, 403)


if __name__ == "__main__":
    unittest.main()
