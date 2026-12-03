import importlib.machinery
import importlib.util
import io
import json
import os
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

REPO_ROOT = Path(__file__).resolve().parents[2]
GUI_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "btv-settings-gui"
MENU_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "btv-app-menu"
WEB_HUB_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "btv-web-hub"


def _load_mod(name, path):
    loader = importlib.machinery.SourceFileLoader(name, str(path))
    spec = importlib.util.spec_from_loader(name, loader)
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


btv_settings_gui = _load_mod("btv_settings_gui", GUI_PATH)
btv_app_menu = _load_mod("btv_app_menu", MENU_PATH)
btv_web_hub = _load_mod("btv_web_hub_cli", WEB_HUB_PATH)


class TestBtvSettingsGui(unittest.TestCase):
    def test_lf_line_endings_and_executable_shebang(self):
        for p in (GUI_PATH, WEB_HUB_PATH, REPO_ROOT / "assets" / "desktop" / "volumeicon.conf"):
            raw = p.read_bytes()
            self.assertNotIn(b"\r\n", raw, f"CRLF detected in {p}")
            if p.parent.name == "usr-local-bin":
                self.assertTrue(raw.startswith(b"#!/usr/bin/env python3\n"))

    def test_resolve_tab_index(self):
        self.assertEqual(btv_settings_gui.resolve_tab_index("sistema"), 0)
        self.assertEqual(btv_settings_gui.resolve_tab_index("geral"), 0)
        self.assertEqual(btv_settings_gui.resolve_tab_index("som"), 1)
        self.assertEqual(btv_settings_gui.resolve_tab_index("audio"), 1)
        self.assertEqual(btv_settings_gui.resolve_tab_index("idioma"), 2)
        self.assertEqual(btv_settings_gui.resolve_tab_index("locale"), 2)
        self.assertEqual(btv_settings_gui.resolve_tab_index("leds"), 3)

    def test_choose_native_command_with_and_without_gui_tools(self):
        has_all = lambda name: f"/usr/bin/{name}"
        has_none = lambda _name: None

        self.assertEqual(btv_settings_gui.choose_native_command("network", has_all), ["nm-connection-editor"])
        self.assertIn("nmtui", btv_settings_gui.choose_native_command("network", has_none))

        self.assertEqual(btv_settings_gui.choose_native_command("bluetooth", has_all), ["blueman-manager"])
        self.assertIn("bluetoothctl", btv_settings_gui.choose_native_command("bluetooth", has_none))

        self.assertEqual(btv_settings_gui.choose_native_command("display", has_all), ["arandr"])
        self.assertEqual(btv_settings_gui.choose_native_command("appearance", has_all), ["lxappearance"])
        self.assertIn("alsamixer", btv_settings_gui.choose_native_command("mixer", has_none))
        self.assertEqual(btv_settings_gui.choose_native_command("theme", has_all), [btv_settings_gui.THEME_SWITCHER_PATH, "--next"])

    def test_build_privileged_cmd_and_print_state(self):
        self.assertEqual(
            btv_settings_gui.build_privileged_cmd(["/usr/bin/python3", "x"], euid_fn=lambda: 0, which_fn=lambda _: "/usr/bin/sudo"),
            ["/usr/bin/python3", "x"],
        )
        self.assertEqual(
            btv_settings_gui.build_privileged_cmd(["/usr/bin/python3", "x"], euid_fn=lambda: 10000, which_fn=lambda _: "/usr/bin/sudo"),
            ["sudo", "-n", "/usr/bin/python3", "x"],
        )

        fake_settings = json.loads(json.dumps(btv_settings_gui.DEFAULT_SETTINGS_FALLBACK))
        fake_leds = json.loads(json.dumps(btv_settings_gui.DEFAULT_LEDS_FALLBACK))

        def fake_run(cmd, timeout=8):
            if "--settings-status-json" in cmd:
                return True, fake_settings
            if "--status-json" in cmd:
                return True, fake_leds
            return False, {"error": "unexpected"}

        buf = io.StringIO()
        with mock.patch.object(btv_settings_gui, "_run_json_cmd", side_effect=fake_run):
            with redirect_stdout(buf):
                rc = btv_settings_gui.main(["--tab", "leds", "--print-state"])
        self.assertEqual(rc, 0)
        parsed = json.loads(buf.getvalue())
        self.assertEqual(parsed["settings"]["audio"]["output"], "hdmi")
        self.assertEqual(parsed["leds"]["preset"], "standard")

    def test_web_hub_cli_modes_do_not_write_token_file(self):
        with tempfile.TemporaryDirectory() as td:
            tok_path = os.path.join(td, "btv-web-hub.token")
            with mock.patch.object(btv_web_hub, "TOKEN_FILE", tok_path):
                buf1 = io.StringIO()
                with mock.patch.object(btv_web_hub, "get_settings_status", return_value={"audio": {"volume_pct": 90}}):
                    with redirect_stdout(buf1):
                        rc1 = btv_web_hub.main(["--settings-status-json"])
                self.assertEqual(rc1, 0)
                self.assertEqual(json.loads(buf1.getvalue())["audio"]["volume_pct"], 90)
                self.assertFalse(os.path.exists(tok_path))

                buf2 = io.StringIO()
                with mock.patch.object(btv_web_hub, "apply_settings_patch", return_value=(True, {"audio": {"volume_pct": 75}})):
                    with redirect_stdout(buf2):
                        rc2 = btv_web_hub.main(["--apply-settings-json", '{"audio":{"volume_pct":75}}'])
                self.assertEqual(rc2, 0)
                res2 = json.loads(buf2.getvalue())
                self.assertTrue(res2["ok"])
                self.assertEqual(res2["status"]["audio"]["volume_pct"], 75)
                self.assertFalse(os.path.exists(tok_path))

                btv_web_hub.persist_csrf_token(tok_path)
                self.assertTrue(os.path.exists(tok_path))


class TestBtvAppMenu(unittest.TestCase):
    def test_lf_shebang_categories_and_dump_menu(self):
        raw = MENU_PATH.read_bytes()
        self.assertNotIn(b"\r\n", raw)
        self.assertTrue(raw.startswith(b"#!/usr/bin/env python3\n"))

        self.assertEqual(btv_app_menu.resolve_command({"tool": "network"}, lambda n: f"/usr/bin/{n}"), ["nm-connection-editor"])
        self.assertIn("nmtui", btv_app_menu.resolve_command({"tool": "network"}, lambda _n: None))
        self.assertEqual(btv_app_menu.resolve_command({"tool": "bluetooth"}, lambda n: f"/usr/bin/{n}"), ["blueman-manager"])
        self.assertIn("bluetoothctl", btv_app_menu.resolve_command({"tool": "bluetooth"}, lambda _n: None))

        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = btv_app_menu.main(["--dump-menu"])
        self.assertEqual(rc, 0)
        dumped = json.loads(buf.getvalue())
        cat_names = [c["category"] for c in dumped["categories"]]
        for expected in ("Internet", "Midia e TV", "Arquivos e Escritorio", "Sistema e Configuracoes", "Servicos BTV"):
            self.assertIn(expected, cat_names)
        pwr_labels = [p["label"] for p in dumped["power"]]
        self.assertIn("Reiniciar Box", pwr_labels)
        self.assertIn("Desligar Box", pwr_labels)


if __name__ == "__main__":
    unittest.main()
