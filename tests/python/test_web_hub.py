import base64
import http.client
import importlib.machinery
import importlib.util
import json
import os
import re
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

REPO_ROOT = Path(__file__).resolve().parents[2]
WEB_HUB_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "web-hub"

loader = importlib.machinery.SourceFileLoader("linuxbox_web_hub", str(WEB_HUB_PATH))
spec = importlib.util.spec_from_loader("linuxbox_web_hub", loader)
web_hub = importlib.util.module_from_spec(spec)
loader.exec_module(web_hub)


def _assert_js_syntax_sane(tc: unittest.TestCase, script: str) -> None:
    """Verify JS delimiters, single-line string literals, and quote splits."""
    pairs = {"(": ")", "{": "}", "[": "]"}
    closing = {v: k for k, v in pairs.items()}
    stack = []
    i = 0
    n = len(script)
    while i < n:
        ch = script[i]
        nxt = script[i + 1] if i + 1 < n else ""
        if ch == "/" and nxt == "/":
            nl = script.find("\n", i)
            i = n if nl == -1 else nl + 1
            continue
        if ch == "/" and nxt == "*":
            end = script.find("*/", i + 2)
            tc.assertNotEqual(end, -1, "Unterminated JS block comment")
            i = end + 2
            continue
        if ch == "/":
            prev_i = i - 1
            while prev_i >= 0 and script[prev_i] in " \t\r\n":
                prev_i -= 1
            if prev_i < 0 or script[prev_i] in "(=[,:!&|?;{}~+-*%^<>":
                i += 1
                in_cls = False
                while i < n and script[i] != "\n":
                    c = script[i]
                    if c == "\\":
                        i += 2
                        continue
                    if c == "[":
                        in_cls = True
                    elif c == "]" and in_cls:
                        in_cls = False
                    elif c == "/" and not in_cls:
                        i += 1
                        break
                    i += 1
                continue
        if ch in ("'", '"'):
            q = ch
            i += 1
            closed = False
            while i < n:
                c = script[i]
                if c == "\\":
                    i += 2
                    continue
                if c == "\n":
                    tc.fail(f"Unterminated JS string ({q}) at newline near: {script[max(0, i-40):i]}")
                if c == q:
                    closed = True
                    i += 1
                    break
                i += 1
            tc.assertTrue(closed, f"Unterminated JS string ({q})")
            j = i
            while j < n and script[j] in " \t":
                j += 1
            if j < n and (script[j].isalpha() or script[j] in "_$"):
                m = re.match(r"[A-Za-z_$][A-Za-z0-9_$]*", script[j:])
                ident = m.group(0) if m else ""
                tc.assertIn(ident, ("in", "instanceof"), f"Unexpected JS identifier '{ident}' right after string near: {script[max(0, i-30):j+20]}")
            continue
        if ch in pairs:
            stack.append(ch)
        elif ch in closing:
            tc.assertTrue(stack and stack[-1] == closing[ch], f"Unmatched JS '{ch}' near: {script[max(0, i-30):i+30]}")
            stack.pop()
        i += 1
    tc.assertEqual(stack, [], f"Unclosed JS delimiters: {stack}")


