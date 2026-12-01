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
SETUP_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "btv-linuxtv-setup"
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
            SETUP_SCRIPT,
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
        for py_script in (INIT_SCRIPT, SETUP_SCRIPT):
            self.assertTrue(
                py_script.read_text(encoding="utf-8").startswith("#!/usr/bin/env python3\n"),
                f"Shebang python3 ausente em {py_script}",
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
                {
                    "advancedsettings.xml",
                    "favourites.xml",
                    "sources.xml",
                    "keymaps/btv_remote.xml",
                    "inputstream.adaptive/settings.xml",
                    "plugin.video.youtube/settings.xml",
                    "guisettings",
                    "addons_db",
                },
            )
            self.assertEqual(first["advancedsettings.xml"], "written")
            self.assertEqual(first["favourites.xml"], "written")
            self.assertEqual(first["sources.xml"], "written")
            self.assertEqual(first["keymaps/btv_remote.xml"], "written")
            self.assertEqual(first["inputstream.adaptive/settings.xml"], "written")
            self.assertEqual(first["plugin.video.youtube/settings.xml"], "written")
            self.assertEqual(first["guisettings"], "removed_stub")
            self.assertFalse(stale_gui.exists())
            self.assertTrue((home / ".kodi" / "cdm").is_dir())
            self.assertTrue((home / "Videos").is_dir())
            self.assertTrue((home / "Music").is_dir())

            for name in ("advancedsettings.xml", "favourites.xml", "sources.xml"):
                ET.parse(userdata / name)
            km_root = ET.parse(userdata / "keymaps" / "btv_remote.xml").getroot()
            self.assertEqual(km_root.findtext("./global/keyboard/power"), "noop")
            self.assertEqual(km_root.findtext("./global/remote/power"), "noop")
            ia_root = ET.parse(userdata / "addon_data" / "inputstream.adaptive" / "settings.xml").getroot()
            ia_settings = {el.attrib["id"]: el.text for el in ia_root.findall("./setting")}
            self.assertEqual(ia_settings["adaptivestream.res.max"], "720p")
            self.assertEqual(ia_settings["adaptivestream.res.secure.max"], "720p")
            self.assertEqual(ia_settings["DECRYPTERPATH"], "special://home/cdm")

            yt_root = ET.parse(userdata / "addon_data" / "plugin.video.youtube" / "settings.xml").getroot()
            yt_settings = {el.attrib["id"]: el.text for el in yt_root.findall("./setting")}
            self.assertEqual(yt_settings["kodion.setup_wizard"], "false")

            adv = ET.parse(userdata / "advancedsettings.xml").getroot()
            self.assertEqual(adv.findtext("./cache/memorysize"), "20971520")
            self.assertEqual(adv.findtext("./gui/algorithmdirtyregions"), "3")

            fav = ET.parse(userdata / "favourites.xml").getroot()
            fav_texts = [el.text for el in fav.findall("./favourite")]
            self.assertEqual(fav_texts[0], "Quit()")
            self.assertTrue(any("slyguy.disney.plus" in t for t in fav_texts))
            self.assertTrue(any("plugin.video.netflix" in t for t in fav_texts))

            src_txt = (userdata / "sources.xml").read_text(encoding="utf-8")
            self.assertIn("https://slyguy.uk/", src_txt)
            self.assertIn("https://castagnait.github.io/repository.castagnait/", src_txt)

            # Legado >Quit< deve ser corrigido automaticamente
            (userdata / "favourites.xml").write_text(
                '<favourites><favourite name="Old">Quit</favourite></favourites>\n',
                encoding="utf-8",
            )
            upgraded = mod.init_userdata(home, force=False)
            self.assertEqual(upgraded["favourites.xml"], "written")
            self.assertIn("Quit()", (userdata / "favourites.xml").read_text(encoding="utf-8"))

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

    def test_patch_guisettings_and_sync_addons_db(self) -> None:
        import sqlite3

        mod = load_module("btv_linuxtv_init", INIT_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp) / "box"
            userdata = home / ".kodi" / "userdata"
            db_dir = userdata / "Database"
            addons_dir = home / ".kodi" / "addons"
            db_dir.mkdir(parents=True)
            for aid in ("resource.language.pt_br", "slyguy.disney.plus"):
                (addons_dir / aid).mkdir(parents=True)
                (addons_dir / aid / "addon.xml").write_text(f'<addon id="{aid}" version="1.0.0"/>\n', encoding="utf-8")

            gui_xml = (
                '<settings version="2">\n'
                '  <setting id="addons.unknownsources" default="true">false</setting>\n'
                '  <setting id="lookandfeel.enablerssfeeds" default="true">true</setting>\n'
                '  <setting id="locale.language" default="true">resource.language.en_gb</setting>\n'
                '  <setting id="videoplayer.useprimedecoder" default="true">false</setting>\n'
                '  <setting id="videoplayer.useprimedecoderforhw" default="true">false</setting>\n'
                '  <setting id="services.webserver" default="true">false</setting>\n'
                '  <setting id="services.webserverport" default="true">8080</setting>\n'
                '  <setting id="services.webserverauthentication" default="true">true</setting>\n'
                '  <setting id="services.esenabled" default="true">false</setting>\n'
                f'  <!-- {"x" * 4096} -->\n'
                '</settings>\n'
            )
            (userdata / "guisettings.xml").write_text(gui_xml, encoding="utf-8")

            db_path = db_dir / "Addons33.db"
            con = sqlite3.connect(str(db_path))
            con.execute(
                "CREATE TABLE installed (id INTEGER PRIMARY KEY, addonID TEXT, enabled BOOLEAN, installDate TEXT, lastUpdated TEXT, lastUsed TEXT, origin TEXT NOT NULL DEFAULT '', disabledReason INTEGER NOT NULL DEFAULT 0)"
            )
            con.execute(
                "INSERT INTO installed (addonID, enabled, installDate, lastUpdated, lastUsed, origin, disabledReason) VALUES ('resource.language.pt_br', 0, '', '', '', '', 1)"
            )
            con.commit()
            con.close()

            res = mod.init_userdata(home, force=False)
            self.assertEqual(res["guisettings"], "patched")
            self.assertIn("enabled(", res["addons_db"])

            patched_root = ET.parse(userdata / "guisettings.xml").getroot()
            vals = {el.attrib["id"]: el.text for el in patched_root.findall("./setting")}
            self.assertEqual(vals["addons.unknownsources"], "true")
            self.assertEqual(vals["locale.language"], "resource.language.pt_br")
            self.assertEqual(vals["services.webserverport"], "8085")
            self.assertEqual(vals["services.webserverauthentication"], "false")
            self.assertEqual(vals["videoplayer.useprimedecoder"], "true")

            con = sqlite3.connect(str(db_path))
            rows = dict(con.execute("SELECT addonID, enabled FROM installed").fetchall())
            con.close()
            self.assertEqual(rows["resource.language.pt_br"], 1)
            self.assertEqual(rows["slyguy.disney.plus"], 1)

    def test_start_linuxtv_unsets_software_gl_and_display(self) -> None:
        text = START_SCRIPT.read_text(encoding="utf-8")
        self.assertIn("unset LIBGL_ALWAYS_SOFTWARE", text)
        self.assertIn("unset DISPLAY", text)
        self.assertIn("unset KODI_HOME", text)
        self.assertNotIn("export KODI_HOME=", text)
        self.assertIn("libbtv-wvcompat.so", text)
        self.assertIn("LIBGCC_SO", text)
        self.assertIn("/usr/lib/libgcc_s.so.1", text)
        self.assertIn("unset LD_PRELOAD", text)
        self.assertLess(text.find("export LD_PRELOAD="), text.find("unset LD_PRELOAD"))
        self.assertIn("pgrep -x Xorg", text)
        self.assertIn("/run/btv-session-mode", text)
        self.assertIn("/usr/local/bin/btv-linuxtv-init", text)

        sw_txt = SWITCH_SCRIPT.read_text(encoding="utf-8")
        self.assertIn("pgrep -x xinit", sw_txt)
        self.assertIn("pgrep -x startx", sw_txt)

    def test_linuxtv_setup_shims_and_c_compat(self) -> None:
        setup_mod = load_module("btv_linuxtv_setup", SETUP_SCRIPT)
        self.assertIn("int fcntl64(int fd, int cmd", setup_mod.WV_COMPAT_C)
        self.assertIn("slyguy.disney.plus", setup_mod.DEFAULT_ADDONS)
        self.assertIn("plugin.video.netflix", setup_mod.DEFAULT_ADDONS)
        self.assertIn("plugin.video.amazon-test", setup_mod.DEFAULT_ADDONS)
        sandmann = [u for name, u, _ in setup_mod.REPO_SOURCES if name == "sandmann79"][0]
        self.assertIn("packages-py3", sandmann)
        with tempfile.TemporaryDirectory() as tmp:
            addons_dir = Path(tmp) / "addons"
            addons_dir.mkdir(parents=True)
            created = setup_mod.ensure_system_python_shims(addons_dir)
            self.assertEqual(set(created), {"script.module.pycryptodome", "script.module.pil"})
            for aid in created:
                root = ET.parse(addons_dir / aid / "addon.xml").getroot()
                self.assertEqual(root.attrib["id"], aid)
            lib_src = Path(tmp) / "lib_addons"
            lib_src.mkdir()
            link_dst = Path(tmp) / "bin_addons"
            try:
                st1 = setup_mod.ensure_xbmcbinaddons_symlink(dst=link_dst, src=lib_src)
                self.assertEqual(st1, "linked")
                self.assertTrue(link_dst.is_symlink())
                self.assertEqual(link_dst.resolve(), lib_src.resolve())
                st2 = setup_mod.ensure_xbmcbinaddons_symlink(dst=link_dst, src=lib_src)
                self.assertEqual(st2, "ok")
            except OSError:
                pass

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

    def test_sync_extlinux_boot_menu_modern_legacy_and_malformed(self) -> None:
        mod = load_module("btv_linuxtv_init_ext", INIT_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            p_modern = Path(tmp) / "modern_extlinux.conf"
            p_legacy = Path(tmp) / "legacy_extlinux.conf"
            p_bad = Path(tmp) / "bad_extlinux.conf"
            default_mode = Path(tmp) / "default-mode"

            p_modern.write_text(
                "MENU TITLE AlpineBox / LinuxTV Boot Menu\n"
                "PROMPT 1\n"
                "TIMEOUT 50\n"
                "DEFAULT AlpineBox_Desktop\n\n"
                "LABEL AlpineBox_Desktop\n"
                "\tMENU LABEL AlpineBox Desktop (E16 + Hub)\n"
                "\tkernel /vmlinuz\n"
                "\tfdt /rk322x-box-btv.dtb\n"
                "\tinitrd /initramfs\n"
                "\tappend root=UUID=abc-123 rw video=HDMI-A-1:1280x720@60e fbcon=map:0 btv.mode=desktop\n\n"
                "LABEL LinuxTV_Kodi\n"
                "\tMENU LABEL LinuxTV (Kodi GBM + Mali-400)\n"
                "\tkernel /vmlinuz\n"
                "\tfdt /rk322x-box-btv.dtb\n"
                "\tinitrd /initramfs\n"
                "\tappend root=UUID=abc-123 rw video=HDMI-A-1:1280x720@60e fbcon=map:0 btv.mode=linuxtv\n",
                encoding="utf-8",
                newline="\n",
            )
            res = mod.sync_extlinux_boot_menu([p_modern], cma_mb=128, include_linuxtv=True)
            self.assertEqual(res[str(p_modern)], "updated")
            txt = p_modern.read_text(encoding="utf-8")
            self.assertIn("fdt /rk322x-box-btv.dtb", txt)
            self.assertIn("video=HDMI-A-1:1280x720@60e cma=128M fbcon=map:0 btv.mode=desktop", txt)
            self.assertIn("video=HDMI-A-1:1280x720@60e cma=128M fbcon=map:0 btv.mode=linuxtv", txt)
            self.assertEqual(mod.sync_extlinux_boot_menu([p_modern], cma_mb=128)[str(p_modern)], "unchanged")
            self.assertEqual(mod.sync_extlinux_boot_menu([p_modern], cma_mb=64)[str(p_modern)], "updated")
            self.assertIn("cma=64M", p_modern.read_text(encoding="utf-8"))
            self.assertNotIn("cma=128M", p_modern.read_text(encoding="utf-8"))

            default_mode.write_text("linuxtv\n", encoding="utf-8", newline="\n")
            p_legacy.write_text(
                "timeout 1\n"
                "default AlpineBox\n\n"
                "label AlpineBox\n"
                "\tkernel /vmlinuz\n"
                "\tfdt /rk322x-box.dtb\n"
                "\tinitrd /initramfs\n"
                "\tappend root=UUID=leg-999 rw video=HDMI-A-1:e fbcon=map:0\n\n"
                "label AlpineBox_Fallback\n"
                "\tkernel /vmlinuz\n"
                "\tfdt /rk3229-xms6.dtb\n"
                "\tinitrd /initramfs\n"
                "\tappend root=UUID=leg-999 rw video=HDMI-A-1:e fbcon=map:0\n",
                encoding="utf-8",
                newline="\n",
            )
            res_leg = mod.sync_extlinux_boot_menu(
                [p_legacy], cma_mb=128, include_linuxtv=True, default_mode_file=default_mode
            )
            self.assertEqual(res_leg[str(p_legacy)], "updated")
            leg_txt = p_legacy.read_text(encoding="utf-8")
            self.assertIn("DEFAULT LinuxTV_Kodi\n", leg_txt)
            self.assertIn("LABEL AlpineBox_Desktop\n", leg_txt)
            self.assertIn("LABEL LinuxTV_Kodi\n", leg_txt)
            self.assertIn("LABEL AlpineBox_Recovery\n", leg_txt)
            self.assertIn("\tfdt /rk3229-xms6.dtb\n", leg_txt)
            self.assertIn("root=UUID=leg-999 rw video=HDMI-A-1:e cma=128M fbcon=map:0 btv.mode=linuxtv", leg_txt)

            bad_orig = "# broken empty file\nhello world\n"
            p_bad.write_text(bad_orig, encoding="utf-8", newline="\n")
            res_bad = mod.sync_extlinux_boot_menu([p_bad], cma_mb=128)
            self.assertEqual(res_bad[str(p_bad)], "skipped_unparseable")
            self.assertEqual(p_bad.read_text(encoding="utf-8"), bad_orig)

    def test_linuxtv_setup_ensure_only_fast_path(self) -> None:
        from unittest import mock

        setup_mod = load_module("btv_linuxtv_setup_fast", SETUP_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            home_dir = root / "home" / "box"
            cdm_so = home_dir / ".kodi" / "cdm" / "libwidevinecdm.so"
            cdm_so.parent.mkdir(parents=True)
            cdm_so.write_bytes(b"ELF")
            shim_so = root / "libbtv-wvcompat.so"
            shim_so.write_bytes(b"ELF")
            addons_dir = home_dir / ".kodi" / "addons"
            for aid in (*setup_mod.DEFAULT_ADDONS, *setup_mod.REQUIRED_SYSTEM_SHIMS):
                (addons_dir / aid).mkdir(parents=True)

            with mock.patch.object(setup_mod, "WV_COMPAT_SO", shim_so), \
                 mock.patch.object(setup_mod, "ensure_xbmcbinaddons_symlink", return_value="ok"), \
                 mock.patch.object(setup_mod, "verify_widevine_dlopen", return_value="CDM_VER=4.10.2662.3|INIT_4=0") as v_mock, \
                 mock.patch.object(setup_mod, "fetch_bytes", side_effect=AssertionError("no network in --ensure-only")), \
                 mock.patch.object(setup_mod.subprocess, "run") as run_mock:
                rc = setup_mod.main(["--ensure-only", "--home", str(home_dir)])
            self.assertEqual(rc, 0)
            v_mock.assert_called_once_with(cdm_so)
            for call in run_mock.call_args_list:
                self.assertIn("btv-linuxtv-init", str(call))

    def test_load_kodi_sources_reads_json_override_and_matches_sources_toml(self) -> None:
        import json
        import tomllib

        setup_mod = load_module("btv_linuxtv_setup_sources", SETUP_SCRIPT)

        # Fallback padrao quando arquivo nao existe
        wv_mod, wv_base, repos, fallbacks = setup_mod.load_kodi_sources(Path("/nonexistent/btv_sources.json"))
        self.assertEqual(wv_mod, setup_mod.SLYGUY_MODULES_URL)
        self.assertEqual(wv_base, setup_mod.SLYGUY_WV_BASE)
        self.assertEqual(repos, setup_mod.REPO_SOURCES)
        self.assertEqual(fallbacks, setup_mod.DIRECT_ZIP_FALLBACKS)

        # Consistencia 1:1 entre [kodi] em sources.toml e os defaults de btv-linuxtv-setup
        sources_toml = tomllib.loads((REPO_ROOT / "sources.toml").read_text(encoding="utf-8"))
        kodi = sources_toml["kodi"]
        self.assertEqual(kodi["widevine_modules_url"], setup_mod.SLYGUY_MODULES_URL)
        self.assertEqual(kodi["widevine_base_url"], setup_mod.SLYGUY_WV_BASE)
        toml_repos = tuple((r["id"], r["xml_url"], r["datadir"]) for r in kodi["repos"])
        self.assertEqual(toml_repos, setup_mod.REPO_SOURCES)
        toml_fallbacks = {
            r["zip_fallback_id"]: r["zip_fallback_url"]
            for r in kodi["repos"]
            if r.get("zip_fallback_id") and r.get("zip_fallback_url")
        }
        self.assertEqual(toml_fallbacks, setup_mod.DIRECT_ZIP_FALLBACKS)

        # Override via JSON customizado
        with tempfile.TemporaryDirectory() as tmp:
            override_p = Path(tmp) / "sources.json"
            override_p.write_text(
                json.dumps(
                    {
                        "kodi": {
                            "widevine_modules_url": "https://example.invalid/modules.json.gz",
                            "widevine_base_url": "https://example.invalid/wv/",
                            "repos": [
                                {
                                    "id": "custom_repo",
                                    "xml_url": "https://example.invalid/addons.xml",
                                    "datadir": "https://example.invalid/data/",
                                    "zip_fallback_id": "repository.custom",
                                    "zip_fallback_url": "https://example.invalid/custom.zip",
                                }
                            ],
                        }
                    }
                ),
                encoding="utf-8",
                newline="\n",
            )
            ov_mod, ov_base, ov_repos, ov_fb = setup_mod.load_kodi_sources(override_p)
            self.assertEqual(ov_mod, "https://example.invalid/modules.json.gz")
            self.assertEqual(ov_base, "https://example.invalid/wv/")
            self.assertEqual(
                ov_repos,
                (("custom_repo", "https://example.invalid/addons.xml", "https://example.invalid/data/"),),
            )
            self.assertEqual(ov_fb["repository.custom"], "https://example.invalid/custom.zip")


if __name__ == "__main__":
    unittest.main()
