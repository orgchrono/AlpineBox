import importlib.machinery
import importlib.util
import json
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
HW_PROBE_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "hw-probe"


def _load_hw_probe():
    loader = importlib.machinery.SourceFileLoader("linuxbox_hw_probe_test", str(HW_PROBE_PATH))
    spec = importlib.util.spec_from_loader("linuxbox_hw_probe_test", loader)
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


class TestHwProbe(unittest.TestCase):
    def test_classify_arm_platform_multi_soc_families(self):
        mod = _load_hw_probe()

        rk3229 = mod.classify_arm_platform(["rockchip,rk3229", "rockchip,rk322x-box"], "armv7l")
        self.assertEqual(rk3229["soc"], "RK3229")
        self.assertEqual(rk3229["arch"], "armv7")
        self.assertEqual(rk3229["uart_console"], "ttyS2,115200n8")

        rk3318 = mod.classify_arm_platform(["rockchip,rk3318"], "aarch64")
        self.assertEqual(rk3318["soc"], "RK3318")
        self.assertEqual(rk3318["arch"], "aarch64")
        self.assertEqual(rk3318["uart_console"], "ttyS2,1500000n8")

        h616 = mod.classify_arm_platform(["allwinner,sun50i-h616"], "aarch64")
        self.assertEqual(h616["soc"], "H616")
        self.assertEqual(h616["soc_family"], "allwinner")
        self.assertEqual(h616["lba_idbloader"], 16)
        self.assertEqual(h616["uart_console"], "ttyS0,115200n8")

        s905x3 = mod.classify_arm_platform(["amlogic,meson-sm1", "amlogic,s905x3"], "aarch64")
        self.assertEqual(s905x3["soc"], "S905X3")
        self.assertEqual(s905x3["soc_family"], "amlogic")
        self.assertEqual(s905x3["lba_idbloader"], 1)
        self.assertEqual(s905x3["uart_console"], "ttyAML0,115200n8")

        bcm = mod.classify_arm_platform(["brcm,bcm2711"], "aarch64")
        self.assertEqual(bcm["soc"], "BCM2711")
        self.assertEqual(bcm["soc_family"], "broadcom")

        gen64 = mod.classify_arm_platform(["vendor,unknown-board"], "aarch64")
        self.assertEqual(gen64["arch"], "aarch64")
        self.assertEqual(gen64["soc"], "ARM64-TVBox")

    def test_render_scaffold_toml_dev_mode_and_remote_export(self):
        mod = _load_hw_probe()
        probe = {
            "model": "Tanix TX6s H616",
            "compatible": ["allwinner,sun50i-h616"],
            "uname_arch": "aarch64",
            "ram_mb": 2048,
            "storage_kind": "emmc",
            "blocks": ["mmcblk2(14.5GiB:emmc)"],
            "mac_ouis": ["10:20:30"],
            "wifi_hints": ["rtl8189ftv"],
            "led_inspect": {
                "protected": [{"chip": "gpiochip0", "line": 3, "consumer": "ir-rx"}],
                "known_leds": [],
                "free_unclaimed": [],
            },
        }
        toml_txt = mod.render_board_scaffold_toml(probe)
        parsed = tomllib.loads(toml_txt)
        self.assertEqual(parsed["soc"], "H616")
        self.assertEqual(parsed["arch"], "aarch64")
        self.assertEqual(parsed["ram_mb"], 2048)
        self.assertEqual(parsed["boot"]["cma_mb"], 256)
        self.assertEqual(parsed["memory"]["default_zram_mb"], 512)
        self.assertEqual(parsed["wifi"]["chip"], "rtl8189ftv")
        self.assertEqual(parsed["protected_gpios"][0]["line"], 3)

        summary = mod.format_probe_text({**probe, **mod.classify_arm_platform(probe["compatible"], "aarch64")})
        self.assertIn("H616", summary)
        self.assertIn("2048 MiB", summary)

        with tempfile.TemporaryDirectory() as td:
            td_p = Path(td)
            dev_p = td_p / "dev-mode.json"
            self.assertFalse(mod.load_dev_mode(dev_p)["enabled"])
            saved = mod.save_dev_mode({"enabled": True, "kodi_debug_osd": True}, dev_p, apply_kodi=False)
            self.assertTrue(saved["enabled"])
            self.assertTrue(saved["kodi_debug_osd"])
            self.assertTrue(mod.load_dev_mode(dev_p)["enabled"])

            rem_json = td_p / "remote.json"
            act_json = td_p / "ir-actions.json"
            ovr_json = td_p / "ir-overrides.json"
            rem_json.write_text(
                json.dumps({"protocol": "nec", "variant": "nec", "power_scancodes": [0x40404D], "scancodes": {"0x40404d": "KEY_POWER"}}),
                encoding="utf-8",
            )
            act_json.write_text(
                json.dumps({"linuxtv": {"KEY_POWER": "power:standby_3tap_poweroff"}, "pcbox": {"KEY_POWER": "power:standby_3tap_poweroff"}}),
                encoding="utf-8",
            )
            ovr_json.write_text(
                json.dumps(
                    {
                        "version": 1,
                        "bindings": {"linuxtv": {"0x123456": "kodi:disney"}, "pcbox": {}, "global": {}},
                        "scancodes": {"0x123456": {"keycode": 0, "key_name": "", "protocol": "nec"}},
                    }
                ),
                encoding="utf-8",
            )
            exported = mod.export_merged_remote_toml(
                remote_id="tx6s-nec",
                remote_json_path=rem_json,
                actions_json_path=act_json,
                overrides_json_path=ovr_json,
            )
            rem_parsed = tomllib.loads(exported)
            self.assertEqual(rem_parsed["id"], "tx6s-nec")
            self.assertIn("0x123456", rem_parsed["scancodes"])
            self.assertEqual(rem_parsed["actions"]["linuxtv"][rem_parsed["scancodes"]["0x123456"]], "kodi:disney")


if __name__ == "__main__":
    unittest.main()