class TestWebHub(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = web_hub.ReusableServer(("127.0.0.1", 0), web_hub.HubHandler)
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
                    self.assertIn(b"Painel de LEDs", body)
                    self.assertIn(b"intensity", body)
                    self.assertIn(b"breathe", body)
                    self.assertIn(b"candle", body)
                    self.assertIn(web_hub.CSRF_TOKEN.encode("utf-8"), body)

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
            st = web_hub._offline_default_leds_status()
            st.update(patch)
            return True, st

        with mock.patch.object(web_hub, "apply_leds_patch", side_effect=fake_apply):
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=3)
            conn.request(
                "POST",
                "/api/leds",
                body=json.dumps({"intensity_pct": 40, "effect": "candle"}),
                headers={
                    "Content-Type": "application/json",
                    "X-CSRF-Token": web_hub.CSRF_TOKEN,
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
                body=f"token={web_hub.CSRF_TOKEN}&preset=cinema&intensity_pct=60&effect=breathe",
                headers={"Content-Type": "application/x-www-form-urlencoded"},
            )
            resp2 = conn2.getresponse()
            resp2.read()
            conn2.close()
            self.assertEqual(resp2.status, 303)
            self.assertEqual(calls[-1], {"preset": "cinema", "effect": "breathe", "intensity_pct": 60})

    def test_build_gui_user_env_and_dashboard_telemetry(self):
        gui_env = web_hub.build_gui_user_env()
        self.assertEqual(gui_env["DISPLAY"], ":0")
        self.assertEqual(gui_env["USER"], web_hub.LINUXBOX_USER)
        self.assertTrue(gui_env["HOME"].endswith(f"/{web_hub.LINUXBOX_USER}"))
        self.assertTrue(gui_env["XAUTHORITY"].endswith("/.Xauthority"))
        self.assertTrue(gui_env["XDG_RUNTIME_DIR"].startswith("/tmp/linuxbox-runtime-"))

        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=3)
        conn.request("GET", "/")
        resp = conn.getresponse()
        body = resp.read().decode("utf-8", errors="replace")
        conn.close()
        self.assertEqual(resp.status, 200)
        self.assertIn("SoC:", body)
        self.assertIn("DNS AdBlock", body)
        self.assertIn("/settings", body)

    def test_settings_pages_csrf_and_apply(self):
        for method, path in (("HEAD", "/settings"), ("GET", "/settings"), ("HEAD", "/api/settings"), ("GET", "/api/settings")):
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
            conn.request(method, path)
            resp = conn.getresponse()
            body = resp.read()
            conn.close()
            self.assertEqual(resp.status, 200, f"{method} {path} returned {resp.status}")
            if path == "/settings" and method == "GET":
                for kw in (b"Configuracoes", b"Som", b"Internet", b"Bluetooth", b"Idioma"):
                    self.assertIn(kw, body)
                self.assertIn(web_hub.CSRF_TOKEN.encode("utf-8"), body)
                html = body.decode("utf-8")
                self.assertNotRegex(html, r"onclick=\"[^\"]*'(?:wifi_disconnect|power_off|power_on|scan)'")
                scripts = re.findall(r"<script>(.*?)</script>", html, re.S)
                self.assertTrue(scripts)
                for script in scripts:
                    _assert_js_syntax_sane(self, script)
            elif path == "/api/settings" and method == "GET":
                data = json.loads(body.decode("utf-8"))
                for section in ("audio", "network", "bluetooth", "locale"):
                    self.assertIn(section, data)

        for path, body, ctype in (
            ("/api/settings", '{"audio":{"volume_pct":80}}', "application/json"),
            ("/settings/apply", "token=wrong&audio_volume=80", "application/x-www-form-urlencoded"),
        ):
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
            conn.request("POST", path, body=body, headers={"Content-Type": ctype})
            resp = conn.getresponse()
            resp.read()
            conn.close()
            self.assertEqual(resp.status, 403, f"POST {path} expected 403 got {resp.status}")

        calls = []

        def fake_apply_settings(patch):
            calls.append(patch)
            st = web_hub.get_settings_status()
            return True, st

        with mock.patch.object(web_hub, "apply_settings_patch", side_effect=fake_apply_settings):
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
            conn.request(
                "POST",
                "/api/settings",
                body=json.dumps({"audio": {"volume_pct": 75, "output": "hdmi"}}),
                headers={"Content-Type": "application/json", "X-CSRF-Token": web_hub.CSRF_TOKEN},
            )
            resp = conn.getresponse()
            payload = json.loads(resp.read().decode("utf-8"))
            conn.close()
            self.assertEqual(resp.status, 200)
            self.assertTrue(payload["ok"])
            self.assertEqual(calls[-1], {"audio": {"volume_pct": 75, "output": "hdmi"}})

            conn2 = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
            conn2.request(
                "POST",
                "/settings/apply",
                body=f"token={web_hub.CSRF_TOKEN}&audio_output=analog&audio_volume=60&locale=pt_BR.UTF-8&keymap=br",
                headers={"Content-Type": "application/x-www-form-urlencoded"},
            )
            resp2 = conn2.getresponse()
            resp2.read()
            conn2.close()
            self.assertEqual(resp2.status, 303)
            self.assertEqual(
                calls[-1],
                {
                    "audio": {"output": "analog", "volume_pct": 60},
                    "locale": {"locale": "pt_BR.UTF-8", "keymap": "br"},
                },
            )

    def test_accounts_pages_qr_and_vault_actions(self):
        for method, path in (
            ("HEAD", "/accounts"),
            ("GET", "/accounts"),
            ("HEAD", "/api/accounts"),
            ("GET", "/api/accounts"),
            ("HEAD", "/api/qr.png"),
            ("GET", "/api/qr.png?data=https%3A%2F%2Fwww.google.com%2Fdevice%3Fuser_code%3DKXZ-XYB-QGWK"),
        ):
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
            conn.request(method, path)
            resp = conn.getresponse()
            body = resp.read()
            ctype = resp.getheader("Content-Type", "")
            conn.close()
            self.assertEqual(resp.status, 200, f"{method} {path} returned {resp.status}")
            if path == "/accounts" and method == "GET":
                for kw in (
                    b"Contas de Streaming",
                    b"Cofre Local de Contas",
                    b"Teclado Remoto na TV",
                    b"Trilha 1",
                    b"Trilha 2",
                    b"Trilha 3",
                ):
                    self.assertIn(kw, body)
                self.assertIn(web_hub.CSRF_TOKEN.encode("utf-8"), body)
                scripts = re.findall(r"<script>(.*?)</script>", body.decode("utf-8"), re.S)
                self.assertTrue(scripts)
                for script in scripts:
                    _assert_js_syntax_sane(self, script)
            elif path == "/api/accounts" and method == "GET":
                data = json.loads(body.decode("utf-8"))
                for key in (
                    "active_qr",
                    "services",
                    "youtube_state",
                    "discovered_accounts",
                    "netflix_authkey_present",
                    "vault",
                    "hub_url",
                ):
                    self.assertIn(key, data)
            elif path.startswith("/api/qr.png?") and method == "GET":
                self.assertIn("image/png", ctype)
                self.assertTrue(body.startswith(b"\x89PNG\r\n\x1a\n"))

        for bad_qr in ("/api/qr.png", "/api/qr.png?data=" + ("X" * 215)):
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
            conn.request("GET", bad_qr)
            resp = conn.getresponse()
            resp.read()
            conn.close()
            self.assertEqual(resp.status, 400)

        conn_csrf = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
        conn_csrf.request(
            "POST",
            "/api/accounts",
            body=json.dumps({"action": "save_profile", "label": "X", "email": "x@example.com"}),
            headers={"Content-Type": "application/json", "X-CSRF-Token": "wrong"},
        )
        resp_csrf = conn_csrf.getresponse()
        resp_csrf.read()
        conn_csrf.close()
        self.assertEqual(resp_csrf.status, 403)

        with tempfile.TemporaryDirectory() as tmp:
            hub_mod = web_hub._get_account_hub()
            with mock.patch.object(web_hub, "LINUXBOX_ACCOUNTS_HOME", tmp), mock.patch.dict(
                os.environ, {"LINUXBOX_ACCOUNTS_HOME": tmp}, clear=False
            ), mock.patch.object(hub_mod, "KODI_ACTION_FILE", Path(tmp) / "kodi_action.json"), mock.patch.object(
                hub_mod, "ACTIVE_QR_FILE", Path(tmp) / "active_qr.json"
            ), mock.patch.object(
                hub_mod, "AUTOFILL_FILE", Path(tmp) / "autofill.json"
            ):
                def _post_acc(payload):
                    c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
                    c.request(
                        "POST",
                        "/api/accounts",
                        body=json.dumps(payload),
                        headers={"Content-Type": "application/json", "X-CSRF-Token": web_hub.CSRF_TOKEN},
                    )
                    r = c.getresponse()
                    raw = r.read().decode("utf-8")
                    c.close()
                    return r.status, json.loads(raw)

                st, res1 = _post_acc(
                    {
                        "action": "save_profile",
                        "label": "Casa",
                        "email": "casa@example.com",
                        "default_password": "secret-house-password",
                    }
                )
                self.assertEqual(st, 200)
                self.assertTrue(res1["ok"])
                self.assertNotIn("secret-house-password", json.dumps(res1))
                self.assertEqual(res1["vault"]["default_profile"], "casa")
                self.assertEqual(res1["vault"]["profiles"][0]["email"], "casa@example.com")

                # Parse Google OAuth JSON & apply YouTube API keys
                st_gj, res_gj = _post_acc(
                    {
                        "action": "parse_google_json",
                        "json_text": json.dumps({"installed": {"client_id": "g-cid.apps.googleusercontent.com", "client_secret": "g-sec"}}),
                    }
                )
                self.assertEqual(st_gj, 200)
                self.assertEqual(res_gj["parsed_google"]["client_id"], "g-cid")

                st_yt, res_yt = _post_acc(
                    {
                        "action": "apply_youtube_api",
                        "id": "casa",
                        "api_key": "AIzaHubTestKey123456789012",
                        "client_id": "g-cid.apps.googleusercontent.com",
                        "client_secret": "g-sec",
                        "start_oauth": True,
                    }
                )
                self.assertEqual(st_yt, 200, res_yt)
                self.assertTrue(res_yt["youtube_state"]["api_v3_ready"])
                self.assertTrue(res_yt["youtube_state"]["keys_synced"])
                queued_act = json.loads((Path(tmp) / "kodi_action.json").read_text(encoding="utf-8"))
                self.assertEqual(queued_act["action"], "apply_youtube_api")
                self.assertEqual(len(queued_act["builtins"]), 2)

                # Upload Netflix NFAuthenticationKey.key & YouTube Livre action
                raw_nf = base64.b64encode(b"NETFLIX_AUTH_KEY_TEST_BYTES").decode("ascii")
                st_nf, res_nf = _post_acc({"action": "upload_netflix_authkey", "content_b64": raw_nf})
                self.assertEqual(st_nf, 200)
                self.assertTrue(res_nf["netflix_authkey_present"])

                st_fr, res_fr = _post_acc({"action": "play_youtube_free", "query_or_url": "https://youtu.be/dQw4w9WgXcQ"})
                self.assertEqual(st_fr, 200)
                queued_play = json.loads((Path(tmp) / "kodi_action.json").read_text(encoding="utf-8"))
                self.assertIn("dQw4w9WgXcQ", queued_play["builtin"])

                st_imp, res_imp = _post_acc({"action": "import_discovered_email", "email": "disney@example.com"})
                self.assertEqual(st_imp, 200)
                self.assertIn("disney@example.com", [p["email"] for p in res_imp["vault"]["profiles"]])

                st2, res2 = _post_acc({"action": "save_profile", "label": "Quarto", "email": "quarto@example.com"})
                self.assertEqual(st2, 200)
                st3, res3 = _post_acc({"action": "set_default", "id": "quarto"})
                self.assertEqual(st3, 200)
                self.assertEqual(res3["vault"]["default_profile"], "quarto")

                st4, res4 = _post_acc({"action": "delete_profile", "id": "casa"})
                self.assertEqual(st4, 200)
                self.assertNotIn("casa", [p["id"] for p in res4["vault"]["profiles"]])

    def test_dev_pages_apis_toml_downloads_and_csrf(self):
        for method, path in (
            ("HEAD", "/dev"),
            ("GET", "/dev"),
            ("HEAD", "/api/dev"),
            ("GET", "/api/dev"),
            ("HEAD", "/api/dev/board.toml"),
            ("GET", "/api/dev/board.toml"),
            ("HEAD", "/api/dev/remote.toml"),
            ("GET", "/api/dev/remote.toml"),
            ("HEAD", "/api/dev/logs?source=ir"),
            ("GET", "/api/dev/logs?source=ir"),
        ):
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=6)
            conn.request(method, path)
            resp = conn.getresponse()
            body = resp.read()
            conn.close()
            self.assertEqual(resp.status, 200, f"{method} {path} returned {resp.status}")
            if path == "/dev" and method == "GET":
                html_txt = body.decode("utf-8")
                self.assertIn("Modo Desenvolvedor", html_txt)
                self.assertIn("btnLiveIr", html_txt)
                self.assertIn("logOut", html_txt)
                self.assertIn(web_hub.CSRF_TOKEN, html_txt)
                scripts = re.findall(r"<script>(.*?)</script>", html_txt, re.S)
                self.assertTrue(scripts)
                for script in scripts:
                    _assert_js_syntax_sane(self, script)
            elif path == "/api/dev" and method == "GET":
                data = json.loads(body.decode("utf-8"))
                for key in ("dev_mode", "probe", "ir_bindings", "ir_last_events"):
                    self.assertIn(key, data)
                self.assertGreaterEqual(len(data["ir_bindings"]), 19)
            elif path == "/api/dev/board.toml" and method == "GET":
                self.assertIn(b"[storage]", body)
                self.assertIn(b"[boot]", body)
            elif path == "/api/dev/remote.toml" and method == "GET":
                self.assertIn(b"[scancodes]", body)

        with tempfile.TemporaryDirectory() as td:
            klog = Path(td) / "kodi.log"
            klog.write_text(
                "INFO: ok\n"
                'api_key=AIzaFake123 "client_secret": "GOCSPX-secret"\n'
                "Authorization: Bearer ya29.secret_tok token=xyz999\n"
                "refresh_token='1//ref_secret' password=hunter2\n",
                encoding="utf-8",
            )
            sanitized = web_hub.get_dev_logs(source="kodi", kodi_log_path=str(klog))
            for secret in ("AIzaFake123", "GOCSPX-secret", "ya29.secret_tok", "xyz999", "1//ref_secret", "hunter2"):
                self.assertNotIn(secret, sanitized)
            self.assertIn("[REDACTED]", sanitized)
            self.assertIn("INFO: ok", sanitized)

        conn_bad = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
        conn_bad.request(
            "POST",
            "/api/dev",
            body=json.dumps({"action": "set_dev", "enabled": True}),
            headers={"Content-Type": "application/json", "X-CSRF-Token": "wrong"},
        )
        resp_bad = conn_bad.getresponse()
        resp_bad.read()
        conn_bad.close()
        self.assertEqual(resp_bad.status, 403)

        dev_calls = []

        def fake_dev_apply(patch):
            dev_calls.append(patch)
            return True, {"dev_mode": {"enabled": True, "kodi_debug_osd": True}, "probe": {}, "ir_bindings": [], "ir_last_events": []}

        with mock.patch.object(web_hub, "apply_dev_action", side_effect=fake_dev_apply):
            conn_ok = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
            conn_ok.request(
                "POST",
                "/api/dev",
                body=json.dumps({"action": "set_dev", "enabled": True, "kodi_debug_osd": True}),
                headers={"Content-Type": "application/json", "X-CSRF-Token": web_hub.CSRF_TOKEN},
            )
            resp_ok = conn_ok.getresponse()
            res_ok = json.loads(resp_ok.read().decode("utf-8"))
            conn_ok.close()
            self.assertEqual(resp_ok.status, 200)
            self.assertTrue(res_ok["ok"])
            self.assertTrue(res_ok["dev_mode"]["enabled"])
            self.assertEqual(dev_calls[-1], {"action": "set_dev", "enabled": True, "kodi_debug_osd": True})


if __name__ == "__main__":
    unittest.main()
