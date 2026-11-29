import importlib.machinery
import importlib.util
import os
import struct
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest import mock

if "fcntl" not in sys.modules:
    try:
        import fcntl  # noqa: F401
    except ImportError:
        sys.modules["fcntl"] = types.SimpleNamespace(ioctl=lambda *a, **kw: 0)

REPO_ROOT = Path(__file__).resolve().parents[2]
LED_CTL_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "btv-led-ctl"

loader = importlib.machinery.SourceFileLoader("btv_led_ctl", str(LED_CTL_PATH))
spec = importlib.util.spec_from_loader("btv_led_ctl", loader)
btv_led_ctl = importlib.util.module_from_spec(spec)
loader.exec_module(btv_led_ctl)


SAMPLE_PINMUX = """
Pinmux settings per pin
Format: pin (name): mux_owner gpio_owner hog?
pin 0 (gpio0-0): (MUX UNCLAIMED) gpio0:0
pin 6 (gpio0-6): 200a0000.hdmi (GPIO UNCLAIMED) function hdmi group hdmii2c-xfer
pin 43 (gpio1-11): 110b0030.rockchip-ir-receiver gpio1:43 function ir group ir-int
pin 75 (gpio2-11): (MUX UNCLAIMED) (GPIO UNCLAIMED)
pin 117 (gpio3-21): (MUX UNCLAIMED) gpio3:117
"""

SAMPLE_DEBUG_GPIO = """
gpiochip0: 32 GPIOs, parent: platform/11110000.gpio, gpio0:
 gpio-0   (                    |btv-led             ) out hi 

gpiochip1: 32 GPIOs, parent: platform/11120000.gpio, gpio1:
 gpio-3   (                    |spk-en              ) out lo 
 gpio-11  (                    |110b0030.rockchip-ir) in  hi IRQ ACTIVE LOW

gpiochip2: 32 GPIOs, parent: platform/11130000.gpio, gpio2:
 gpio-11  (                    |vdd-hdmi-phy        ) out lo ACTIVE LOW

gpiochip3: 32 GPIOs, parent: platform/11140000.gpio, gpio3:
 gpio-21  (                    |btv-led             ) out hi 
"""

SAMPLE_PINCONF = """
pin 0 (gpio0-0): input bias pull up (1 ohms), output drive strength (4 mA), pin output (1 level)
pin 117 (gpio3-21): input bias disabled, output drive strength (4 mA), pin output (1 level)
"""


class TestBtvLedCtl(unittest.TestCase):
    def test_load_config_parses_truth_table_and_blocks_protected_pins(self):
        ini = """
[global]
power_mode = lime
net_mode = activity
intensity_pct = 90

[protected]
pins = gpiochip2:11,gpiochip3:20

[state.lime]
pins = gpiochip3:21=high,gpiochip0:0=hiz,gpiochip2:11=low

[state.bad]
pins = gpiochip9:1=high,gpiochip0:99=low
"""
        with tempfile.NamedTemporaryFile("w", delete=False, encoding="utf-8") as tmp:
            tmp.write(ini)
            tmp_path = tmp.name
        try:
            cfg = btv_led_ctl.load_config(tmp_path)
            self.assertEqual(cfg["power_mode"], "lime")
            self.assertIn(("gpiochip2", 11), cfg["protected"])
            self.assertIn("lime", cfg["states"])
            self.assertEqual(
                cfg["states"]["lime"],
                [
                    {"chip": "gpiochip3", "line": 21, "state": "high"},
                    {"chip": "gpiochip0", "line": 0, "state": "hiz"},
                ],
            )
            self.assertNotIn("bad", cfg["states"])
        finally:
            os.unlink(tmp_path)

    def test_parsers_and_deterministic_classification(self):
        pinmux = btv_led_ctl.parse_pinmux_pins(SAMPLE_PINMUX)
        debug_gpio = btv_led_ctl.parse_debug_gpio(SAMPLE_DEBUG_GPIO)
        pinconf = btv_led_ctl.parse_pinconf_pins(SAMPLE_PINCONF)

        self.assertIsNone(pinmux[("gpiochip0", 0)]["mux_owner"])
        self.assertEqual(pinmux[("gpiochip0", 6)]["mux_owner"], "200a0000.hdmi")
        self.assertEqual(debug_gpio[("gpiochip1", 3)]["consumer"], "spk-en")
        self.assertEqual(debug_gpio[("gpiochip0", 0)]["direction"], "out")

        protected = {("gpiochip2", 11), ("gpiochip1", 3)}
        cls = btv_led_ctl.classify_pins(protected, pinmux, debug_gpio, pinconf)

        mux_keys = {(x["chip"], x["line"]) for x in cls["mux_claimed"]}
        prot_keys = {(x["chip"], x["line"]) for x in cls["protected"]}
        cand_keys = [(x["chip"], x["line"]) for x in cls["known_led_candidates"]]

        self.assertIn(("gpiochip0", 6), mux_keys)
        self.assertIn(("gpiochip1", 11), mux_keys)
        self.assertIn(("gpiochip2", 11), prot_keys)
        self.assertNotIn(("gpiochip2", 11), set(cand_keys))
        # Both gpiochip3:21 and gpiochip0:0 are held by 'btv-led' and MUST remain LED candidates
        self.assertIn(("gpiochip3", 21), cand_keys)
        self.assertIn(("gpiochip0", 0), cand_keys)
        # Overlay priority puts gpiochip3:21 ahead of gpiochip0:0
        self.assertLess(cand_keys.index(("gpiochip3", 21)), cand_keys.index(("gpiochip0", 0)))

    def test_gpio_client_tri_state_and_protected_refusal(self):
        ioctls = []
        closed_fds = []

        def fake_ioctl(_fd, req_code, buf):
            ioctls.append((req_code, bytes(buf)))
            if req_code == btv_led_ctl.GPIO_GET_LINEHANDLE_IOCTL:
                # Write synthetic handle fd=77 at offset 360
                struct.pack_into("<i", buf, 360, 77 + len(ioctls))
            return 0

        client = btv_led_ctl.GpioClient({("gpiochip2", 11)})
        self.assertFalse(client.set_state("gpiochip2", 11, "low"))
        self.assertFalse(client.set_state("gpiochip0", 0, "invalid"))

        with mock.patch.object(btv_led_ctl.os.path, "exists", return_value=True), \
             mock.patch.object(btv_led_ctl.os, "open", return_value=10), \
             mock.patch.object(btv_led_ctl.os, "close", side_effect=lambda fd: closed_fds.append(fd)), \
             mock.patch.object(btv_led_ctl.fcntl, "ioctl", side_effect=fake_ioctl):
            # Request OUTPUT high
            self.assertTrue(client.set_state("gpiochip0", 0, "high"))
            self.assertEqual(client.handle_dirs[("gpiochip0", 0)], "out")
            # Reuse OUTPUT handle for low
            self.assertTrue(client.set_state("gpiochip0", 0, "low"))
            self.assertEqual(ioctls[-1][0], btv_led_ctl.GPIOHANDLE_SET_LINE_VALUES_IOCTL)
            # Switch to INPUT (hiz): closes output handle and opens input handle
            self.assertTrue(client.set_state("gpiochip0", 0, "hiz"))
            self.assertEqual(client.handle_dirs[("gpiochip0", 0)], "in")
            last_flags = struct.unpack_from("<I", ioctls[-1][1], 256)[0]
            self.assertEqual(last_flags, btv_led_ctl.GPIOHANDLE_REQUEST_INPUT)
            client.close_all()
            self.assertEqual(client.handles, {})


if __name__ == "__main__":
    unittest.main()
