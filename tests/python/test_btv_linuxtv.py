import ast
import importlib.machinery
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
INIT_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "btv-linuxtv-init"
START_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "btv-start-linuxtv"
SWITCH_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "btv-mode-switch"
DESKTOP_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "btv-start-desktop"
IR_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "btv-ir-mouse-daemon"
APP_MENU_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "btv-app-menu"
WEB_HUB_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "btv-web-hub"
LINUXTV_PROFILE = REPO_ROOT / "profiles" / "linuxtv.toml"
LINUXTV_DESKTOP = REPO_ROOT / "assets" / "desktop" / "desktop-entries" / "12-nura-linuxtv.desktop"
LINUXTV_ICON = REPO_ROOT / "assets" / "desktop" / "icons" / "nura_linuxtv.svg"


def load_module(name: str, path: Path):
    loader = importlib.machinery.SourceFileLoader(name, str(path))
    spec = importlib.util.spec_from_loader(name, loader)
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


class TestLinuxTV(unittest.TestCase):
    def test_pure_lf_and_headers(self) -> None:
        files = [
            INIT_SCRIPT,
            START_SCRIPT,
            SWITCH_SCRIPT,
            DESKTOP_SCRIPT,
            IR_SCRIPT,
            LINUXTV_PROFILE,
            LINUXTV_DESKTOP,
            LINUXTV_ICON,
        ]
        for path in files:
            raw = path.read_bytes()
            self.assertNotIn(b"\r", raw, f"CRLF encontrado em {path}")
        for sh_script in (START_SCRIPT, SWITCH_SCRIPT, DESKTOP_SCRIPT):
            self.assertTrue(
                sh_script.read_text(encoding="utf-8").startswith("#!/bin/sh\n"),
                f"Shebang POSIX ausente em {sh_script}",
            )
        self.assertTrue(
            INIT_SCRIPT.read_text(encoding="utf-8").startswith("#!/usr/bin/env python3\n")
        )

    def test_linuxtv_init_generates_valid_xml_and_respects_force(self) -> None:
        mod = load_module("btv_linuxtv_init", INIT_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp) / "box & media"
            home.mkdir(parents=True)

            userdata = home / ".kodi" / "userdata"
            stale_gui = userdata / "guisettings.xml"
            stale_gui.parent.mkdir(parents=True, exist_ok=True)
            stale_gui.write_text('<settings version="2"><setting id="videoplayer.useprime">true</setting></settings>\n', encoding="utf-8")

            first = mod.init_userdata(home, force=False)
            self.assertEqual(
                set(first.keys()),
                {"advancedsettings.xml", "favourites.xml", "sources.xml"},
            )
            self.assertTrue(all(v == "written" for v in first.values()))
            self.assertFalse(stale_gui.exists())
            self.assertTrue((home / "Videos").is_dir())
            self.assertTrue((home / "Music").is_dir())

            for name in first:
                ET.parse(userdata / name)

            adv = ET.parse(userdata / "advancedsettings.xml").getroot()
            self.assertEqual(adv.findtext("./cache/memorysize"), "20971520")
            self.assertEqual(adv.findtext("./gui/algorithmdirtyregions"), "3")

            fav = ET.parse(userdata / "favourites.xml").getroot()
            self.assertEqual(fav.findtext("./favourite"), "Quit")

            valid_gui = userdata / "guisettings.xml"
            valid_gui.write_text("<settings version=\"2\">" + (" " * 2100) + "</settings>\n", encoding="utf-8")
            mod.init_userdata(home, force=False)
            self.assertTrue(valid_gui.exists())

            # Nao sobrescreve edicoes manuais sem --force
            (userdata / "favourites.xml").write_text(
                "<favourites><favourite name=\"Custom\">ActivateWindow(Home)</favourite></favourites>\n",
                encoding="utf-8",
            )
            second = mod.init_userdata(home, force=False)
            self.assertEqual(second["favourites.xml"], "kept")
            self.assertIn("Custom", (userdata / "favourites.xml").read_text(encoding="utf-8"))

            # Com --force sobrescreve
            third = mod.init_userdata(home, force=True)
            self.assertEqual(third["favourites.xml"], "written")
            self.assertNotIn("Custom", (userdata / "favourites.xml").read_text(encoding="utf-8"))

    def test_start_linuxtv_unsets_software_gl_and_display(self) -> None:
        text = START_SCRIPT.read_text(encoding="utf-8")
        self.assertIn("unset LIBGL_ALWAYS_SOFTWARE", text)
        self.assertIn("unset DISPLAY", text)
        self.assertIn("unset KODI_HOME", text)
        self.assertNotIn("export KODI_HOME=", text)
        self.assertIn("pgrep -x Xorg", text)
        self.assertIn("/run/btv-session-mode", text)
        self.assertIn("/usr/local/bin/btv-linuxtv-init", text)

    def test_ir_daemon_skips_mouse_in_linuxtv_mode(self) -> None:
        src = IR_SCRIPT.read_text(encoding="utf-8")
        tree = ast.parse(src, filename=str(IR_SCRIPT))
        fn_node = next(
            node
            for node in tree.body
            if isinstance(node, ast.FunctionDef) and node.name == "is_linuxtv_mode"
        )
        ns = {"SESSION_MODE_FILE": "/nonexistent/btv-session-mode"}
        mod_ast = ast.Module(body=[fn_node], type_ignores=[])
        ast.fix_missing_locations(mod_ast)
        exec(compile(mod_ast, str(IR_SCRIPT), "exec"), ns)
        is_linuxtv_mode = ns["is_linuxtv_mode"]

        with tempfile.TemporaryDirectory() as tmp:
            mode_file = Path(tmp) / "btv-session-mode"
            self.assertFalse(is_linuxtv_mode(str(mode_file)))
            mode_file.write_text("desktop\n", encoding="utf-8")
            self.assertFalse(is_linuxtv_mode(str(mode_file)))
            mode_file.write_text("linuxtv\n", encoding="utf-8")
            self.assertTrue(is_linuxtv_mode(str(mode_file)))
            mode_file.write_text("  LINUXTV  \n", encoding="utf-8")
            self.assertTrue(is_linuxtv_mode(str(mode_file)))

        self.assertIn("if is_linuxtv_mode():", src)

    def test_app_menu_and_desktop_entry_include_linuxtv(self) -> None:
        proc = subprocess.run(
            [sys.executable, str(APP_MENU_SCRIPT), "--dump-menu"],
            capture_output=True,
            text=True,
            check=True,
        )
        data = json.loads(proc.stdout)
        entries = []
        for cat in data["categories"]:
            entries.extend(cat["items"])
        self.assertTrue(
            any(
                item["cmd"] == ["/usr/local/bin/btv-mode-switch", "linuxtv"]
                for item in entries
            )
        )
        desktop_txt = LINUXTV_DESKTOP.read_text(encoding="utf-8")
        self.assertIn("Name=LinuxTV\n", desktop_txt)
        self.assertIn("Exec=/usr/local/bin/btv-mode-switch linuxtv\n", desktop_txt)
        self.assertIn("Icon=/usr/share/pixmaps/nura_linuxtv.svg\n", desktop_txt)

        hub_txt = WEB_HUB_SCRIPT.read_text(encoding="utf-8")
        self.assertIn('op == "mode_linuxtv"', hub_txt)
        self.assertIn('op == "mode_desktop"', hub_txt)

    def test_web_hub_action_switches_linuxtv_and_desktop(self) -> None:
        import http.client
        import threading
        from unittest import mock

        btv_web_hub = load_module("btv_web_hub_linuxtv", WEB_HUB_SCRIPT)
        server = btv_web_hub.ReusableServer(("127.0.0.1", 0), btv_web_hub.HubHandler)
        port = server.server_address[1]
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            with mock.patch.object(btv_web_hub.subprocess, "Popen") as popen_mock:
                for op, expected_arg in (("mode_linuxtv", "linuxtv"), ("mode_desktop", "desktop")):
                    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=3)
                    conn.request(
                        "POST",
                        "/action",
                        body=f"token={btv_web_hub.CSRF_TOKEN}&op={op}",
                        headers={"Content-Type": "application/x-www-form-urlencoded"},
                    )
                    resp = conn.getresponse()
                    resp.read()
                    conn.close()
                    self.assertEqual(resp.status, 303)
                    self.assertEqual(
                        popen_mock.call_args.args[0],
                        ["/usr/local/bin/btv-mode-switch", expected_arg],
                    )
        finally:
            server.shutdown()
            server.server_close()


if __name__ == "__main__":
    unittest.main()
