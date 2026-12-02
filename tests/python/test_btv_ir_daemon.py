import importlib.machinery
import importlib.util
import sys
import unittest
from pathlib import Path
from unittest import mock

REPO_ROOT = Path(__file__).resolve().parents[2]
DAEMON_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "btv-ir-mouse-daemon"


class TestBtvIrMouseDaemon(unittest.TestCase):
    def test_maskrom_wipe_blocked_when_disabled_in_ssot(self):
        with mock.patch.dict("os.environ", {}, clear=False):
            loader = importlib.machinery.SourceFileLoader("btv_ir_mouse_daemon", str(DAEMON_PATH))
            spec = importlib.util.spec_from_loader("btv_ir_mouse_daemon", loader)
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
        loader = importlib.machinery.SourceFileLoader("btv_ir_mouse_daemon", str(DAEMON_PATH))
        spec = importlib.util.spec_from_loader("btv_ir_mouse_daemon", loader)
        mod = importlib.util.module_from_spec(spec)
        with mock.patch.object(sys, "platform", sys.platform):
            orig_exists = mod.__dict__.get("__name__")
            loader.exec_module(mod)
        mod.IR_POWER_ACTION = extra_env.get("BTV_IR_POWER_ACTION", "standby_3tap_poweroff")
        mod.TRIPLE_TAP_WINDOW_SEC = float(extra_env.get("BTV_POWER_TRIPLE_TAP_WINDOW_MS", "2500")) / 1000.0
        mod.in_standby = False
        mod.last_power_ts = 0.0
        mod.power_tap_count = 0
        return mod

    def test_power_button_standby_toggle_3tap_poweroff_and_shutdown_led(self):
        mod = self._load_daemon_with_env({"BTV_IR_POWER_ACTION": "standby_3tap_poweroff"})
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
            self.assertEqual(popens[-1], ["/usr/local/bin/btv-led-ctl", "--standby"])

            # 2nd tap -> wake
            clock["t"] += 1.0
            mod.handle_power_button()
            self.assertFalse(mod.in_standby)
            standby_state["val"] = "wake"
            self.assertEqual(popens[-1], ["/usr/local/bin/btv-led-ctl", "--wake"])

            # 3rd tap inside window -> --shutdown (NOT --standby) + /sbin/poweroff
            clock["t"] += 1.0
            mod.handle_power_button()
            self.assertIn(["/usr/local/bin/btv-led-ctl", "--shutdown"], popens)
            self.assertIn(["/sbin/poweroff"], popens)

        # standby_toggle mode never calls /sbin/poweroff even on 4 taps
        mod_toggle = self._load_daemon_with_env({"BTV_IR_POWER_ACTION": "standby_toggle"})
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
        mod_po = self._load_daemon_with_env({"BTV_IR_POWER_ACTION": "poweroff"})
        po_calls = []
        with mock.patch.object(mod_po.subprocess, "Popen", side_effect=lambda cmd, **k: po_calls.append(list(cmd))), \
             mock.patch.object(mod_po.time, "time", return_value=300.0), \
             mock.patch.object(mod_po.time, "sleep"):
            mod_po.handle_power_button()
            self.assertIn(["/usr/local/bin/btv-led-ctl", "--shutdown"], po_calls)
            self.assertIn(["/sbin/poweroff"], po_calls)

    def test_physical_button_short_press_exits_linuxtv_to_desktop(self):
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
            self.assertEqual(toggled[-1], ["/usr/local/bin/btv-mode-switch", "desktop"])
            # Debounce < 2.0s ignora clique repetido
            clock["t"] += 1.0
            self.assertFalse(mod.handle_mode_toggle())
            self.assertEqual(len(toggled), 1)
            # Apos 2.0s alterna desktop -> linuxtv
            state["ltv"] = False
            clock["t"] += 2.0
            self.assertTrue(mod.handle_mode_toggle())
            self.assertEqual(toggled[-1], ["/usr/local/bin/btv-mode-switch", "linuxtv"])

        src = DAEMON_PATH.read_text(encoding="utf-8")
        main_src = src[src.find("def main():"):]
        self.assertLess(main_src.find("code == KEY_TV"), main_src.find("if is_linuxtv_mode():"))

        popens_ltv = []
        calls_ltv = []
        run_user_ltv = []
        with mock.patch.object(mod, "is_linuxtv_mode", return_value=True), \
             mock.patch.object(mod.subprocess, "Popen", side_effect=lambda cmd, **k: popens_ltv.append(list(cmd))), \
             mock.patch.object(mod.subprocess, "call", side_effect=lambda cmd, **k: calls_ltv.append(list(cmd))), \
             mock.patch.object(mod, "run_as_user", side_effect=lambda cmd: run_user_ltv.append(list(cmd))):
            mod.restart_desktop_session()
        self.assertIn(["/usr/local/bin/btv-mode-switch", "desktop"], popens_ltv)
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
        self.assertNotIn(["/usr/local/bin/btv-mode-switch", "desktop"], popens_desk)
        self.assertIn(["killall", "tint2"], calls_desk)
        self.assertEqual(run_user_desk, [["tint2"]])


if __name__ == "__main__":
    unittest.main()
