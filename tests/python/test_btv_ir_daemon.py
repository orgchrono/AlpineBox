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


if __name__ == "__main__":
    unittest.main()
