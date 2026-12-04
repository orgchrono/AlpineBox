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
INIT_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "linuxtv-init"
SETUP_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "linuxtv-setup"
START_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "start-linuxtv"
SWITCH_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "mode-switch"
DESKTOP_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "start-desktop"
IR_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "ir-mouse-daemon"
APP_MENU_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "app-menu"
WEB_HUB_SCRIPT = REPO_ROOT / "assets" / "usr-local-bin" / "web-hub"
LINUXTV_PROFILE = REPO_ROOT / "profiles" / "linuxtv.toml"
LINUXTV_DESKTOP = REPO_ROOT / "assets" / "desktop" / "desktop-entries" / "12-linuxbox-linuxtv.desktop"
LINUXTV_ICON = REPO_ROOT / "assets" / "desktop" / "icons" / "linuxbox_linuxtv.svg"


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
        mod = load_module("linuxbox_linuxtv_init", INIT_SCRIPT)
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
                    "keymaps/linuxbox_remote.xml",
                    "inputstream.adaptive/settings.xml",
                    "plugin.video.youtube/settings.xml",
                    "skin",
                    "estuary_settings",
                    "slyguy_settings",
                    "netflix_settings",
                    "youtube_settings",
                    "amazon_settings",
                    "guisettings",
                    "accounts_addon",
                    "ytfree_addon",
                    "addons_db",
                },
            )
            self.assertEqual(first["advancedsettings.xml"], "written")
            self.assertEqual(first["favourites.xml"], "written")
            self.assertEqual(first["sources.xml"], "written")
            self.assertEqual(first["keymaps/linuxbox_remote.xml"], "written")
            self.assertEqual(first["inputstream.adaptive/settings.xml"], "written")
            self.assertEqual(first["plugin.video.youtube/settings.xml"], "written")
            self.assertEqual(first["estuary_settings"], "written")
            self.assertEqual(first["slyguy_settings"], "absent")
            self.assertEqual(first["netflix_settings"], "absent")
            self.assertEqual(first["youtube_settings"], "kept")
            self.assertEqual(first["amazon_settings"], "absent")
            self.assertEqual(first["guisettings"], "removed_stub")
            self.assertFalse(stale_gui.exists())
            self.assertTrue((home / ".kodi" / "cdm").is_dir())
            self.assertTrue((home / "Videos").is_dir())
            self.assertTrue((home / "Music").is_dir())

            for name in ("advancedsettings.xml", "favourites.xml", "sources.xml"):
                ET.parse(userdata / name)
            km_root = ET.parse(userdata / "keymaps" / "linuxbox_remote.xml").getroot()
            self.assertEqual(km_root.findtext("./global/keyboard/power"), "noop")
            self.assertEqual(km_root.findtext("./global/remote/power"), "noop")
            self.assertEqual(km_root.findtext("./global/keyboard/home"), "ActivateWindow(Home)")
            self.assertEqual(km_root.findtext("./global/keyboard/browser_back"), "Back")
            self.assertEqual(km_root.findtext("./global/keyboard/config"), "noop")
            self.assertEqual(km_root.findtext("./global/keyboard/tv"), "noop")
            self.assertEqual(km_root.findtext("./global/keyboard/video"), "noop")
            self.assertEqual(km_root.findtext("./global/keyboard/f7"), "ActivateWindow(Settings)")
            self.assertEqual(km_root.findtext("./global/keyboard/info"), "Info")
            self.assertEqual(km_root.findtext("./FullscreenVideo/keyboard/menu"), "OSD")
            self.assertEqual(km_root.findtext("./FullscreenVideo/keyboard/back"), "Stop")
            self.assertEqual(km_root.findtext("./FullscreenVideo/remote/back"), "Stop")
            self.assertEqual(km_root.findtext("./FullscreenLiveTV/keyboard/back"), "Stop")
            self.assertEqual(km_root.findtext("./VideoOSD/keyboard/back"), "Close")
            self.assertEqual(km_root.findtext("./Home/keyboard/menu"), "ActivateWindow(ShutdownMenu)")
            self.assertEqual(km_root.findtext("./FullscreenVideo/keyboard/info"), "PlayerProcessInfo")
            self.assertEqual(km_root.findtext("./VirtualKeyboard/keyboard/backspace"), "BackSpace")
            self.assertEqual(km_root.findtext("./NumericInput/keyboard/backspace"), "BackSpace")
            self.assertIsNone(km_root.find("./global/keyboard/back"))
            self.assertEqual(km_root.findtext("./global/remote/back"), "Back")

            # Legado linuxbox_remote.xml sem VirtualKeyboard/tv noop ou sem VideoOSD/Stop deve atualizar automaticamente
            (userdata / "keymaps" / "linuxbox_remote.xml").write_text(
                "<keymap><global><keyboard><home>ActivateWindow(Home)</home><back>Back</back></keyboard></global></keymap>\n",
                encoding="utf-8",
            )
            km_upgraded = mod.init_userdata(home, force=False)
            self.assertEqual(km_upgraded["keymaps/linuxbox_remote.xml"], "written")
            km_after = ET.parse(userdata / "keymaps" / "linuxbox_remote.xml").getroot()
            self.assertIsNone(km_after.find("./global/keyboard/back"))
            self.assertEqual(km_after.findtext("./global/keyboard/tv"), "noop")
            self.assertEqual(km_after.findtext("./FullscreenVideo/keyboard/back"), "Stop")
            self.assertEqual(km_after.findtext("./VideoOSD/keyboard/back"), "Close")
            self.assertEqual(km_after.findtext("./global/remote/back"), "Back")
            self.assertEqual(km_after.findtext("./VirtualKeyboard/keyboard/backspace"), "BackSpace")
            self.assertEqual(km_after.findtext("./NumericInput/keyboard/backspace"), "BackSpace")
            ia_root = ET.parse(userdata / "addon_data" / "inputstream.adaptive" / "settings.xml").getroot()
            ia_settings = {el.attrib["id"]: el.text for el in ia_root.findall("./setting")}
            self.assertEqual(ia_settings["adaptivestream.res.max"], "1080p")
            self.assertEqual(ia_settings["adaptivestream.res.secure.max"], "1080p")
            self.assertEqual(ia_settings["DECRYPTERPATH"], "special://home/cdm")

            # Legado 720p em inputstream.adaptive deve atualizar para 1080p automaticamente
            (userdata / "addon_data" / "inputstream.adaptive" / "settings.xml").write_text(
                '<settings version="2"><setting id="adaptivestream.res.max" default="false">720p</setting></settings>\n',
                encoding="utf-8",
            )
            ia_upgraded = mod.init_userdata(home, force=False)
            self.assertEqual(ia_upgraded["inputstream.adaptive/settings.xml"], "written")

            yt_root = ET.parse(userdata / "addon_data" / "plugin.video.youtube" / "settings.xml").getroot()
            yt_settings = {el.attrib["id"]: el.text for el in yt_root.findall("./setting")}
            self.assertEqual(yt_settings["kodion.setup_wizard"], "false")
            self.assertEqual(yt_settings["kodion.thumbnail.size"], "5")
            self.assertEqual(yt_settings["kodion.fanart.selection"], "3")

            adv = ET.parse(userdata / "advancedsettings.xml").getroot()
            self.assertEqual(adv.findtext("./imageres"), "540")
            self.assertEqual(adv.findtext("./fanartres"), "720")
            self.assertEqual(adv.findtext("./cache/memorysize"), "41943040")
            self.assertEqual(adv.findtext("./cache/readfactor"), "7.0")
            self.assertEqual(adv.findtext("./cache/chunksize"), "262144")
            self.assertEqual(adv.findtext("./network/curlclienttimeout"), "20")
            self.assertEqual(adv.findtext("./network/curllowspeedtime"), "15")
            self.assertEqual(adv.findtext("./video/usetimeseeking"), "true")
            self.assertEqual(adv.findtext("./gui/algorithmdirtyregions"), "3")
            self.assertEqual(adv.findtext("./gui/smartredraw"), "true")
            self.assertEqual(adv.findtext("./gui/nofliptimeout"), "1000")
            self.assertEqual(adv.findtext("./splash"), "false")

            # Legacy 720/1080/31457280/splash=true or algorithmdirtyregions=1 upgrades automatically
            (userdata / "advancedsettings.xml").write_text(
                "<advancedsettings><imageres>720</imageres><fanartres>1080</fanartres><cache><memorysize>31457280</memorysize></cache><gui><algorithmdirtyregions>1</algorithmdirtyregions></gui><splash>true</splash></advancedsettings>\n",
                encoding="utf-8",
            )
            adv_upgraded = mod.init_userdata(home, force=False)
            self.assertEqual(adv_upgraded["advancedsettings.xml"], "written")
            adv_after = ET.parse(userdata / "advancedsettings.xml").getroot()
            self.assertEqual(adv_after.findtext("./imageres"), "540")
            self.assertEqual(adv_after.findtext("./fanartres"), "720")
            self.assertEqual(adv_after.findtext("./cache/memorysize"), "41943040")
            self.assertEqual(adv_after.findtext("./cache/chunksize"), "262144")
            self.assertEqual(adv_after.findtext("./gui/algorithmdirtyregions"), "3")
            self.assertEqual(adv_after.findtext("./gui/smartredraw"), "true")
            self.assertEqual(adv_after.findtext("./gui/nofliptimeout"), "1000")
            self.assertEqual(adv_after.findtext("./splash"), "false")

            fav = ET.parse(userdata / "favourites.xml").getroot()
            fav_texts = [el.text for el in fav.findall("./favourite")]
            self.assertNotIn("Quit()", fav_texts)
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
            self.assertNotIn(">Quit<", (userdata / "favourites.xml").read_text(encoding="utf-8"))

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

    def test_build_favourites_resolves_real_addon_icons(self) -> None:
        mod = load_module("btv_linuxtv_init", INIT_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp) / "box"
            addons = home / ".kodi" / "addons"

            nf_dir = addons / "plugin.video.netflix"
            (nf_dir / "resources" / "media").mkdir(parents=True)
            (nf_dir / "resources" / "media" / "icon.png").write_bytes(b"png")
            (nf_dir / "addon.xml").write_text(
                '<addon id="plugin.video.netflix"><extension point="xbmc.addon.metadata"><assets><icon>resources/media/icon.png</icon></assets></extension></addon>\n',
                encoding="utf-8",
            )

            dp_dir = addons / "slyguy.disney.plus"
            dp_dir.mkdir(parents=True)
            (dp_dir / "icon.png").write_bytes(b"png")
            (dp_dir / "addon.xml").write_text(
                '<addon id="slyguy.disney.plus"><extension point="xbmc.addon.metadata"><assets><icon>icon.png</icon></assets></extension></addon>\n',
                encoding="utf-8",
            )

            fav_xml = mod.build_favourites_xml(home)
            root = ET.fromstring(fav_xml)
            thumbs = {el.attrib.get("name"): el.attrib.get("thumb", "") for el in root.findall("./favourite")}
            self.assertTrue(thumbs["Netflix"].endswith("/plugin.video.netflix/resources/media/icon.png"))
            self.assertTrue(thumbs["Disney+"].endswith("/slyguy.disney.plus/icon.png"))
            self.assertNotIn("Quit()", fav_xml)

    def test_sync_linuxbox_skin_and_slyguy_and_guisettings(self) -> None:
        import sqlite3

        mod = load_module("linuxbox_linuxtv_init", INIT_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            root_dir = Path(tmp)
            home = root_dir / "box"
            base_skin = root_dir / "skin.estuary"
            (base_skin / "colors").mkdir(parents=True)
            (base_skin / "xml").mkdir(parents=True)
            (base_skin / "media").mkdir(parents=True)
            (base_skin / "media" / "pixel.png").write_bytes(b"png")

            (base_skin / "addon.xml").write_text(
                '<?xml version="1.0" encoding="UTF-8"?>\n'
                '<addon id="skin.estuary" version="4.0.0" name="Estuary" provider-name="team">'
                '<requires><import addon="xbmc.gui" version="5.17.0"/></requires>'
                '<extension point="xbmc.gui.skin" debugging="false"><res width="1920" height="1080" aspect="16:9" default="true" folder="xml"/></extension>'
                '</addon>\n',
                encoding="utf-8",
            )
            (base_skin / "colors" / "defaults.xml").write_text("<colors><color name=\"background\">FF000000</color></colors>\n", encoding="utf-8")
            (base_skin / "xml" / "Variables.xml").write_text("<includes><variable name=\"Foo\"><value>1</value></variable></includes>\n", encoding="utf-8")
            (base_skin / "xml" / "MyVideoNav.xml").write_text(
                "<window><defaultcontrol always=\"true\">50</defaultcontrol><views>50,51,52,53,54,55,500,501,502</views></window>\n",
                encoding="utf-8",
            )
            (base_skin / "xml" / "View_54_InfoWall.xml").write_text(
                '<includes><include name="InfoWallEpisodeLayout"><definition><control type="image"><aspectratio>scale</aspectratio><texture>$VAR[InfoWallThumbVar]</texture></control></definition></include>'
                '<include name="View_54_InfoWall"><control type="panel" id="54"><scrolltime tween="cubic" easing="out">500</scrolltime><visible>Container.Content(movies)</visible></control></include></includes>\n',
                encoding="utf-8",
            )
            (base_skin / "xml" / "Includes_Home.xml").write_text(
                '<includes><include name="WidgetListCommon"><scrolltime tween="cubic" easing="out">500</scrolltime></include></includes>\n',
                encoding="utf-8",
            )
            (base_skin / "xml" / "VideoOSD.xml").write_text(
                '<window><controls><animation effect="fade" start="0" end="100" time="300"/></controls></window>\n',
                encoding="utf-8",
            )
            (base_skin / "xml" / "DialogSeekBar.xml").write_text(
                '<window><controls>'
                '<animation effect="fade" start="0" end="100" time="300" delay="250">Visible</animation>'
                '<control type="image"><texture flipy="true">frame/osdfade.png</texture></control>'
                '<control type="image"><texture>dialogs/dialog-bg-nobo.png</texture></control>'
                '<control type="progress"><height>16</height></control>'
                '</controls></window>\n',
                encoding="utf-8",
            )
            (base_skin / "xml" / "DialogConfirm.xml").write_text(
                '<window><controls><control type="group"><width>915</width><height>400</height><control type="textbox" id="9"/></control></controls></window>\n',
                encoding="utf-8",
            )
            (base_skin / "xml" / "DialogButtonMenu.xml").write_text(
                '<window><controls><control type="list" id="9000"><content><item><label>Power off</label><onclick>Powerdown()</onclick></item></content></control></controls></window>\n',
                encoding="utf-8",
            )
            (base_skin / "xml" / "View_500_Wall.xml").write_text("<includes/>\n", encoding="utf-8")
            (base_skin / "xml" / "Home.xml").write_text("<window><defaultcontrol>9000</defaultcontrol></window>\n", encoding="utf-8")

            userdata = home / ".kodi" / "userdata"
            db_dir = userdata / "Database"
            sly_dir = userdata / "addon_data" / "script.module.slyguy"
            addons_dir = home / ".kodi" / "addons"
            db_dir.mkdir(parents=True)
            sly_dir.mkdir(parents=True)
            for aid in ("resource.language.pt_br", "slyguy.disney.plus"):
                (addons_dir / aid).mkdir(parents=True)
                (addons_dir / aid / "addon.xml").write_text(f'<addon id="{aid}" version="1.0.0"/>\n', encoding="utf-8")

            sly_db = sly_dir / "settings.db"
            con = sqlite3.connect(str(sly_db))
            con.execute('CREATE TABLE "settings" ("addon_id" VARCHAR(255) NOT NULL, "key" VARCHAR(255) NOT NULL, "value" TEXT NOT NULL, PRIMARY KEY ("addon_id", "key"))')
            con.execute("INSERT INTO settings VALUES ('slyguy.disney.plus', 'userdata_access_token', '\"keep-secret-token\"')")
            con.execute("INSERT INTO settings VALUES ('script.module.slyguy', 'pagination_multiplier', '2')")
            con.commit()
            con.close()

            gui_xml = (
                '<settings version="2">\n'
                '  <setting id="addons.unknownsources" default="true">false</setting>\n'
                '  <setting id="lookandfeel.enablerssfeeds" default="true">true</setting>\n'
                '  <setting id="lookandfeel.skin" default="true">skin.estuary</setting>\n'
                '  <setting id="locale.language" default="true">resource.language.en_gb</setting>\n'
                '  <setting id="locale.country" default="true">USA (12h)</setting>\n'
                '  <setting id="audiooutput.audiodevice" default="true">PULSE:Default</setting>\n'
                '  <setting id="audiooutput.channels" default="true">2</setting>\n'
                '  <setting id="audiooutput.config" default="true">2</setting>\n'
                '  <setting id="audiooutput.samplerate" default="true">44100</setting>\n'
                '  <setting id="audiooutput.passthrough" default="true">true</setting>\n'
                '  <setting id="audiooutput.streamsilence" default="true">0</setting>\n'
                '  <setting id="audiooutput.guisoundmode" default="true">0</setting>\n'
                '  <setting id="videoscreen.limitguisize" default="false">720</setting>\n'
                '  <setting id="videoplayer.useprimedecoder" default="true">false</setting>\n'
                '  <setting id="videoplayer.useprimedecoderforhw" default="true">false</setting>\n'
                '  <setting id="videoplayer.useprimerenderer" default="true">1</setting>\n'
                '  <setting id="services.webserver" default="true">false</setting>\n'
                '  <setting id="services.webserverport" default="true">8080</setting>\n'
                '  <setting id="services.webserverauthentication" default="true">true</setting>\n'
                '  <setting id="services.esenabled" default="true">false</setting>\n'
                '  <viewstates><videofiles><viewmode>720896</viewmode></videofiles><videonavtitles><viewmode>131572</viewmode></videonavtitles><videonavmusicvideos><viewmode>65536</viewmode></videonavmusicvideos><videonavgenres><viewmode>65536</viewmode></videonavgenres></viewstates>\n'
                f'  <setting id="test.padding" default="true">{"x" * 4096}</setting>\n'
                '</settings>\n'
            )
            (userdata / "guisettings.xml").write_text(gui_xml, encoding="utf-8")

            drm_modes_1080 = root_dir / "drm_modes_1080.txt"
            drm_modes_1080.write_text("1920x1080\n1280x720\n720x480\n", encoding="utf-8")

            add_db = db_dir / "Addons33.db"
            con = sqlite3.connect(str(add_db))
            con.execute("CREATE TABLE installed (id INTEGER PRIMARY KEY, addonID TEXT, enabled BOOLEAN, installDate TEXT, lastUpdated TEXT, lastUsed TEXT, origin TEXT NOT NULL DEFAULT '', disabledReason INTEGER NOT NULL DEFAULT 0)")
            con.commit()
            con.close()

            missing_vpu = root_dir / "no_vpu_libs"
            res1 = mod.init_userdata(
                home,
                force=False,
                base_skin_dir=base_skin,
                vpu_lib_dir=missing_vpu,
                drm_modes_paths=[drm_modes_1080],
            )
            self.assertEqual(res1["skin"], "written")
            self.assertEqual(res1["accounts_addon"], "written")
            self.assertEqual(res1["ytfree_addon"], "written")
            self.assertEqual(res1["estuary_settings"], "written")
            self.assertEqual(res1["slyguy_settings"], "ok(ins=3,upd=1)")
            self.assertEqual(res1["netflix_settings"], "absent")
            self.assertEqual(res1["guisettings"], "patched")

            skin_dir = addons_dir / "skin.linuxbox"
            skin_addon = ET.parse(skin_dir / "addon.xml").getroot()
            self.assertEqual(skin_addon.attrib["id"], "skin.linuxbox")
            self.assertEqual(skin_addon.attrib["name"], "LinuxBox TV")
            self.assertEqual((skin_dir / ".linuxbox_skin_rev").read_text(encoding="utf-8").strip(), mod.LINUXBOX_SKIN_REV)

            for xml_rel in ("addon.xml", "colors/defaults.xml", "xml/Variables.xml", "xml/MyVideoNav.xml", "xml/View_54_InfoWall.xml", "xml/Includes_Home.xml", "xml/VideoOSD.xml", "xml/DialogSeekBar.xml", "xml/DialogConfirm.xml", "xml/DialogButtonMenu.xml", "xml/View_500_Wall.xml", "xml/Home.xml"):
                ET.parse(skin_dir / xml_rel)

            po_texts = {}
            for lang_code in ("resource.language.en_gb", "resource.language.pt_br", "resource.language.es_es"):
                po_path = skin_dir / "language" / lang_code / "strings.po"
                self.assertTrue(po_path.is_file(), f"Missing .po catalog: {po_path}")
                po_texts[lang_code] = po_path.read_text(encoding="utf-8")

            osd_txt = (skin_dir / "xml" / "VideoOSD.xml").read_text(encoding="utf-8")
            self.assertIn('time="180"', osd_txt)
            self.assertNotIn('time="300"', osd_txt)
            seek_txt = (skin_dir / "xml" / "DialogSeekBar.xml").read_text(encoding="utf-8")
            self.assertIn('colordiffuse="D805080E"', seek_txt)
            self.assertIn('<height>10</height>', seek_txt)
            self.assertNotIn('frame/osdfade.png', seek_txt)

            vars_txt = (skin_dir / "xml" / "Variables.xml").read_text(encoding="utf-8")
            self.assertIn("LinuxBoxCardThumbVar", vars_txt)
            self.assertIn("LinuxBoxIconThumbVar", vars_txt)
            self.assertIn("LinuxBoxCardSubVar", vars_txt)
            self.assertIn("LinuxBoxHeroMetaVar", vars_txt)
            # Re-applying on already patched Variables.xml does not duplicate variables
            self.assertEqual(mod._patch_estuary_variables_xml(vars_txt).count('name="LinuxBoxHeroMetaVar"'), 1)
            self.assertEqual(mod._patch_estuary_variables_xml(vars_txt).count('name="LinuxBoxIconThumbVar"'), 1)
            v54_txt = (skin_dir / "xml" / "View_54_InfoWall.xml").read_text(encoding="utf-8")
            self.assertIn("<aspectratio>keep</aspectratio>", v54_txt)
            self.assertNotIn("<aspectratio>scale</aspectratio>", v54_txt)
            vidnav_txt = (skin_dir / "xml" / "MyVideoNav.xml").read_text(encoding="utf-8")
            self.assertIn("<views>500,54,51,53,52,50,55,501,502</views>", vidnav_txt)
            self.assertIn("<defaultcontrol>500</defaultcontrol>", vidnav_txt)
            self.assertNotIn('<defaultcontrol always="true">', vidnav_txt)
            v500_txt = (skin_dir / "xml" / "View_500_Wall.xml").read_text(encoding="utf-8")
            self.assertIn("LinuxBoxStreamingCardLayout", v500_txt)
            self.assertIn("<viewtype label=\"31102\">list</viewtype>", v500_txt)
            self.assertIn("<aspectratio>keep</aspectratio>", v500_txt)
            self.assertIn("<aspectratio>scale</aspectratio>", v500_txt)
            self.assertIn("<colordiffuse>38FFFFFF</colordiffuse>", v500_txt)
            self.assertIn("Container.PluginName,pluto", v500_txt)
            self.assertIn("/addons/", v500_txt)
            self.assertIn("ListItem.Plot", v500_txt)
            self.assertIn("ListItem.Art(clearlogo)", v500_txt)
            self.assertIn("netflix_accent", v500_txt)
            self.assertNotIn("overlays/shadow.png", v500_txt)

            home_txt = (skin_dir / "xml" / "Home.xml").read_text(encoding="utf-8")
            self.assertIn("$VAR[LinuxBoxIconThumbVar]", home_txt)
            self.assertNotIn('content_path="plugin://', home_txt)
            self.assertNotIn("<content>plugin://", home_txt)
            self.assertNotIn("720p", home_txt)
            self.assertNotIn("WidgetListSquare", home_txt)
            self.assertNotIn("overlays/shadow.png", home_txt)
            for route in ("?_=brands", "?_=movies", "?_=series", "?_=originals", "?_=continue_watching", "?_=watchlist", "?_=search"):
                self.assertIn(route, home_txt)
            self.assertIn("RunScript(service.linuxbox.accounts,open,netflix)", home_txt)
            for nf_route in (
                "RunScript(service.linuxbox.accounts,open,netflix,directory/video_list/continueWatching/)",
                "RunScript(service.linuxbox.accounts,open,netflix,directory/video_list_sorted/myList/)",
                "RunScript(service.linuxbox.accounts,open,netflix,directory/video_list_sorted/newRelease/)",
                "RunScript(service.linuxbox.accounts,open,netflix,directory/video_list_sorted/netflixOriginals/839338/)",
                "RunScript(service.linuxbox.accounts,open,netflix,directory/genres/movies/34399/)",
                "RunScript(service.linuxbox.accounts,open,netflix,directory/genres/tvshows/83/)",
                "RunScript(service.linuxbox.accounts,open,netflix,directory/search/search/)",
            ):
                self.assertIn(nf_route, home_txt)

            import re
            used_loc_ids = set(re.findall(r"\$LOCALIZE\[(32\d+)\]", home_txt + v500_txt + vars_txt))
            self.assertGreaterEqual(len(used_loc_ids), 30)
            for lid in sorted(used_loc_ids):
                for lang_code, po_txt in po_texts.items():
                    self.assertIn(f'msgctxt "#{lid}"', po_txt, f"Missing #{lid} in {lang_code}")

            home_root = ET.parse(skin_dir / "xml" / "Home.xml").getroot()
            nav_ctrl = home_root.find(".//control[@id='9000']")
            self.assertIsNotNone(nav_ctrl)
            self.assertEqual(nav_ctrl.findtext("orientation"), "horizontal")
            menu_items = [el.findtext("label") for el in home_root.findall(".//control[@id='9000']/content/item")]
            self.assertEqual(len(menu_items), 8)
            self.assertIn("$LOCALIZE[32001]", menu_items)
            self.assertIn("Disney+", menu_items)
            self.assertIn("$LOCALIZE[32004]", menu_items)
            self.assertIn("$LOCALIZE[32072]", menu_items)
            self.assertIn("LinuxBoxHub.QR", home_txt)
            self.assertIn('id="19400"', home_txt)

            btn_menu_txt = (skin_dir / "xml" / "DialogButtonMenu.xml").read_text(encoding="utf-8")
            self.assertIn("$LOCALIZE[32004]", btn_menu_txt)
            self.assertIn("Quit()", btn_menu_txt)
            self.assertIn("RunScript(service.linuxbox.accounts,status)", btn_menu_txt)
            self.assertIn("$LOCALIZE[32097]", btn_menu_txt)
            self.assertIn("RunScript(service.linuxbox.accounts,remote_mapper)", btn_menu_txt)
            self.assertIn("$LOCALIZE[32098]", btn_menu_txt)
            self.assertIn("RunScript(service.linuxbox.accounts,dev_mode)", btn_menu_txt)
            self.assertEqual(mod.LINUXBOX_SKIN_REV, "14")
            self.assertEqual(mod.LINUXBOX_ACCOUNTS_ADDON_REV, "5")
            self.assertIn("$LOCALIZE[32090]", btn_menu_txt)

            confirm_txt = (skin_dir / "xml" / "DialogConfirm.xml").read_text(encoding="utf-8")
            self.assertIn("LinuxBoxQR.Image", confirm_txt)
            self.assertIn("LinuxBoxQR.Hint", confirm_txt)
            self.assertIn('id="9950"', confirm_txt)
            self.assertIn("plugin.video.linuxbox.ytfree", home_txt)
            self.assertIn("RunScript(service.linuxbox.accounts,connect,youtube)", home_txt)

            import ast

            acc_addon_dir = addons_dir / "service.linuxbox.accounts"
            self.assertEqual((acc_addon_dir / ".linuxbox_accounts_rev").read_text(encoding="utf-8").strip(), mod.LINUXBOX_ACCOUNTS_ADDON_REV)
            acc_addon_xml = ET.parse(acc_addon_dir / "addon.xml").getroot()
            self.assertEqual(acc_addon_xml.attrib["id"], "service.linuxbox.accounts")
            ast.parse((acc_addon_dir / "service.py").read_text(encoding="utf-8"), filename="service.py")
            ast.parse((acc_addon_dir / "manager.py").read_text(encoding="utf-8"), filename="manager.py")

            ytfree_dir = addons_dir / "plugin.video.linuxbox.ytfree"
            self.assertEqual((ytfree_dir / ".linuxbox_ytfree_rev").read_text(encoding="utf-8").strip(), mod.LINUXBOX_YTFREE_ADDON_REV)
            ytfree_xml = ET.parse(ytfree_dir / "addon.xml").getroot()
            self.assertEqual(ytfree_xml.attrib["id"], "plugin.video.linuxbox.ytfree")
            ast.parse((ytfree_dir / "default.py").read_text(encoding="utf-8"), filename="default.py")

            # Tokens intactos e fallback 720p sem VPU
            con = sqlite3.connect(str(sly_db))
            sly_rows = {(r[0], r[1]): r[2] for r in con.execute("SELECT addon_id, key, value FROM settings").fetchall()}
            con.close()
            self.assertEqual(sly_rows[("slyguy.disney.plus", "userdata_access_token")], '"keep-secret-token"')
            self.assertEqual(sly_rows[("script.module.slyguy", "max_height")], "720")
            self.assertEqual(sly_rows[("script.module.slyguy", "h265")], "false")
            self.assertEqual(sly_rows[("script.module.slyguy", "video_view_menus")], "true")
            self.assertEqual(sly_rows[("script.module.slyguy", "pagination_multiplier")], "1")

            gui_root = ET.parse(userdata / "guisettings.xml").getroot()
            setting_elems = {el.attrib["id"]: el for el in gui_root.findall("./setting")}
            self.assertEqual(setting_elems["lookandfeel.skin"].text, "skin.linuxbox")
            self.assertEqual(setting_elems["locale.country"].text, "Brazil")
            self.assertEqual(setting_elems["audiooutput.audiodevice"].text, mod.ALSA_HDMI_DEFAULT_DEVICE)
            self.assertEqual(setting_elems["audiooutput.channels"].text, "1")
            self.assertEqual(setting_elems["audiooutput.config"].text, "1")
            self.assertEqual(setting_elems["audiooutput.samplerate"].text, "48000")
            self.assertEqual(setting_elems["audiooutput.passthrough"].text, "false")
            self.assertEqual(setting_elems["audiooutput.streamsilence"].text, "1")
            self.assertEqual(setting_elems["audiooutput.guisoundmode"].text, "1")
            self.assertEqual(setting_elems["videoplayer.useprimerenderer"].text, "0")
            self.assertEqual(setting_elems["videoplayer.hqscalers"].text, "100")
            self.assertEqual(setting_elems["videoplayer.prefervaapirender"].text, "false")
            self.assertEqual(setting_elems["videoplayer.usevaapi"].text, "false")
            self.assertEqual(setting_elems["filecache.buffermode"].text, "1")
            self.assertEqual(setting_elems["filecache.memorysize"].text, "48")
            self.assertEqual(setting_elems["filecache.readfactor"].text, "700")
            self.assertEqual(setting_elems["filecache.chunksize"].text, "262144")
            self.assertEqual(setting_elems["videoscreen.limitguisize"].text, "0")
            self.assertEqual(setting_elems["videoscreen.limitguisize"].attrib.get("default"), "true")
            self.assertEqual(gui_root.findtext(".//viewstates/videofiles/viewmode"), "66036")
            self.assertEqual(gui_root.findtext(".//viewstates/videonavtitles/viewmode"), "66036")
            self.assertEqual(gui_root.findtext(".//viewstates/videonavmusicvideos/viewmode"), "66036")
            self.assertEqual(gui_root.findtext(".//viewstates/videonavgenres/viewmode"), "66036")

            # Addons33.db habilita skin.linuxbox, service.linuxbox.accounts e plugin.video.linuxbox.ytfree
            con = sqlite3.connect(str(add_db))
            en_map = dict(con.execute("SELECT addonID, enabled FROM installed").fetchall())
            con.close()
            self.assertEqual(en_map["skin.linuxbox"], 1)
            self.assertEqual(en_map["service.linuxbox.accounts"], 1)
            self.assertEqual(en_map["plugin.video.linuxbox.ytfree"], 1)

            # Segunda execucao idempotente (sem VPU)
            res2 = mod.init_userdata(
                home,
                force=False,
                base_skin_dir=base_skin,
                vpu_lib_dir=missing_vpu,
                drm_modes_paths=[drm_modes_1080],
            )
            self.assertEqual(res2["skin"], "kept")
            self.assertEqual(res2["accounts_addon"], "kept")
            self.assertEqual(res2["ytfree_addon"], "kept")
            self.assertEqual(res2["slyguy_settings"], "kept")
            self.assertEqual(res2["guisettings"], "ok")

            # Promove videoscreen.screenmode para 1080p60 somente quando DRM reporta 1920x1080
            drm_modes_720 = root_dir / "drm_modes_720.txt"
            drm_modes_720.write_text("1280x720\n720x480\n", encoding="utf-8")
            gui_screen = (
                '<settings version="2">\n'
                '  <setting id="videoscreen.screenmode" default="true">DESKTOP</setting>\n'
                f'  <!-- {"y" * 4096} -->\n'
                '</settings>\n'
            )
            (userdata / "guisettings.xml").write_text(gui_screen, encoding="utf-8")
            self.assertEqual(mod.patch_guisettings(home, drm_modes_paths=[drm_modes_720]), "ok")
            sm_720 = ET.parse(userdata / "guisettings.xml").findtext("./setting[@id='videoscreen.screenmode']")
            self.assertEqual(sm_720, "DESKTOP")
            self.assertEqual(mod.patch_guisettings(home, drm_modes_paths=[drm_modes_1080]), "patched")
            sm_1080 = ET.parse(userdata / "guisettings.xml").findtext("./setting[@id='videoscreen.screenmode']")
            self.assertEqual(sm_1080, mod.NATIVE_1080P_SCREENMODE)

            # Quando VPU FFmpeg v4l2-request esta presente, atualiza 720->1080 e h265 false->true sem tocar em tokens
            fake_vpu = root_dir / "vpu_libs"
            fake_vpu.mkdir(parents=True)
            (fake_vpu / "libavcodec.so.60").write_bytes(b"ELF")
            res3 = mod.init_userdata(home, force=False, base_skin_dir=base_skin, vpu_lib_dir=fake_vpu)
            self.assertEqual(res3["slyguy_settings"], "ok(ins=0,upd=2)")
            con = sqlite3.connect(str(sly_db))
            sly_after_vpu = {(r[0], r[1]): r[2] for r in con.execute("SELECT addon_id, key, value FROM settings").fetchall()}
            con.close()
            self.assertEqual(sly_after_vpu[("slyguy.disney.plus", "userdata_access_token")], '"keep-secret-token"')
            self.assertEqual(sly_after_vpu[("script.module.slyguy", "max_height")], "1080")
            self.assertEqual(sly_after_vpu[("script.module.slyguy", "h265")], "true")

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
                '  <setting id="videoplayer.useprimerenderer" default="true">1</setting>\n'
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

    def test_sync_netflix_settings_and_preserves_db(self) -> None:
        mod = load_module("btv_linuxtv_init_nf", INIT_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            home = root / "box"
            nf_dir = home / ".kodi" / "userdata" / "addon_data" / "plugin.video.netflix"
            db_dir = nf_dir / "database"
            db_dir.mkdir(parents=True)
            db_sentinel = db_dir / "nf_local.sqlite3"
            db_sentinel.write_bytes(b"keep-nf-session")

            missing_vpu = root / "no_vpu"
            self.assertEqual(mod.sync_netflix_settings(home, vpu_lib_dir=missing_vpu), "absent")

            settings_xml = nf_dir / "settings.xml"
            settings_xml.write_text(
                '<settings version="2">\n'
                '  <setting id="customview" default="true">false</setting>\n'
                '  <setting id="viewmodemainmenuid" default="true">0</setting>\n'
                '  <setting id="viewmodeshowid" default="true">0</setting>\n'
                '  <setting id="enable_vp9_profiles" default="true">false</setting>\n'
                '  <setting id="enable_hevc_profiles" default="true">false</setting>\n'
                '</settings>\n',
                encoding="utf-8",
            )

            self.assertEqual(mod.sync_netflix_settings(home, vpu_lib_dir=missing_vpu), "patched")
            nf_root = ET.parse(settings_xml).getroot()
            vals = {el.attrib["id"]: (el.text, el.attrib.get("default")) for el in nf_root.findall("./setting")}
            self.assertEqual(vals["customview"], ("true", "false"))
            self.assertEqual(vals["enable_vp9_profiles"], ("true", "false"))
            self.assertEqual(vals["enable_hevc_profiles"], ("false", "true"))
            for k in mod.NETFLIX_VIEWMODE_KEYS:
                self.assertEqual(vals[k], ("500", "false"))
            self.assertEqual(db_sentinel.read_bytes(), b"keep-nf-session")

            self.assertEqual(mod.sync_netflix_settings(home, vpu_lib_dir=missing_vpu), "kept")

            fake_vpu = root / "vpu"
            fake_vpu.mkdir()
            (fake_vpu / "libavcodec.so.60").write_bytes(b"ELF")
            self.assertEqual(mod.sync_netflix_settings(home, vpu_lib_dir=fake_vpu), "patched")
            nf_root2 = ET.parse(settings_xml).getroot()
            vals2 = {el.attrib["id"]: el.text for el in nf_root2.findall("./setting")}
            self.assertEqual(vals2["enable_hevc_profiles"], "true")
            self.assertEqual(db_sentinel.read_bytes(), b"keep-nf-session")

            cred_py = home / ".kodi" / "addons" / "plugin.video.netflix" / "resources" / "lib" / "common" / "credentials.py"
            cred_py.parent.mkdir(parents=True, exist_ok=True)
            cred_py.write_text(
                "def run_nf_authentication_key():\n"
                "    from resources.lib.kodi import ui\n"
                "    file_path = ui.show_browse_dialog(get_local_string(30400) + ': NFAuthentication.key', 1, extensions='.key')\n"
                "    return file_path\n",
                encoding="utf-8",
            )
            self.assertEqual(mod.patch_netflix_authkey_autoload(home), "patched")
            patched_cred = cred_py.read_text(encoding="utf-8")
            self.assertIn("# LINUXBOX_AUTO_NF_AUTHKEY", patched_cred)
            compile(patched_cred, str(cred_py), "exec")
            self.assertEqual(mod.patch_netflix_authkey_autoload(home), "kept")

    def test_sync_youtube_settings_enables_16x9_hd_thumbnails_and_preserves_api_keys(self) -> None:
        mod = load_module("btv_linuxtv_init_yt", INIT_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp) / "box"
            self.assertEqual(mod.sync_youtube_settings(home), "absent")

            yt_dir = home / ".kodi" / "userdata" / "addon_data" / "plugin.video.youtube"
            yt_dir.mkdir(parents=True)
            settings_xml = yt_dir / "settings.xml"
            settings_xml.write_text(
                '<settings version="2">\n'
                '  <setting id="kodion.setup_wizard" default="true">true</setting>\n'
                '  <setting id="kodion.thumbnail.size" default="true">1</setting>\n'
                '  <setting id="kodion.fanart.selection" default="true">2</setting>\n'
                '  <setting id="youtube.api.key" default="false">my-custom-api-key</setting>\n'
                '</settings>\n',
                encoding="utf-8",
            )
            self.assertEqual(mod.sync_youtube_settings(home), "patched")
            vals = {
                el.attrib["id"]: (el.text, el.attrib.get("default"))
                for el in ET.parse(settings_xml).getroot().findall("./setting")
            }
            self.assertEqual(vals["kodion.setup_wizard"], ("false", "false"))
            self.assertEqual(vals["kodion.thumbnail.size"], ("5", "false"))
            self.assertEqual(vals["kodion.fanart.selection"], ("3", "false"))
            self.assertEqual(vals["youtube.api.key"], ("my-custom-api-key", "false"))

            # Idempotent on re-run
            self.assertEqual(mod.sync_youtube_settings(home), "kept")

            # Respects explicit user override of thumbnail size = "2" (Best available)
            settings_xml.write_text(
                '<settings version="2">\n'
                '  <setting id="kodion.setup_wizard" default="false">false</setting>\n'
                '  <setting id="kodion.thumbnail.size" default="false">2</setting>\n'
                '  <setting id="kodion.fanart.selection" default="false">0</setting>\n'
                '</settings>\n',
                encoding="utf-8",
            )
            self.assertEqual(mod.sync_youtube_settings(home), "kept")
            vals_custom = {
                el.attrib["id"]: el.text
                for el in ET.parse(settings_xml).getroot().findall("./setting")
            }
            self.assertEqual(vals_custom["kodion.thumbnail.size"], "2")
            self.assertEqual(vals_custom["kodion.fanart.selection"], "0")

    def test_sync_amazon_settings_enables_wall_view_and_episode_thumbs_preserving_config(self) -> None:
        mod = load_module("btv_linuxtv_init_amz", INIT_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp) / "box"
            self.assertEqual(mod.sync_amazon_settings(home), "absent")

            # When addon is installed without settings.xml, writes settings.xml cleanly
            (home / ".kodi" / "addons" / "plugin.video.amazon-test").mkdir(parents=True)
            cfg_dir = home / ".kodi" / "userdata" / "addon_data" / "plugin.video.amazon-test" / "config"
            cfg_dir.mkdir(parents=True)
            proxy_sentinel = cfg_dir / "proxyaddress"
            proxy_sentinel.write_text("127.0.0.1:4444", encoding="utf-8")

            self.assertEqual(mod.sync_amazon_settings(home), "written")
            settings_xml = home / ".kodi" / "userdata" / "addon_data" / "plugin.video.amazon-test" / "settings.xml"
            vals = {
                el.attrib["id"]: (el.text, el.attrib.get("default"))
                for el in ET.parse(settings_xml).getroot().findall("./setting")
            }
            self.assertEqual(vals["viewenable"], ("true", "false"))
            self.assertEqual(vals["movieview"], ("6", "false"))
            self.assertEqual(vals["showview"], ("6", "false"))
            self.assertEqual(vals["seasonview"], ("6", "false"))
            self.assertEqual(vals["episodeview"], ("6", "false"))
            self.assertEqual(vals["pv_episode_thumbnails"], ("true", "false"))
            self.assertEqual(vals["useshowfanart"], ("true", "false"))
            self.assertEqual(proxy_sentinel.read_text(encoding="utf-8"), "127.0.0.1:4444")

            self.assertEqual(mod.sync_amazon_settings(home), "kept")

            # Patches legacy defaults in existing settings.xml
            settings_xml.write_text(
                '<settings version="2">\n'
                '  <setting id="viewenable" default="true">false</setting>\n'
                '  <setting id="movieview" default="true">5</setting>\n'
                '</settings>\n',
                encoding="utf-8",
            )
            self.assertEqual(mod.sync_amazon_settings(home), "patched")
            vals2 = {
                el.attrib["id"]: el.text
                for el in ET.parse(settings_xml).getroot().findall("./setting")
            }
            self.assertEqual(vals2["viewenable"], "true")
            self.assertEqual(vals2["movieview"], "6")
            self.assertEqual(proxy_sentinel.read_text(encoding="utf-8"), "127.0.0.1:4444")

    def test_start_linuxtv_unsets_software_gl_and_display(self) -> None:
        text = START_SCRIPT.read_text(encoding="utf-8")
        self.assertIn("unset LIBGL_ALWAYS_SOFTWARE", text)
        self.assertIn("unset DISPLAY", text)
        self.assertIn("unset KODI_HOME", text)
        self.assertNotIn("export KODI_HOME=", text)
        self.assertIn("liblinuxbox-wvcompat.so", text)
        self.assertIn("LIBGCC_SO", text)
        self.assertIn("/usr/lib/libgcc_s.so.1", text)
        self.assertIn("unset LD_PRELOAD", text)
        self.assertLess(text.find("export LD_PRELOAD="), text.find("unset LD_PRELOAD"))
        self.assertIn("/usr/local/lib/linuxbox-ffmpeg-v4l2request", text)
        self.assertIn("export LD_LIBRARY_PATH=", text)
        self.assertIn("unset LD_LIBRARY_PATH", text)
        self.assertLess(text.find("export LD_LIBRARY_PATH="), text.find("unset LD_LIBRARY_PATH"))
        self.assertIn("--audio-backend=alsa", text)
        self.assertIn("pkill -x pulseaudio", text)
        self.assertIn("LINUXBOX_IR_KEYMAP", text)
        self.assertIn('--load-keymap "$IR_KEYMAP"', text)
        self.assertIn("LINUXBOX_CPU_GOVERNOR", text)
        self.assertIn("schedutil", text)
        self.assertIn("LINUXBOX_GPU_GOVERNOR", text)
        self.assertIn("LINUXBOX_GPU_POLLING_MS", text)
        self.assertIn("polling_interval", text)
        self.assertIn("ionice", text)
        self.assertIn("nice", text)
        self.assertIn("cpufreq-dt", text)
        self.assertIn("devfreq/*gpu*/governor", text)
        self.assertNotIn('echo "performance" > "$gpu_gov"', text)
        self.assertIn("simple_ondemand", text)
        self.assertIn("pgrep -x Xorg", text)
        self.assertIn("/run/linuxbox-session-mode", text)
        self.assertIn("/usr/local/bin/linuxtv-init", text)

        board_txt = (REPO_ROOT / "boards" / "btv-e9-xt-mx5.toml").read_text(encoding="utf-8")
        self.assertIn("cpufreq-dt", board_txt)
        ir_init_txt = (REPO_ROOT / "assets" / "init.d" / "ir-remote").read_text(encoding="utf-8")
        self.assertIn("LINUXBOX_IR_MODULES", ir_init_txt)
        hdmi_txt = (REPO_ROOT / "assets" / "usr-local-bin" / "hdmi-init").read_text(encoding="utf-8")
        self.assertIn("LINUXBOX_KERNEL_MODULES", hdmi_txt)
        self.assertIn("20-linuxbox-display.conf", hdmi_txt)
        self.assertIn("cpufreq-dt", hdmi_txt)
        self.assertIn("LINUXBOX_BLACKLIST_MODULES", hdmi_txt)
        self.assertIn("/etc/modprobe.d/blacklist-uio.conf", hdmi_txt)
        self.assertIn("cpufreq[_-]dt", hdmi_txt)
        self.assertIn("/etc/pulse/default.pa.d/99-linuxbox-hdmi.pa", hdmi_txt)
        self.assertIn("/etc/pulse/daemon.conf.d/99-linuxbox-48k.conf", hdmi_txt)
        self.assertIn("alsa_output.platform-hdmi-sound.stereo-fallback", hdmi_txt)
        xinit_txt = (REPO_ROOT / "assets" / "desktop" / "xinitrc").read_text(encoding="utf-8")
        self.assertIn("pactl set-default-sink alsa_output.platform-hdmi-sound.stereo-fallback", xinit_txt)
        ffmpeg_builder = (REPO_ROOT / "builder" / "build-ffmpeg-v4l2request.sh").read_text(encoding="utf-8")
        self.assertIn('WORK_DIR="/var/tmp/btv-ffmpeg-build"', ffmpeg_builder)
        self.assertIn("--enable-nonfree", ffmpeg_builder)

        sw_txt = SWITCH_SCRIPT.read_text(encoding="utf-8")
        self.assertIn("pgrep -x xinit", sw_txt)
        self.assertIn("pgrep -x startx", sw_txt)

    def test_linuxtv_setup_shims_and_c_compat(self) -> None:
        setup_mod = load_module("linuxbox_linuxtv_setup", SETUP_SCRIPT)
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
        ns = {"SESSION_MODE_FILE": "/nonexistent/linuxbox-session-mode"}
        mod_ast = ast.Module(body=[fn_node], type_ignores=[])
        ast.fix_missing_locations(mod_ast)
        exec(compile(mod_ast, str(IR_SCRIPT), "exec"), ns)
        is_linuxtv_mode = ns["is_linuxtv_mode"]

        with tempfile.TemporaryDirectory() as tmp:
            mode_file = Path(tmp) / "linuxbox-session-mode"
            self.assertFalse(is_linuxtv_mode(str(mode_file)))
            mode_file.write_text("pcbox\n", encoding="utf-8")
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
                item["cmd"] == ["/usr/local/bin/mode-switch", "linuxtv"]
                for item in entries
            )
        )
        desktop_txt = LINUXTV_DESKTOP.read_text(encoding="utf-8")
        self.assertIn("Name=LinuxTV\n", desktop_txt)
        self.assertIn("Exec=/usr/local/bin/mode-switch linuxtv\n", desktop_txt)
        self.assertIn("Icon=/usr/share/pixmaps/linuxbox_linuxtv.svg\n", desktop_txt)

        hub_txt = WEB_HUB_SCRIPT.read_text(encoding="utf-8")
        self.assertIn('op == "mode_linuxtv"', hub_txt)
        self.assertIn("mode_pcbox", hub_txt)

    def test_web_hub_action_switches_linuxtv_and_pcbox(self) -> None:
        import http.client
        import threading
        from unittest import mock

        web_hub = load_module("linuxbox_web_hub_linuxtv", WEB_HUB_SCRIPT)
        server = web_hub.ReusableServer(("127.0.0.1", 0), web_hub.HubHandler)
        port = server.server_address[1]
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            with mock.patch.object(web_hub.subprocess, "Popen") as popen_mock:
                for op, expected_arg in (("mode_linuxtv", "linuxtv"), ("mode_pcbox", "pcbox")):
                    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=3)
                    conn.request(
                        "POST",
                        "/action",
                        body=f"token={web_hub.CSRF_TOKEN}&op={op}",
                        headers={"Content-Type": "application/x-www-form-urlencoded"},
                    )
                    resp = conn.getresponse()
                    resp.read()
                    conn.close()
                    self.assertEqual(resp.status, 303)
                    self.assertEqual(
                        popen_mock.call_args.args[0],
                        ["/usr/local/bin/mode-switch", expected_arg],
                    )
        finally:
            server.shutdown()
            server.server_close()

    def test_sync_extlinux_boot_menu_modern_legacy_and_malformed(self) -> None:
        mod = load_module("linuxbox_linuxtv_init_ext", INIT_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            p_modern = Path(tmp) / "modern_extlinux.conf"
            p_legacy = Path(tmp) / "legacy_extlinux.conf"
            p_bad = Path(tmp) / "bad_extlinux.conf"
            default_mode = Path(tmp) / "default-mode"

            p_modern.write_text(
                "MENU TITLE LinuxBox / LinuxTV Boot Menu\n"
                "PROMPT 1\n"
                "TIMEOUT 50\n"
                "DEFAULT LinuxTV_Kodi\n\n"
                "LABEL LinuxTV_Kodi\n"
                "\tMENU LABEL LinuxTV (Kodi GBM + Mali-400)\n"
                "\tkernel /vmlinuz\n"
                "\tfdt /rk322x-box-btv.dtb\n"
                "\tinitrd /initramfs\n"
                "\tappend root=UUID=abc-123 rw video=HDMI-A-1:e fbcon=map:0 linuxbox.mode=linuxtv\n\n"
                "LABEL PCBox_Desktop\n"
                "\tMENU LABEL PCBox Desktop (E16 + Hub)\n"
                "\tkernel /vmlinuz\n"
                "\tfdt /rk322x-box-btv.dtb\n"
                "\tinitrd /initramfs\n"
                "\tappend root=UUID=abc-123 rw video=HDMI-A-1:e fbcon=map:0 linuxbox.mode=pcbox\n",
                encoding="utf-8",
                newline="\n",
            )
            res = mod.sync_extlinux_boot_menu([p_modern], cma_mb=128, include_linuxtv=True)
            self.assertEqual(res[str(p_modern)], "updated")
            txt = p_modern.read_text(encoding="utf-8")
            self.assertIn("TIMEOUT 10\n", txt)
            self.assertNotIn("TIMEOUT 50", txt)
            self.assertIn("fdt /rk322x-box-btv.dtb", txt)
            self.assertIn("video=HDMI-A-1:1280x720@60e cma=128M fbcon=map:0 linuxbox.mode=pcbox", txt)
            self.assertIn("video=HDMI-A-1:1280x720@60e cma=128M fbcon=map:0 linuxbox.mode=linuxtv", txt)
            self.assertNotIn("video=HDMI-A-1:e ", txt)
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
            self.assertIn("TIMEOUT 10\n", leg_txt)
            self.assertIn("DEFAULT LinuxTV_Kodi\n", leg_txt)
            self.assertIn("LABEL PCBox_Desktop\n", leg_txt)
            self.assertIn("LABEL LinuxTV_Kodi\n", leg_txt)
            self.assertIn("LABEL LinuxBox_Recovery\n", leg_txt)
            self.assertIn("\tfdt /rk3229-xms6.dtb\n", leg_txt)
            self.assertIn("root=UUID=leg-999 rw video=HDMI-A-1:1280x720@60e cma=128M fbcon=map:0 linuxbox.mode=linuxtv", leg_txt)

            bad_orig = "# broken empty file\nhello world\n"
            p_bad.write_text(bad_orig, encoding="utf-8", newline="\n")
            res_bad = mod.sync_extlinux_boot_menu([p_bad], cma_mb=128)
            self.assertEqual(res_bad[str(p_bad)], "skipped_unparseable")
            self.assertEqual(p_bad.read_text(encoding="utf-8"), bad_orig)

    def test_linuxtv_setup_ensure_only_fast_path(self) -> None:
        from unittest import mock

        setup_mod = load_module("linuxbox_linuxtv_setup_fast", SETUP_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            home_dir = root / "home" / "box"
            cdm_so = home_dir / ".kodi" / "cdm" / "libwidevinecdm.so"
            cdm_so.parent.mkdir(parents=True)
            cdm_so.write_bytes(b"ELF")
            shim_so = root / "liblinuxbox-wvcompat.so"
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
                self.assertIn("linuxtv-init", str(call))

    def test_load_kodi_sources_reads_json_override_and_matches_sources_toml(self) -> None:
        import json
        import tomllib

        setup_mod = load_module("linuxbox_linuxtv_setup_sources", SETUP_SCRIPT)

        # Fallback padrao quando arquivo nao existe
        wv_mod, wv_base, repos, fallbacks = setup_mod.load_kodi_sources(Path("/nonexistent/linuxbox_sources.json"))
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

    def test_edid_auto_screenmode_blackmagic_vs_tv_and_overrides(self) -> None:
        import struct
        import xml.etree.ElementTree as ET
        from unittest import mock

        mod = load_module("btv_linuxtv_init_edid", INIT_SCRIPT)

        def make_edid(mfg: str, monitor_name: str, base_pclk_khz: int, cea_pclk_khz: int | None = None) -> bytes:
            total = 256 if cea_pclk_khz is not None else 128
            buf = bytearray(total)
            buf[0:8] = b"\x00\xff\xff\xff\xff\xff\xff\x00"
            c0, c1, c2 = [ord(ch) - 64 for ch in mfg.upper()[:3]]
            struct.pack_into(">H", buf, 8, (c0 << 10) | (c1 << 5) | c2)
            # DTD 0 @ 54: pixel clock + non-zero active bytes
            struct.pack_into("<H", buf, 54, base_pclk_khz // 10)
            buf[56] = 0x80
            buf[59] = 0xD0
            # Monitor name descriptor @ 72 (00 00 00 FC 00)
            buf[72:77] = b"\x00\x00\x00\xfc\x00"
            name_bytes = monitor_name.encode("ascii")[:13].ljust(13, b" ")
            buf[77:90] = name_bytes
            if cea_pclk_khz is not None:
                buf[126] = 1
                buf[128] = 0x02
                buf[129] = 0x03
                buf[130] = 4
                struct.pack_into("<H", buf, 132, cea_pclk_khz // 10)
                buf[134] = 0x80
            return bytes(buf)

        bmd_edid = make_edid("HXA", "BMD HDMI", 74250, cea_pclk_khz=74250)
        bmd_info = mod._parse_edid_sink(bmd_edid)
        self.assertEqual(bmd_info["mfg"], "HXA")
        self.assertEqual(bmd_info["monitor_name"], "BMD HDMI")
        self.assertEqual(bmd_info["max_dtd_pclk_khz"], 74250)
        self.assertTrue(mod._is_legacy_capture_sink(bmd_info))

        tv_edid = make_edid("SAM", "SAMSUNG 75", 148500)
        tv_info = mod._parse_edid_sink(tv_edid)
        self.assertEqual(tv_info["mfg"], "SAM")
        self.assertEqual(tv_info["monitor_name"], "SAMSUNG 75")
        self.assertEqual(tv_info["max_dtd_pclk_khz"], 148500)
        self.assertFalse(mod._is_legacy_capture_sink(tv_info))

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bmd_dir = root / "drm_bmd"
            bmd_dir.mkdir(parents=True)
            (bmd_dir / "modes").write_text("1920x1080\n1280x720\n", encoding="utf-8")
            (bmd_dir / "edid").write_bytes(bmd_edid)

            tv_dir = root / "drm_tv"
            tv_dir.mkdir(parents=True)
            (tv_dir / "modes").write_text("1920x1080\n1280x720\n", encoding="utf-8")
            (tv_dir / "edid").write_bytes(tv_edid)

            home = root / "home" / "box"
            userdata = home / ".kodi" / "userdata"
            userdata.mkdir(parents=True)
            (userdata / "guisettings.xml").write_text(
                '<settings version="2">\n'
                f'  <setting id="videoscreen.screenmode" default="false">{mod.NATIVE_1080P_SCREENMODE}</setting>\n'
                f'  <setting id="test.padding" default="true">{"z" * 4096}</setting>\n'
                '</settings>\n',
                encoding="utf-8",
            )

            # BMD HDMI faz downgrade automatico de 1080p60 -> 720p60
            self.assertEqual(mod.patch_guisettings(home, drm_connector_dirs=[bmd_dir], hdmi_mode_override="auto"), "patched")
            sm_bmd = ET.parse(userdata / "guisettings.xml").findtext("./setting[@id='videoscreen.screenmode']")
            self.assertEqual(sm_bmd, mod.NATIVE_720P_SCREENMODE)

            # Ao ligar numa TV 75" (1080p60), volta automaticamente para 1080p60
            self.assertEqual(mod.patch_guisettings(home, drm_connector_dirs=[tv_dir], hdmi_mode_override="auto"), "patched")
            sm_tv = ET.parse(userdata / "guisettings.xml").findtext("./setting[@id='videoscreen.screenmode']")
            self.assertEqual(sm_tv, mod.NATIVE_1080P_SCREENMODE)

            # Overrides explicitos 1080p30 / 720p60 e leitura de runtime.env
            self.assertEqual(mod.patch_guisettings(home, drm_connector_dirs=[tv_dir], hdmi_mode_override="1080p30"), "patched")
            sm_30 = ET.parse(userdata / "guisettings.xml").findtext("./setting[@id='videoscreen.screenmode']")
            self.assertEqual(sm_30, mod.NATIVE_1080P30_SCREENMODE)

            rt_env = root / "runtime.env"
            rt_env.write_text('LINUXBOX_HDMI_MODE="obs720p"\n', encoding="utf-8")
            with mock.patch.dict("os.environ", {"LINUXBOX_HDMI_MODE": "", "BTV_HDMI_MODE": ""}, clear=False):
                self.assertEqual(mod._read_runtime_hdmi_mode(rt_env), "obs720p")

    def test_ssot_runtime_env_locale_and_cache_overrides(self) -> None:
        from unittest import mock

        mod = load_module("linuxbox_linuxtv_init_ssot", INIT_SCRIPT)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            home = root / "home" / "box"
            userdata = home / ".kodi" / "userdata"
            addons_dir = home / ".kodi" / "addons"
            userdata.mkdir(parents=True)
            for aid in ("resource.language.pt_br", "resource.language.es_es"):
                (addons_dir / aid).mkdir(parents=True)
                (addons_dir / aid / "addon.xml").write_text(f'<addon id="{aid}" version="1.0.0"/>\n', encoding="utf-8")

            gui_xml = (
                '<settings version="2">\n'
                '  <setting id="locale.language" default="true">resource.language.en_gb</setting>\n'
                '  <setting id="locale.country" default="true">USA (12h)</setting>\n'
                '  <setting id="audiooutput.audiodevice" default="true">PULSE:Default</setting>\n'
                '  <setting id="audiooutput.samplerate" default="true">44100</setting>\n'
                f'  <setting id="test.padding" default="true">{"k" * 4096}</setting>\n'
                '</settings>\n'
            )
            (userdata / "guisettings.xml").write_text(gui_xml, encoding="utf-8")

            rt_env = root / "runtime.env"
            rt_env.write_text(
                'LINUXBOX_LOCALE="es_ES.UTF-8"\n'
                'LINUXBOX_KODI_CACHE_MB="48"\n'
                'LINUXBOX_ALSA_HDMI_DEVICE="ALSA:hdmi:CARD=rockchip,DEV=0"\n'
                'LINUXBOX_AUDIO_SAMPLE_RATE="48000"\n',
                encoding="utf-8",
            )
            with mock.patch.dict(
                "os.environ",
                {
                    "LINUXBOX_LOCALE": "",
                    "LINUXBOX_KODI_CACHE_MB": "",
                    "LINUXBOX_ALSA_HDMI_DEVICE": "",
                    "LINUXBOX_AUDIO_SAMPLE_RATE": "",
                    "BTV_LOCALE": "",
                    "BTV_KODI_CACHE_MB": "",
                    "BTV_ALSA_HDMI_DEVICE": "",
                    "BTV_AUDIO_SAMPLE_RATE": "",
                },
                clear=False,
            ):
                res = mod.init_userdata(home, force=False, runtime_env_path=rt_env)
                self.assertEqual(res["guisettings"], "patched")
                adv = ET.parse(userdata / "advancedsettings.xml").getroot()
                self.assertEqual(adv.findtext("./cache/memorysize"), str(48 * 1024 * 1024))

                gui_root = ET.parse(userdata / "guisettings.xml").getroot()
                vals = {el.attrib["id"]: el.text for el in gui_root.findall("./setting")}
                self.assertEqual(vals["locale.language"], "resource.language.es_es")
                self.assertEqual(vals["locale.country"], "Spain")
                self.assertEqual(vals["audiooutput.audiodevice"], "ALSA:hdmi:CARD=rockchip,DEV=0")
                self.assertEqual(vals["audiooutput.samplerate"], "48000")

                rt_env.write_text('LINUXBOX_LOCALE="en_US.UTF-8"\n', encoding="utf-8")
                mod.patch_guisettings(home, runtime_env_path=rt_env)
                vals_en = {el.attrib["id"]: el.text for el in ET.parse(userdata / "guisettings.xml").getroot().findall("./setting")}
                self.assertEqual(vals_en["locale.language"], "resource.language.en_gb")
                self.assertEqual(vals_en["locale.country"], "USA (12h)")

    def test_linuxtv_setup_multi_arch_widevine_profiles(self) -> None:
        import gzip
        import hashlib
        from unittest import mock

        setup_mod = load_module("linuxbox_linuxtv_setup_multiarch", SETUP_SCRIPT)
        self.assertEqual(setup_mod.detect_arch_profile("armv7"), ("armv7", "armv7l", ("Linuxarmv7",), True))
        self.assertEqual(
            setup_mod.detect_arch_profile("aarch64"),
            ("aarch64", "aarch64", ("Linuxarm64", "Linuxaarch64"), False),
        )
        self.assertEqual(
            setup_mod.detect_arch_profile("x86_64"),
            ("x86_64", "x86_64", ("Linuxx86_64", "Linux64"), False),
        )

        payload_blob = b"\x7fELF-mock-widevine"
        payload_md5 = hashlib.md5(payload_blob).hexdigest()
        manifest_doc = {
            "widevine": {
                "platforms": {
                    "Linuxarmv7": [{"ver": "4.10.2662.3", "md5": payload_md5, "src": "arm32.so"}],
                    "Linuxarm64": [{"ver": "4.10.2710.0", "md5": payload_md5, "src": "arm64.so"}],
                    "Linuxx86_64": [{"ver": "4.10.2710.0", "md5": payload_md5, "src": "x64.so"}],
                }
            }
        }
        manifest_gz = gzip.compress(json.dumps(manifest_doc).encode("utf-8"))

        for arch, exp_plat, exp_src in (
            ("armv7", "Linuxarmv7", "arm32.so"),
            ("aarch64", "Linuxarm64", "arm64.so"),
            ("x86_64", "Linuxx86_64", "x64.so"),
        ):
            fetched_urls: list[str] = []

            def fake_fetch(url: str, timeout: int = 35, arch: str | None = None) -> bytes:
                fetched_urls.append(url)
                if url.endswith("modules.json.gz"):
                    return manifest_gz
                return payload_blob

            with tempfile.TemporaryDirectory() as tmp:
                home = Path(tmp)
                with mock.patch.object(setup_mod, "fetch_bytes", side_effect=fake_fetch), \
                     mock.patch.object(setup_mod, "verify_widevine_dlopen", return_value="CDM_VER=test|INIT_4=0"):
                    ver, probe = setup_mod.install_widevine_cdm(
                        home,
                        force=True,
                        sources_json=Path(tmp) / "missing_sources.json",
                        arch=arch,
                    )
                self.assertTrue(ver)
                self.assertIn("INIT_4=0", probe)
                self.assertTrue(any(u.endswith(exp_src) for u in fetched_urls))
                meta = json.loads((home / ".kodi" / "cdm" / "manifest.json").read_text(encoding="utf-8"))
                self.assertEqual(meta["arch"], arch)
                self.assertEqual(meta["platform"], exp_plat)


if __name__ == "__main__":
    unittest.main()
