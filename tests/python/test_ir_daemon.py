import importlib.machinery
import importlib.util
import sys
import unittest
from pathlib import Path
from unittest import mock

REPO_ROOT = Path(__file__).resolve().parents[2]
DAEMON_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "ir-mouse-daemon"


class TestIrMouseDaemon(unittest.TestCase):
    def test_maskrom_wipe_blocked_when_disabled_in_ssot(self):
        with mock.patch.dict("os.environ", {}, clear=False):
            loader = importlib.machinery.SourceFileLoader("linuxbox_ir_mouse_daemon", str(DAEMON_PATH))
            spec = importlib.util.spec_from_loader("linuxbox_ir_mouse_daemon", loader)
            mod = importlib.util.module_from_spec(spec)
            loader.exec_module(mod)

            mod.ALLOW_DESTRUCTIVE_MASKROM = False
            called_reboot_or_dd = []
            restarted = []
            with mock.patch.object(mod, "restart_desktop_session", side_effect=lambda: restarted.append(True)), \
                 mock.patch.object(mod.subprocess, "call", side_effect=lambda *a, **k: called_reboot_or_dd.append(a)), \
                 mock.patch.object(mod.subprocess, "Popen", side_effect=lambda *a, **k: called_reboot_or_dd.append(a)):
                mod.enter_usb_loader_mode()
                self.assertEqual(restarted, [True])
                self.assertEqual(called_reboot_or_dd, [])

    def _load_daemon_with_env(self, extra_env):
        loader = importlib.machinery.SourceFileLoader("linuxbox_ir_mouse_daemon", str(DAEMON_PATH))
        spec = importlib.util.spec_from_loader("linuxbox_ir_mouse_daemon", loader)
        mod = importlib.util.module_from_spec(spec)
        with mock.patch.object(sys, "platform", sys.platform):
            loader.exec_module(mod)
        mod.IR_POWER_ACTION = extra_env.get("LINUXBOX_IR_POWER_ACTION", "standby_3tap_poweroff")
        mod.TRIPLE_TAP_WINDOW_SEC = float(extra_env.get("LINUXBOX_POWER_TRIPLE_TAP_WINDOW_MS", "2500")) / 1000.0
        mod.in_standby = False
        mod.last_power_ts = 0.0
        mod.power_tap_count = 0
        mod.last_action_ts.clear()
        return mod

    def test_power_button_standby_toggle_3tap_poweroff_and_shutdown_led(self):
        mod = self._load_daemon_with_env({"LINUXBOX_IR_POWER_ACTION": "standby_3tap_poweroff"})
        popens = []
        clock = {"t": 100.0}
        standby_state = {"val": "wake"}

        with mock.patch.object(mod.subprocess, "Popen", side_effect=lambda cmd, **k: popens.append(list(cmd))), \
             mock.patch.object(mod.time, "time", side_effect=lambda: clock["t"]), \
             mock.patch.object(mod.time, "sleep"), \
             mock.patch.object(mod, "_is_standby_active", side_effect=lambda: standby_state["val"] == "standby"), \
             mock.patch.object(mod.glob, "glob", return_value=[]):
            # 1st tap -> standby
            mod.handle_power_button()
            self.assertTrue(mod.in_standby)
            standby_state["val"] = "standby"
            self.assertEqual(popens[-1], ["/usr/local/bin/led-ctl", "--standby"])

            # 2nd tap -> wake
            clock["t"] += 1.0
            mod.handle_power_button()
            self.assertFalse(mod.in_standby)
            standby_state["val"] = "wake"
            self.assertEqual(popens[-1], ["/usr/local/bin/led-ctl", "--wake"])

            # 3rd tap inside window -> --shutdown (NOT --standby) + /sbin/poweroff
            clock["t"] += 1.0
            mod.handle_power_button()
            self.assertIn(["/usr/local/bin/led-ctl", "--shutdown"], popens)
            self.assertIn(["/sbin/poweroff"], popens)

        # standby_toggle mode never calls /sbin/poweroff even on 4 taps
        mod_toggle = self._load_daemon_with_env({"LINUXBOX_IR_POWER_ACTION": "standby_toggle"})
        toggle_calls = []
        t2 = {"t": 200.0}
        with mock.patch.object(mod_toggle.subprocess, "Popen", side_effect=lambda cmd, **k: toggle_calls.append(list(cmd))), \
             mock.patch.object(mod_toggle.time, "time", side_effect=lambda: t2["t"]), \
             mock.patch.object(mod_toggle, "_is_standby_active", side_effect=lambda: mod_toggle.in_standby), \
             mock.patch.object(mod_toggle.glob, "glob", return_value=[]):
            for _ in range(4):
                t2["t"] += 1.0
                mod_toggle.handle_power_button()
            self.assertNotIn(["/sbin/poweroff"], toggle_calls)

        # poweroff mode shuts down immediately on 1st tap
        mod_po = self._load_daemon_with_env({"LINUXBOX_IR_POWER_ACTION": "poweroff"})
        po_calls = []
        with mock.patch.object(mod_po.subprocess, "Popen", side_effect=lambda cmd, **k: po_calls.append(list(cmd))), \
             mock.patch.object(mod_po.time, "time", return_value=300.0), \
             mock.patch.object(mod_po.time, "sleep"):
            mod_po.handle_power_button()
            self.assertIn(["/usr/local/bin/led-ctl", "--shutdown"], po_calls)
            self.assertIn(["/sbin/poweroff"], po_calls)

    def test_physical_button_short_press_exits_linuxtv_to_pcbox(self):
        mod = self._load_daemon_with_env({})
        mod.last_mode_toggle_ts = 0.0

        toggled = []
        clock = {"t": 500.0}
        state = {"ltv": True}
        with mock.patch.object(mod, "is_linuxtv_mode", side_effect=lambda: state["ltv"]), \
             mock.patch.object(mod, "_is_standby_active", return_value=False), \
             mock.patch.object(mod.time, "time", side_effect=lambda: clock["t"]), \
             mock.patch.object(mod.subprocess, "Popen", side_effect=lambda cmd, **k: toggled.append(list(cmd))):
            self.assertTrue(mod.handle_mode_toggle())
            self.assertEqual(toggled[-1], ["/usr/local/bin/mode-switch", "pcbox"])
            # Debounce < 2.0s ignora clique repetido
            clock["t"] += 1.0
            self.assertFalse(mod.handle_mode_toggle())
            self.assertEqual(len(toggled), 1)
            # Apos 2.0s alterna pcbox -> linuxtv
            state["ltv"] = False
            clock["t"] += 2.0
            self.assertTrue(mod.handle_mode_toggle())
            self.assertEqual(toggled[-1], ["/usr/local/bin/mode-switch", "linuxtv"])

        src = DAEMON_PATH.read_text(encoding="utf-8")
        main_src = src[src.find("def main():"):]
        self.assertLess(main_src.find("dispatch_semantic_action"), main_src.find("if in_standby or in_ltv:"))

        popens_ltv = []
        calls_ltv = []
        run_user_ltv = []
        with mock.patch.object(mod, "is_linuxtv_mode", return_value=True), \
             mock.patch.object(mod.subprocess, "Popen", side_effect=lambda cmd, **k: popens_ltv.append(list(cmd))), \
             mock.patch.object(mod.subprocess, "call", side_effect=lambda cmd, **k: calls_ltv.append(list(cmd))), \
             mock.patch.object(mod, "run_as_user", side_effect=lambda cmd: run_user_ltv.append(list(cmd))):
            mod.restart_desktop_session()
        self.assertIn(["/usr/local/bin/mode-switch", "pcbox"], popens_ltv)
        self.assertNotIn(["killall", "tint2"], calls_ltv)
        self.assertEqual(run_user_ltv, [])

        popens_desk = []
        calls_desk = []
        run_user_desk = []
        with mock.patch.object(mod, "is_linuxtv_mode", return_value=False), \
             mock.patch.object(mod.subprocess, "Popen", side_effect=lambda cmd, **k: popens_desk.append(list(cmd))), \
             mock.patch.object(mod.subprocess, "call", side_effect=lambda cmd, **k: calls_desk.append(list(cmd))), \
             mock.patch.object(mod, "run_as_user", side_effect=lambda cmd: run_user_desk.append(list(cmd))):
            mod.restart_desktop_session()
        self.assertNotIn(["/usr/local/bin/mode-switch", "pcbox"], popens_desk)
        self.assertIn(["killall", "tint2"], calls_desk)
        self.assertEqual(run_user_desk, [["tint2"]])

    def test_dispatch_semantic_action_dual_mode(self):
        mod = self._load_daemon_with_env({})
        queued = []
        mode_switches = []
        ran_user = []
        clock = {"t": 1000.0}
        with mock.patch.object(mod.time, "time", side_effect=lambda: clock["t"]), \
             mock.patch.object(mod, "_queue_kodi_builtins", side_effect=lambda b, label="": queued.append((b, label))), \
             mock.patch.object(mod, "handle_mode_switch", side_effect=lambda m=None: mode_switches.append(m) or True), \
             mock.patch.object(mod, "run_as_user", side_effect=lambda cmd: ran_user.append(list(cmd))):
            self.assertEqual(mod.dispatch_semantic_action("mode:pcbox", True), "mode:pcbox")
            clock["t"] += 1.0
            self.assertEqual(mod.dispatch_semantic_action("kodi:free_tv", True), "kodi:free_tv")
            clock["t"] += 1.0
            self.assertEqual(mod.dispatch_semantic_action("kodi:home", True), "native_kodi")
            clock["t"] += 1.0
            self.assertEqual(mod.dispatch_semantic_action("pcbox:settings", False), "pcbox:settings")
            clock["t"] += 1.0
            self.assertEqual(mod.dispatch_semantic_action("kodi:free_tv", False), "ignored")
        self.assertEqual(mode_switches, ["pcbox"])
        self.assertIn("slyguy.pluto.tv.provider", queued[0][0][0])
        self.assertEqual(ran_user, [["/usr/local/bin/settings-gui"]])

    def test_parse_rc_keymap_toml_and_load_ir_keymap(self):
        mod = self._load_daemon_with_env({})
        keymap_path = REPO_ROOT / "assets" / "etc" / "rc_keymaps" / "btv_e9.toml"
        entries = mod.parse_rc_keymap_toml(str(keymap_path))
        by_sc = dict(entries)
        self.assertEqual(by_sc[0x40404D], mod.KEY_POWER)
        self.assertEqual(by_sc[0x404043], mod.KEY_MUTE)
        self.assertEqual(by_sc[0x404015], mod.KEY_VOLUP)
        self.assertEqual(by_sc[0x404018], mod.KEY_VOLUP)
        self.assertEqual(by_sc[0x40401C], mod.KEY_VOLDOWN)
        self.assertEqual(by_sc[0x404017], mod.KEY_VOLDOWN)
        self.assertEqual(by_sc[0x140], mod.KEY_POWER)
        self.assertEqual(len(mod._pack_keymap_entry(0x404015, mod.KEY_VOLUP, sc_len=8)), 40)
        self.assertEqual(len(mod._pack_keymap_entry(0x404015, mod.KEY_VOLUP, sc_len=4)), 40)

        fake_fcntl = mock.MagicMock()
        ioctl_calls = []

        def _fake_ioctl(fd, req, buf, mut=True):
            ioctl_calls.append((fd, req, bytes(buf[:8]), mut))
            if buf[1] == 8:
                raise OSError("force 4-byte fallback")
            return 0

        fake_fcntl.ioctl.side_effect = _fake_ioctl
        with mock.patch.object(mod, "fcntl", fake_fcntl), \
             mock.patch.object(mod.os, "open", return_value=99) as open_mock, \
             mock.patch.object(mod.os, "close") as close_mock:
            res = mod.load_ir_keymap(str(keymap_path), devices=["/dev/input/event0"])

        open_mock.assert_called_once()
        close_mock.assert_called_once_with(99)
        self.assertEqual(res["/dev/input/event0"], len(entries))
        self.assertEqual(len(ioctl_calls), len(entries) * 2)
        self.assertTrue(all(req == mod.EVIOCSKEYCODE_V2 for _, req, _, _ in ioctl_calls))

    def test_adjust_desktop_volume(self):
        mod = self._load_daemon_with_env({})
        ran = []
        with mock.patch.object(mod.shutil, "which", side_effect=lambda name: "/usr/bin/pactl" if name == "pactl" else None), \
             mock.patch.object(mod, "run_as_user", side_effect=lambda cmd: ran.append(list(cmd))):
            self.assertTrue(mod.adjust_desktop_volume("up"))
            self.assertTrue(mod.adjust_desktop_volume("down"))
            self.assertTrue(mod.adjust_desktop_volume("mute"))
            self.assertFalse(mod.adjust_desktop_volume("invalid"))
        self.assertEqual(ran[0], ["/usr/bin/pactl", "set-sink-volume", "@DEFAULT_SINK@", "+5%"])
        self.assertEqual(ran[1], ["/usr/bin/pactl", "set-sink-volume", "@DEFAULT_SINK@", "-5%"])
        self.assertEqual(ran[2], ["/usr/bin/pactl", "set-sink-mute", "@DEFAULT_SINK@", "toggle"])

        popens = []
        with mock.patch.object(mod.shutil, "which", side_effect=lambda name: "/usr/sbin/amixer" if name == "amixer" else None), \
             mock.patch.object(mod.subprocess, "Popen", side_effect=lambda cmd, **k: popens.append(list(cmd))):
            self.assertTrue(mod.adjust_desktop_volume("mute"))
        self.assertEqual(popens[0], ["/usr/sbin/amixer", "-c", "HDMI", "sset", "Master", "toggle"])

    def test_linuxtv_standby_pauses_mutes_and_poweroff_quits_kodi(self):
        mod = self._load_daemon_with_env({})
        rpc_calls = []
        popens = []

        def fake_rpc(method, params=None, timeout=1.5):
            rpc_calls.append((method, params))
            if method == "Player.GetActivePlayers":
                return {"id": 1, "jsonrpc": "2.0", "result": [{"playerid": 1, "type": "video"}]}
            return {"id": 1, "jsonrpc": "2.0", "result": "OK"}

        with mock.patch.object(mod, "is_linuxtv_mode", return_value=True), \
             mock.patch.object(mod, "_kodi_jsonrpc", side_effect=fake_rpc), \
             mock.patch.object(mod.subprocess, "Popen", side_effect=lambda cmd, **k: popens.append(list(cmd))), \
             mock.patch.object(mod.glob, "glob", return_value=[]):
            mod.set_hdmi_and_leds(False)
            self.assertEqual(
                rpc_calls,
                [
                    ("Player.GetActivePlayers", None),
                    ("Player.PlayPause", {"playerid": 1, "play": False}),
                    ("Application.SetMute", {"mute": True}),
                ],
            )
            rpc_calls.clear()
            mod.set_hdmi_and_leds(True)
            self.assertEqual(rpc_calls, [("Application.SetMute", {"mute": False})])

            rpc_calls.clear()
            mod._trigger_poweroff()
            self.assertEqual(
                rpc_calls,
                [
                    ("GUI.ShowNotification", {"title": "LinuxBox", "message": "Desligando...", "displaytime": 1500}),
                    ("Application.Quit", None),
                ],
            )
            self.assertIn(["/usr/local/bin/led-ctl", "--shutdown"], popens)
            self.assertIn(["/sbin/poweroff"], popens)

    def test_rapid_3tap_power_and_ir_ring_buffer(self):
        mod = self._load_daemon_with_env({"LINUXBOX_IR_POWER_ACTION": "standby_3tap_poweroff"})
        self.assertLessEqual(mod.MIN_POWER_TAP_GAP_SEC, 0.25)
        popens = []
        clock = {"t": 100.0}
        with mock.patch.object(mod.subprocess, "Popen", side_effect=lambda cmd, **k: popens.append(list(cmd))), \
             mock.patch.object(mod.time, "time", side_effect=lambda: clock["t"]), \
             mock.patch.object(mod.time, "sleep"), \
             mock.patch.object(mod, "_is_standby_active", side_effect=lambda: mod.in_standby), \
             mock.patch.object(mod.glob, "glob", return_value=[]):
            mod.handle_power_button()
            clock["t"] += 0.35
            mod.handle_power_button()
            clock["t"] += 0.35
            mod.handle_power_button()
        self.assertIn(["/usr/local/bin/led-ctl", "--shutdown"], popens)
        self.assertIn(["/sbin/poweroff"], popens)

        import tempfile
        with tempfile.TemporaryDirectory() as td:
            ev_path = Path(td) / "ir-last.json"
            mod.IR_EVENT_HISTORY.clear()
            for i in range(25):
                mod.record_ir_event(0x404012 + i, "KEY_CONFIG", "linuxtv", "kodi:accounts", "kodi:accounts", events_file=str(ev_path))
            saved = __import__("json").loads(ev_path.read_text(encoding="utf-8"))
            self.assertEqual(len(saved), 20)
            self.assertEqual(saved[-1]["key"], "KEY_CONFIG")


if __name__ == "__main__":
    unittest.main()
