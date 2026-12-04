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
LED_CTL_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "led-ctl"

loader = importlib.machinery.SourceFileLoader("linuxbox_led_ctl", str(LED_CTL_PATH))
spec = importlib.util.spec_from_loader("linuxbox_led_ctl", loader)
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

    def test_critical_bus_pins_reserved_and_blocked(self):
        unclaimed_emmc_pinmux = """
Pinmux settings per pin
pin 50 (gpio1-18): (MUX UNCLAIMED) (GPIO UNCLAIMED)
pin 54 (gpio1-22): (MUX UNCLAIMED) (GPIO UNCLAIMED)
pin 56 (gpio1-24): (MUX UNCLAIMED) (GPIO UNCLAIMED)
pin 71 (gpio2-7): (MUX UNCLAIMED) (GPIO UNCLAIMED)
pin 73 (gpio2-9): (MUX UNCLAIMED) (GPIO UNCLAIMED)
"""
        pinmux = btv_led_ctl.parse_pinmux_pins(unclaimed_emmc_pinmux)
        cls = btv_led_ctl.classify_pins(set(), pinmux, {}, {})
        bus_keys = {(x["chip"], x["line"]) for x in cls["bus_reserved"]}
        cand_keys = {(x["chip"], x["line"]) for x in cls["known_led_candidates"]}
        free_keys = {(x["chip"], x["line"]) for x in cls["free_unclaimed"]}

        for critical in (("gpiochip1", 18), ("gpiochip1", 22), ("gpiochip1", 24), ("gpiochip2", 7)):
            self.assertIn(critical, bus_keys)
            self.assertNotIn(critical, cand_keys)
            self.assertNotIn(critical, free_keys)
        self.assertIn(("gpiochip2", 9), cand_keys)

        client = btv_led_ctl.GpioClient(set())
        self.assertFalse(client.set_state("gpiochip1", 22, "low"))
        self.assertFalse(client.set_state("gpiochip2", 7, "high"))
        self.assertFalse(client.set_state("gpiochip1", 25, "hiz"))

    def test_parse_led_observation_multi_window(self):
        base = {"power": "green", "net": "green"}

        same = btv_led_ctl.parse_led_observation(".", base)
        self.assertEqual(same["action"], "same")
        self.assertFalse(same["changed"])

        blackout = btv_led_ctl.parse_led_observation("x", base)
        self.assertEqual(blackout["action"], "obs")
        self.assertEqual(blackout["power"], "off")
        self.assertEqual(blackout["net"], "off")
        self.assertTrue(blackout["all_off"])
        self.assertTrue(blackout["changed"])
        self.assertEqual(blackout["changed_windows"], ["power", "net"])

        pwr_weak = btv_led_ctl.parse_led_observation("p=w", base)
        self.assertEqual(pwr_weak["power"], "red_weak")
        self.assertEqual(pwr_weak["net"], "green")
        self.assertEqual(pwr_weak["changed_windows"], ["power"])

        both = btv_led_ctl.parse_led_observation("p=l n=a", base)
        self.assertEqual(both["power"], "lime")
        self.assertEqual(both["net"], "orange")
        self.assertEqual(both["changed_windows"], ["power", "net"])

        custom = btv_led_ctl.parse_led_observation("p=amber_dim", base)
        self.assertEqual(custom["power"], "amber_dim")

        invalid_bare = btv_led_ctl.parse_led_observation("l", base, default_window=None)
        self.assertEqual(invalid_bare["action"], "invalid")

        net_bare = btv_led_ctl.parse_led_observation("a", {"power": "green", "net": "off"}, default_window="net")
        self.assertEqual(net_bare["action"], "obs")
        self.assertEqual(net_bare["net"], "orange")
        self.assertEqual(net_bare["changed_windows"], ["net"])

        for code, act in (
            ("r", "repeat"),
            ("u", "undo"),
            ("?", "help"),
            ("q", "quit"),
            ("c", "compare"),
            ("d", "compare"),
            ("comparar", "compare"),
            ("duvida", "compare"),
        ):
            self.assertEqual(btv_led_ctl.parse_led_observation(code, base)["action"], act)

    def test_classify_pin_scopes_no_truncation_and_off_capture(self):
        records = [
            {
                "chip": "gpiochip3",
                "line": 21,
                "observations": {
                    "low": {"power": "off", "net": "off", "all_off": False, "changed": True, "changed_windows": ["power"]},
                    "high": {"power": "green", "net": "off", "all_off": False, "changed": True, "changed_windows": ["power"]},
                },
            },
            {
                "chip": "gpiochip0",
                "line": 0,
                "observations": {
                    "hiz": {"power": "lime", "net": "off", "all_off": False, "changed": True, "changed_windows": ["power"]},
                },
            },
            {
                "chip": "gpiochip0",
                "line": 5,
                "observations": {
                    "low": {"power": "red_weak", "net": "off", "all_off": False, "changed": True, "changed_windows": ["power"]},
                },
            },
            {
                "chip": "gpiochip2",
                "line": 9,
                "observations": {
                    "high": {"power": "green", "net": "green", "all_off": False, "changed": True, "changed_windows": ["net"]},
                },
            },
            {
                "chip": "gpiochip2",
                "line": 14,
                "observations": {
                    "high": {"power": "green", "net": "orange", "all_off": False, "changed": True, "changed_windows": ["net"]},
                },
            },
            {
                "chip": "gpiochip3",
                "line": 1,
                "observations": {
                    "low": {"power": "off", "net": "off", "all_off": True, "changed": True, "changed_windows": ["power", "net"]},
                },
            },
        ]
        scopes = btv_led_ctl.classify_pin_scopes(records)
        self.assertEqual(len(scopes["power"]), 3)
        self.assertEqual(len(scopes["net"]), 2)
        self.assertEqual(len(scopes["global"]), 1)

    def test_synthesize_led_states_and_multi_window_snapshot(self):
        observations = [
            {
                "group": "power",
                "color": "green",
                "pins": [
                    {"chip": "gpiochip3", "line": 21, "state": "high"},
                    {"chip": "gpiochip0", "line": 0, "state": "hiz"},
                ],
            },
            {
                "group": "power",
                "color": "green",
                "pins": [
                    {"chip": "gpiochip3", "line": 21, "state": "high"},
                    {"chip": "gpiochip0", "line": 0, "state": "high"},
                ],
            },
            {
                "group": "power",
                "color": "lime",
                "pins": [
                    {"chip": "gpiochip3", "line": 21, "state": "high"},
                    {"chip": "gpiochip0", "line": 0, "state": "hiz"},
                ],
            },
            {
                "group": "power",
                "color": "off",
                "pins": [
                    {"chip": "gpiochip3", "line": 21, "state": "low"},
                    {"chip": "gpiochip0", "line": 0, "state": "high"},
                ],
            },
            {
                "group": "net",
                "color": "orange",
                "pins": [
                    {"chip": "gpiochip2", "line": 9, "state": "high"},
                    {"chip": "gpiochip2", "line": 14, "state": "high"},
                ],
            },
            {
                "group": "net",
                "color": "off",
                "pins": [
                    {"chip": "gpiochip2", "line": 9, "state": "low"},
                    {"chip": "gpiochip2", "line": 14, "state": "low"},
                ],
            },
        ]
        synthesized, alts = btv_led_ctl.synthesize_led_states(observations)
        by_name = {s["name"]: s for s in synthesized}

        # Prefers 0-HiZ active recipe over HiZ for green, while storing alternative
        self.assertEqual(by_name["green"]["pins"][1]["state"], "high")
        self.assertIn("green", alts)
        self.assertIn("power_off", by_name)
        self.assertEqual(by_name["power_off"]["group"], "power")
        self.assertIn("net_orange", by_name)
        self.assertEqual(by_name["net_orange"]["group"], "net")
        self.assertIn("net_off", by_name)
        self.assertIn("off", by_name)
        self.assertEqual(by_name["off"]["group"], "all")
        self.assertEqual(by_name["off"]["color"], "all_off")
        self.assertEqual(len(by_name["off"]["pins"]), 4)

        # Verify load_config + orthogonal apply_snapshot for power=lime + net=activity_orange
        ini = """
[global]
power_mode = lime
net_mode = activity_orange
intensity_pct = 100

[protected]
pins = gpiochip2:11

[state.lime]
group = power
color = lime
pins = gpiochip3:21=high,gpiochip0:0=hiz

[state.net_orange]
group = net
color = orange
pins = gpiochip2:9=high,gpiochip2:14=high

[state.off]
group = all
color = all_off
pins = gpiochip3:21=low,gpiochip0:0=high,gpiochip2:9=low,gpiochip2:14=low
"""
        with tempfile.NamedTemporaryFile("w", delete=False, encoding="utf-8") as tmp:
            tmp.write(ini)
            tmp_path = tmp.name
        try:
            cfg = btv_led_ctl.load_config(tmp_path)
            calls = []
            fake_gpio = types.SimpleNamespace(set_state=lambda c, l, s: calls.append((c, l, s)) or True)
            btv_led_ctl.apply_snapshot(cfg, fake_gpio, state_override="wake", blink_phase=True, carrier=True)
            self.assertIn(("gpiochip3", 21, "high"), calls)
            self.assertIn(("gpiochip0", 0, "hiz"), calls)
            self.assertIn(("gpiochip2", 9, "high"), calls)
            self.assertIn(("gpiochip2", 14, "high"), calls)

            calls_off = []
            cfg["power_mode"] = "off"
            fake_gpio_off = types.SimpleNamespace(set_state=lambda c, l, s: calls_off.append((c, l, s)) or True)
            btv_led_ctl.apply_snapshot(cfg, fake_gpio_off, state_override="wake", blink_phase=True, carrier=True)
            self.assertEqual(len(calls_off), 4)
        finally:
            os.unlink(tmp_path)

    def test_confirm_observation_feedback_and_ab_reversion(self):
        same_obs = {"action": "same", "power": "green", "net": "off", "changed": False, "changed_windows": []}
        prompts = []
        compares = []
        reverts = []
        dec, _ = btv_led_ctl.confirm_observation_interactive(
            same_obs,
            [{"chip": "gpiochip3", "line": 21, "state": "high"}],
            None,
            compare_fn=lambda: compares.append(1),
            revert_fn=lambda: reverts.append(1),
            prompt_fn=lambda p: prompts.append(p) or "s",
        )
        self.assertEqual(dec, "accept")
        self.assertEqual(prompts, [])

        non_empty = {
            "action": "obs",
            "power": "lime",
            "net": "off",
            "changed": True,
            "changed_windows": ["power"],
        }
        answers_ab = iter(["c", "s"])
        dec2, parsed2 = btv_led_ctl.confirm_observation_interactive(
            non_empty,
            [{"chip": "gpiochip0", "line": 0, "state": "hiz"}],
            None,
            compare_fn=lambda: compares.append(1),
            revert_fn=lambda: reverts.append(1),
            prompt_fn=lambda _p: next(answers_ab),
        )
        self.assertEqual(dec2, "accept")
        self.assertEqual(parsed2["power"], "lime")
        self.assertEqual(len(compares), 1)
        self.assertEqual(len(reverts), 0)

        dec3, parsed3 = btv_led_ctl.confirm_observation_interactive(
            non_empty,
            [{"chip": "gpiochip0", "line": 0, "state": "hiz"}],
            None,
            compare_fn=lambda: compares.append(1),
            revert_fn=lambda: reverts.append(1),
            prompt_fn=lambda _p: "n",
        )
        self.assertEqual(dec3, "reject")
        self.assertIsNone(parsed3)
        self.assertEqual(len(reverts), 1)

    def test_semantic_coverage_runtime_and_kernel_unbind(self):
        cov_partial = btv_led_ctl.semantic_coverage_report(
            {"green": [], "lime": [], "custom_unused": []},
            semantics=btv_led_ctl.DEFAULT_SEMANTICS,
        )
        self.assertIn("standby", cov_partial["unmapped_roles"])
        self.assertIn("net_down", cov_partial["unmapped_roles"])
        self.assertIn("custom_unused", cov_partial["unused_states"])

        ini = """
[global]
power_mode = green_pure
net_mode = activity
intensity_pct = 100

[protected]
pins = gpiochip2:11

[state.green]
group = power
color = green
pins = gpiochip3:21=high,gpiochip0:0=high

[state.lime]
group = power
color = lime
pins = gpiochip3:21=high,gpiochip0:0=hiz

[state.red_weak]
group = power
color = red_weak
pins = gpiochip3:21=low,gpiochip0:0=hiz

[state.orange]
group = power
color = orange
pins = gpiochip3:21=high,gpiochip0:0=low

[state.red_strong]
group = power
color = red_strong
pins = gpiochip3:21=low,gpiochip0:0=low

[state.power_off]
group = power
color = off
pins = gpiochip3:21=low,gpiochip0:0=high

[state.net_green]
group = net
color = green
pins = gpiochip2:9=high,gpiochip2:14=low

[state.net_lime]
group = net
color = lime
pins = gpiochip2:9=high,gpiochip2:14=hiz

[state.net_orange]
group = net
color = orange
pins = gpiochip2:9=high,gpiochip2:14=high

[state.net_red_strong]
group = net
color = red_strong
pins = gpiochip2:9=low,gpiochip2:14=high

[state.net_off]
group = net
color = off
pins = gpiochip2:9=low,gpiochip2:14=low

[state.off]
group = all
color = all_off
pins = gpiochip3:21=low,gpiochip0:0=high,gpiochip2:9=low,gpiochip2:14=low

[semantics]
booting = blink:green
online = green
busy = lime
warning = orange
standby = red_weak
shutdown = red_strong
night = off
net_eth_idle = net_green
net_eth_txrx = blink:net_green
net_wifi_idle = net_lime
net_wifi_txrx = blink:net_lime
net_degraded = net_orange
net_down = net_red_strong
net_off = net_off
"""
        with tempfile.NamedTemporaryFile("w", delete=False, encoding="utf-8") as tmp:
            tmp.write(ini)
            tmp_path = tmp.name
        try:
            cfg = btv_led_ctl.load_config(tmp_path)
            cov_full = btv_led_ctl.semantic_coverage_report(
                cfg["states"], cfg["state_meta"], cfg["semantics"]
            )
            self.assertEqual(cov_full["unmapped_roles"], [])

            def capture(
                mode,
                blink=True,
                carrier=True,
                has_ipv4=True,
                txrx=False,
                transport="wired",
                net_status=None,
                power_warning=False,
            ):
                calls = {}
                fg = types.SimpleNamespace(
                    set_state=lambda c, l, s: calls.__setitem__((c, l), s) or True
                )
                btv_led_ctl.apply_snapshot(
                    cfg,
                    fg,
                    state_override=mode,
                    blink_phase=blink,
                    carrier=carrier,
                    has_ipv4=has_ipv4,
                    txrx_active=txrx,
                    transport=transport,
                    net_status=net_status,
                    power_warning=power_warning,
                )
                return calls

            boot_on = capture("booting", blink=True, carrier=False)
            self.assertEqual(boot_on[("gpiochip3", 21)], "high")
            self.assertEqual(boot_on[("gpiochip2", 9)], "low")
            self.assertEqual(boot_on[("gpiochip2", 14)], "low")

            boot_off = capture("booting", blink=False, carrier=True, has_ipv4=True)
            self.assertEqual(boot_off[("gpiochip3", 21)], "low")
            self.assertEqual(boot_off[("gpiochip2", 9)], "low")
            self.assertEqual(boot_off[("gpiochip2", 14)], "low")
            self.assertEqual(capture("busy")[("gpiochip0", 0)], "hiz")

            warn_calls = capture("warning")
            self.assertEqual(warn_calls[("gpiochip3", 21)], "high")
            self.assertEqual(warn_calls[("gpiochip0", 0)], "low")

            thermal_calls = capture("wake", power_warning=True)
            self.assertEqual(thermal_calls[("gpiochip3", 21)], "high")
            self.assertEqual(thermal_calls[("gpiochip0", 0)], "low")

            standby_calls = capture("standby")
            self.assertEqual(standby_calls[("gpiochip3", 21)], "low")
            self.assertEqual(standby_calls[("gpiochip0", 0)], "hiz")
            self.assertEqual(standby_calls[("gpiochip2", 9)], "low")
            self.assertEqual(standby_calls[("gpiochip2", 14)], "low")

            shut_calls = capture("shutdown")
            self.assertEqual(shut_calls[("gpiochip3", 21)], "low")
            self.assertEqual(shut_calls[("gpiochip0", 0)], "low")
            self.assertEqual(shut_calls[("gpiochip2", 14)], "low")

            night_calls = capture("night")
            self.assertEqual(night_calls[("gpiochip3", 21)], "low")
            self.assertEqual(night_calls[("gpiochip0", 0)], "high")

            # Wired OK idle vs Wi-Fi OK idle vs degraded orange vs down red_strong
            eth_calls = capture("wake", carrier=True, has_ipv4=True, transport="wired")
            self.assertEqual(eth_calls[("gpiochip2", 9)], "high")
            self.assertEqual(eth_calls[("gpiochip2", 14)], "low")

            wifi_calls = capture("wake", carrier=True, has_ipv4=True, transport="wifi")
            self.assertEqual(wifi_calls[("gpiochip2", 9)], "high")
            self.assertEqual(wifi_calls[("gpiochip2", 14)], "hiz")

            wifi_blink_off = capture(
                "wake", blink=False, carrier=True, has_ipv4=True, txrx=True, transport="wifi"
            )
            self.assertEqual(wifi_blink_off[("gpiochip2", 9)], "low")
            self.assertEqual(wifi_blink_off[("gpiochip2", 14)], "low")

            deg_calls = capture("wake", carrier=True, has_ipv4=False)
            self.assertEqual(deg_calls[("gpiochip2", 9)], "high")
            self.assertEqual(deg_calls[("gpiochip2", 14)], "high")

            down_calls = capture("wake", carrier=False, has_ipv4=False)
            self.assertEqual(down_calls[("gpiochip2", 9)], "low")
            self.assertEqual(down_calls[("gpiochip2", 14)], "high")

            # Fallback when net_lime is uncalibrated -> wifi falls back cleanly to net_green
            del cfg["states"]["net_lime"]
            self.assertEqual(
                btv_led_ctl._resolve_net_state(
                    cfg, "activity", True, True, has_ipv4=True, transport="wifi", net_status="ok"
                ),
                "net_green",
            )
        finally:
            os.unlink(tmp_path)

        with tempfile.TemporaryDirectory() as tmpdir:
            drv = os.path.join(tmpdir, "drv")
            leds_cls = os.path.join(tmpdir, "leds")
            os.makedirs(drv)
            os.makedirs(leds_cls)
            open(os.path.join(drv, "gpio-leds"), "w", encoding="utf-8").close()
            unbind_file = os.path.join(drv, "unbind")
            with open(unbind_file, "w", encoding="utf-8"):
                pass

            self.assertTrue(btv_led_ctl.release_kernel_gpio_leds(driver_dir=drv, leds_class_dir=leds_cls))
            with open(unbind_file, "r", encoding="utf-8") as fh:
                self.assertEqual(fh.read(), "gpio-leds")

            with open(unbind_file, "w", encoding="utf-8"):
                pass
            with mock.patch.object(btv_led_ctl.os, "listdir", return_value=["btv:green:power"]):
                self.assertFalse(btv_led_ctl.release_kernel_gpio_leds(driver_dir=drv, leds_class_dir=leds_cls))
            with open(unbind_file, "r", encoding="utf-8") as fh:
                self.assertEqual(fh.read(), "")

    def test_net_route_wifi_vs_wired_health_and_calibrate_args(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            route_file = os.path.join(tmpdir, "route")
            with open(route_file, "w", encoding="utf-8") as fh:
                fh.write(
                    "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n"
                    "wlan0\t00000000\t0164A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n"
                    "eth0\t0064A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n"
                    "eth0\t00000000\t0164A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n"
                )
            self.assertEqual(
                btv_led_ctl.read_default_route_ifaces(route_file),
                ["eth0", "wlan0"],
            )

        both_ifaces = {
            "eth0": {"kind": "wired", "carrier": True, "operstate": "up", "bytes": 1000},
            "wlan0": {"kind": "wifi", "carrier": True, "operstate": "up", "bytes": 500},
        }
        self.assertEqual(
            btv_led_ctl.evaluate_net_health(both_ifaces, {"eth0", "wlan0"}, ["eth0", "wlan0"])["transport"],
            "wired",
        )
        # Wired link present without IPv4 while Wi-Fi is up -> Wi-Fi wins
        wifi_wins = btv_led_ctl.evaluate_net_health(both_ifaces, {"wlan0"}, ["wlan0"])
        self.assertEqual((wifi_wins["status"], wifi_wins["transport"], wifi_wins["active_iface"]), ("ok", "wifi", "wlan0"))

        # Carrier + IPv4 without any default route -> degraded
        no_route = btv_led_ctl.evaluate_net_health(
            {"eth0": {"kind": "wired", "carrier": True, "operstate": "up", "bytes": 10}},
            {"eth0"},
            [],
        )
        self.assertEqual(no_route["status"], "degraded")

        # No carrier anywhere -> down
        down = btv_led_ctl.evaluate_net_health(
            {
                "eth0": {"kind": "wired", "carrier": False, "operstate": "down", "bytes": 0},
                "wlan0": {"kind": "wifi", "carrier": False, "operstate": "down", "bytes": 0},
            },
            set(),
            [],
        )
        self.assertEqual((down["status"], down["transport"]), ("down", "none"))

        # Validate --window / --pins argument parser
        opts, err = btv_led_ctl._parse_calibrate_args(["--window", "net", "--pins", "gpiochip2:9,gpiochip2:14"])
        self.assertIsNone(err)
        self.assertEqual(opts["target_window"], "net")
        self.assertEqual(opts["explicit_pins"], [("gpiochip2", 9), ("gpiochip2", 14)])

        bad_opts, bad_err = btv_led_ctl._parse_calibrate_args(
            ["--window", "net", "--pins", "gpiochip1:22"],
            blocked_pins={("gpiochip2", 11)},
        )
        self.assertIsNone(bad_opts)
        self.assertIn("protegido", bad_err)

    def test_electrical_probe_binary_isolation_and_rpc_dispatch(self):
        # 1. Signature classifier
        sig_pd = btv_led_ctl.classify_electrical_signature(0, 0, "input bias disabled", is_known=True)
        self.assertEqual((sig_pd["signature"], sig_pd["electrical_score"], sig_pd["priority_score"]), ("external_pulldown_load", 3, 5))

        sig_pu = btv_led_ctl.classify_electrical_signature(1, 1, "input bias pull up (1 ohms)", is_known=True)
        self.assertEqual((sig_pu["signature"], sig_pu["electrical_score"]), ("pullup_active_low_candidate", 2))

        sig_nc = btv_led_ctl.classify_electrical_signature(1, 0, "input bias disabled", is_known=False)
        self.assertEqual((sig_nc["signature"], sig_nc["electrical_score"]), ("floating_nc", 0))

        # 2. probe_candidates_electrical sorting and protected blocking
        class FakeProbeGpio:
            def __init__(self):
                self.protected = {("gpiochip2", 11)}
                self.handles = {}
                self.last = {}
                self.released = []

            def set_state(self, c, l, s):
                if s != "hiz":
                    self.last[(c, l)] = s
                self.handles[(c, l)] = 1
                return True

            def read_input(self, c, l):
                if (c, l) == ("gpiochip2", 9):
                    return 0  # drains to LOW -> load
                if (c, l) == ("gpiochip0", 5):
                    return 1 if self.last.get((c, l)) == "high" else 0  # capacitive float
                return 0

            def release_pin(self, c, l):
                self.handles.pop((c, l), None)
                self.released.append((c, l))

        cfg = {"protected": {("gpiochip2", 11)}, "leds": {}, "states": {}, "semantics": dict(btv_led_ctl.DEFAULT_SEMANTICS)}
        cands = [
            {"chip": "gpiochip0", "line": 5, "rk": "GPIO0_A5", "pinconf": "input bias disabled"},
            {"chip": "gpiochip1", "line": 22, "rk": "GPIO1_C6", "pinconf": "input bias disabled"},
            {"chip": "gpiochip2", "line": 9, "rk": "GPIO2_B1", "pinconf": "input bias disabled"},
        ]
        probed = btv_led_ctl.probe_candidates_electrical(cfg, cands, gpio=FakeProbeGpio(), settle_sec=0.0, check_canary=False)
        self.assertEqual([(p["chip"], p["line"]) for p in probed], [("gpiochip2", 9), ("gpiochip0", 5)])
        self.assertEqual(probed[0]["signature"], "external_pulldown_load")

        # 3. --binary arg parsing & O(k log N) divide-and-conquer
        bopts, berr = btv_led_ctl._parse_calibrate_args(["--window", "net", "--binary"])
        self.assertIsNone(berr)
        self.assertTrue(bopts["binary_search"])

        active_targets = {("gpiochip2", 9), ("gpiochip2", 14)}
        queries = []

        class FakeBinGpio:
            def __init__(self):
                self.driven = {}

            def set_state(self, c, l, s):
                self.driven[(c, l)] = s
                return True

            def release_pin(self, c, l):
                self.driven.pop((c, l), None)

        bgpio = FakeBinGpio()
        bin_cands = [{"chip": "gpiochip2", "line": ln, "rk": f"P{ln}"} for ln in range(8, 16) if ln != 11] + [
            {"chip": "gpiochip0", "line": 5, "rk": "P0_5"}
        ]  # 8 candidates total, 2 active

        def auto_prompt(msg):
            queries.append(msg)
            hit = any(bgpio.driven.get(k) in ("high", "low") for k in active_targets)
            return "s" if hit else "n"

        isolated = btv_led_ctl.binary_isolate_candidates(bgpio, bin_cands, "net", auto_prompt, sleep_fn=lambda _: None)
        self.assertEqual([(x["chip"], x["line"]) for x in isolated], [("gpiochip2", 9), ("gpiochip2", 14)])
        # O(k log N) dual-polarity pruning takes <= 16 queries vs 24 in sequential hiz/low/high scan
        self.assertLessEqual(len(queries), 16)

        # 4. RPC dispatcher validation + protected pin refusal
        class FakeRpcGpio:
            def __init__(self):
                self.handles = {}

            def set_state(self, c, l, s):
                self.handles[(c, l)] = s
                return True

            def release_pin(self, c, l):
                self.handles.pop((c, l), None)

            def close_all(self):
                self.handles.clear()

        rgpio = FakeRpcGpio()
        ok_set = btv_led_ctl.handle_rpc_request(
            cfg, rgpio, {"op": "set", "pins": [{"chip": "gpiochip2", "line": 9, "state": "high"}]}
        )
        self.assertTrue(ok_set["ok"])
        self.assertIn(("gpiochip2", 9), rgpio.handles)

        bad_prot = btv_led_ctl.handle_rpc_request(
            cfg, rgpio, {"op": "set", "pins": [{"chip": "gpiochip1", "line": 22, "state": "low"}]}
        )
        self.assertFalse(bad_prot["ok"])
        self.assertIn("protegido", bad_prot["error"])

        rel = btv_led_ctl.handle_rpc_request(cfg, rgpio, {"op": "release_all"})
        self.assertTrue(rel["ok"])
        self.assertEqual(rgpio.handles, {})

    def test_pwm_dimmer_duty_parsing_and_rpc_hiz_others(self):
        # 1. compute_effective_drive scales duty with gamma 2.0 preserving color ratio & keeping low/hiz static
        self.assertEqual(btv_led_ctl.compute_effective_drive("high", None, 100), ("high", None))
        self.assertEqual(btv_led_ctl.compute_effective_drive("high", 35, 100), ("high", 35))
        self.assertEqual(btv_led_ctl.compute_effective_drive("high", 12, 50), ("high", 3))
        self.assertEqual(btv_led_ctl.compute_effective_drive("high", None, 40), ("high", 16))
        self.assertEqual(btv_led_ctl.compute_effective_drive("high", 5, 10), ("high", 1))
        self.assertEqual(btv_led_ctl.compute_effective_drive("low", 50, 20), ("low", None))
        self.assertEqual(btv_led_ctl.compute_effective_drive("hiz", 50, 20), ("hiz", None))

        # 2. load_config parses high@<duty> and apply_snapshot passes dimmed targets to pwm_ctrl
        ini = """
[global]
power_mode = green_pure
net_mode = activity
intensity_pct = 50

[protected]
pins = gpiochip2:11

[state.green]
group = power
color = green
pins = gpiochip3:21=high@35,gpiochip0:1=low

[state.orange]
group = power
color = orange
pins = gpiochip3:21=high@12,gpiochip0:1=high

[state.net_green]
group = net
color = green
pins = gpiochip2:8=high,gpiochip2:14=low

[semantics]
online = green
warning = orange
net_eth_idle = net_green
"""
        with tempfile.NamedTemporaryFile("w", delete=False, encoding="utf-8") as tmp:
            tmp.write(ini)
            tmp_path = tmp.name
        try:
            cfg = btv_led_ctl.load_config(tmp_path)
            self.assertEqual(
                cfg["states"]["green"],
                [
                    {"chip": "gpiochip3", "line": 21, "state": "high", "duty": 35},
                    {"chip": "gpiochip0", "line": 1, "state": "low"},
                ],
            )
            recorded_targets = []
            fake_pwm = types.SimpleNamespace(set_targets=lambda t: recorded_targets.append(dict(t)))
            fg = types.SimpleNamespace(set_state=lambda *a: True)
            btv_led_ctl.apply_snapshot(
                cfg, fg, state_override="wake", carrier=True, has_ipv4=True, transport="wired", net_status="ok", pwm_ctrl=fake_pwm
            )
            self.assertEqual(len(recorded_targets), 1)
            t_online = recorded_targets[0]
            # gamma 2.0 at 50%: scale=0.25 -> 35*0.25=9; 100*0.25=25
            self.assertEqual(t_online[("gpiochip3", 21)], ("high", 9))
            self.assertEqual(t_online[("gpiochip0", 1)], ("low", None))
            self.assertEqual(t_online[("gpiochip2", 8)], ("high", 25))
            self.assertEqual(t_online[("gpiochip2", 14)], ("low", None))

            # Warning preserves 12:100 ratio -> 3:25 at intensity=50%
            btv_led_ctl.apply_snapshot(
                cfg, fg, state_override="warning", carrier=True, has_ipv4=True, transport="wired", net_status="ok", pwm_ctrl=fake_pwm
            )
            t_warn = recorded_targets[-1]
            self.assertEqual(t_warn[("gpiochip3", 21)], ("high", 3))
            self.assertEqual(t_warn[("gpiochip0", 1)], ("high", 25))

            # 2b. apply_named_state on net group wakes out of terminal/night state
            state_box = {"val": "night"}
            with mock.patch.object(btv_led_ctl, "CONF_FILE", tmp_path), \
                 mock.patch.object(btv_led_ctl, "release_kernel_gpio_leds", return_value=False), \
                 mock.patch.object(btv_led_ctl, "read_power_state", side_effect=lambda: state_box["val"]), \
                 mock.patch.object(btv_led_ctl, "write_power_state", side_effect=lambda s: state_box.__setitem__("val", s)), \
                 mock.patch.object(btv_led_ctl, "is_daemon_running", return_value=True), \
                 mock.patch.object(btv_led_ctl.time, "sleep"):
                rc = btv_led_ctl.apply_named_state(cfg, "net_green")
                self.assertEqual(rc, 0)
                self.assertEqual(state_box["val"], "wake")
        finally:
            os.unlink(tmp_path)

        # 3. handle_rpc_request with hiz_others=True sets prior held pins to hiz before release
        class HistoryRpcGpio:
            def __init__(self):
                self.handles = {("gpiochip0", 1): 1, ("gpiochip3", 21): 2}
                self.history = []

            def set_state(self, c, l, s):
                self.handles[(c, l)] = 1
                self.history.append(("set", c, l, s))
                return True

            def release_pin(self, c, l):
                self.handles.pop((c, l), None)
                self.history.append(("rel", c, l))

        hgpio = HistoryRpcGpio()
        res = btv_led_ctl.handle_rpc_request(
            {"protected": set()},
            hgpio,
            {
                "op": "set",
                "pins": [{"chip": "gpiochip3", "line": 21, "state": "high"}],
                "hiz_others": True,
            },
        )
        self.assertTrue(res["ok"])
        self.assertIn(("set", "gpiochip0", 1, "hiz"), hgpio.history)
        self.assertIn(("rel", "gpiochip0", 1), hgpio.history)
        self.assertLess(
            hgpio.history.index(("set", "gpiochip0", 1, "hiz")),
            hgpio.history.index(("rel", "gpiochip0", 1)),
        )

    def test_coherent_led_metadata_standby_intensity_and_presets(self):
        ini = """
[global]
preset = standard
power_mode = green_pure
net_mode = activity
intensity_pct = 100
standby_intensity_pct = 50

[protected]
pins = gpiochip2:11

[led.power_ok]
label = btv:green:power
chip = gpiochip3
line = 21
active_low = false
default_trigger = default-on
window = power
channel = green
off_state = low
default_duty = 35

[led.power_standby]
label = btv:red:standby
chip = gpiochip0
line = 1
active_low = false
default_trigger = none
window = power
channel = red
off_state = low
standby_duty = 18

[state.green]
group = power
color = green
pins = gpiochip3:21=high@35,gpiochip0:1=low

[state.red_weak]
group = power
color = red_weak
pins = gpiochip3:21=low,gpiochip0:1=high@18

[state.off]
group = all
color = all_off
pins = gpiochip3:21=low,gpiochip0:1=low,gpiochip2:8=low,gpiochip2:14=low

[state.net_green]
group = net
color = green
pins = gpiochip2:8=high,gpiochip2:14=low

[state.net_off]
group = net
color = off
pins = gpiochip2:8=low,gpiochip2:14=low

[semantics]
online = green
standby = red_weak
night = off
net_eth_idle = net_green
net_off = net_off

[preset.stealth]
description = Discreto
online = off
standby = off
net_eth_idle = net_off

[preset.night_dim]
description = Noturno suave: sem piscadas e intensidade sugerida de 35% (mantendo standby red_weak legivel).
intensity_pct = 35
standby_intensity_pct = 100
standby = red_weak
"""
        with tempfile.NamedTemporaryFile("w", delete=False, encoding="utf-8") as tmp:
            tmp.write(ini)
            tmp_path = tmp.name
        try:
            cfg = btv_led_ctl.load_config(tmp_path)
            self.assertEqual(cfg["preset"], "standard")
            self.assertEqual(cfg["standby_intensity_pct"], 50)
            self.assertEqual(cfg["leds"]["power_ok"]["default_duty"], 35)
            self.assertEqual(cfg["leds"]["power_standby"]["standby_duty"], 18)
            self.assertEqual(cfg["leds"]["power_standby"]["off_state"], "low")

            recorded = []
            fake_pwm = types.SimpleNamespace(set_targets=lambda t: recorded.append(dict(t)))
            fg = types.SimpleNamespace(set_state=lambda *a: True)

            # standby uses standby_intensity_pct=50 (scale 0.25 -> 18 * 0.25 = 4.5 -> round-to-even 4) and net_off
            btv_led_ctl.apply_snapshot(
                cfg, fg, state_override="standby", carrier=True, has_ipv4=True, transport="wired", net_status="ok", pwm_ctrl=fake_pwm
            )
            t_standby = recorded[-1]
            self.assertEqual(t_standby[("gpiochip3", 21)], ("low", None))
            self.assertEqual(t_standby[("gpiochip0", 1)], ("high", 4))
            self.assertEqual(t_standby[("gpiochip2", 8)], ("low", None))

            # booting keeps NET off (2:8 and 2:14 low) while Power blinks green@35
            boot_pwm_cfg = {
                **cfg,
                "states": {
                    **cfg["states"],
                    "net_off": [
                        {"chip": "gpiochip2", "line": 8, "state": "low"},
                        {"chip": "gpiochip2", "line": 14, "state": "low"},
                    ],
                },
                "semantics": {**cfg["semantics"], "booting": "blink:green", "net_off": "net_off"},
            }
            btv_led_ctl.apply_snapshot(
                boot_pwm_cfg, fg, state_override="booting", blink_phase=True, carrier=False, pwm_ctrl=fake_pwm
            )
            t_boot_hi = recorded[-1]
            self.assertEqual(t_boot_hi[("gpiochip3", 21)], ("high", 35))
            self.assertEqual(t_boot_hi[("gpiochip0", 1)], ("low", None))
            self.assertEqual(t_boot_hi[("gpiochip2", 8)], ("low", None))
            self.assertEqual(t_boot_hi[("gpiochip2", 14)], ("low", None))

            btv_led_ctl.apply_snapshot(
                boot_pwm_cfg, fg, state_override="booting", blink_phase=False, carrier=True, has_ipv4=True, pwm_ctrl=fake_pwm
            )
            t_boot_lo = recorded[-1]
            self.assertEqual(t_boot_lo[("gpiochip3", 21)], ("low", None))
            self.assertEqual(t_boot_lo[("gpiochip2", 8)], ("low", None))
            self.assertEqual(t_boot_lo[("gpiochip2", 14)], ("low", None))

            # Fallback without truth-table states uses standby_duty + off_state
            legacy_cfg = {**cfg, "states": {}}
            btv_led_ctl.apply_snapshot(
                legacy_cfg, fg, state_override="standby", carrier=False, has_ipv4=False, pwm_ctrl=fake_pwm
            )
            self.assertEqual(recorded[-1][("gpiochip0", 1)], ("high", 4))
            self.assertEqual(recorded[-1][("gpiochip3", 21)], ("low", None))

            # Runtime preset switch updates [global] preset + [semantics], and night_dim <-> standard restores intensity
            with mock.patch.object(btv_led_ctl, "is_daemon_running", return_value=True), \
                 mock.patch.object(btv_led_ctl.time, "sleep"):
                self.assertEqual(btv_led_ctl.apply_preset(cfg, "stealth", conf_path=tmp_path), 0)
                self.assertEqual(btv_led_ctl.apply_preset(cfg, "does_not_exist", conf_path=tmp_path), 1)
            reloaded = btv_led_ctl.load_config(tmp_path)
            self.assertEqual(reloaded["preset"], "stealth")
            self.assertEqual(reloaded["semantics"]["standby"], "off")
            self.assertEqual(reloaded["semantics"]["online"], "off")

            with mock.patch.object(btv_led_ctl, "is_daemon_running", return_value=True), \
                 mock.patch.object(btv_led_ctl.time, "sleep"):
                self.assertEqual(btv_led_ctl.apply_preset(reloaded, "night_dim", conf_path=tmp_path), 0)
                night_cfg = btv_led_ctl.load_config(tmp_path)
                self.assertEqual(night_cfg["intensity_pct"], 35)
                self.assertEqual(night_cfg["standby_intensity_pct"], 100)
                self.assertEqual(btv_led_ctl.apply_preset(night_cfg, "standard", conf_path=tmp_path), 0)
                restored_cfg = btv_led_ctl.load_config(tmp_path)
                self.assertEqual(restored_cfg["preset"], "standard")
                self.assertEqual(restored_cfg["intensity_pct"], 100)
                self.assertEqual(restored_cfg["semantics"]["standby"], "red_weak")
        finally:
            os.unlink(tmp_path)

    def test_should_auto_finish_boot_failsafe_and_manual_booting_preserved(self):
        # Conclui boot imediatamente quando /run/openrc/started/local existir antes de btv_boot_done
        self.assertTrue(btv_led_ctl.should_auto_finish_boot("booting", False, True, 0.0))
        # Conclui boot apos BOOTING_FAILSAFE_SEC (40s) mesmo sem marcador started/local
        self.assertTrue(btv_led_ctl.should_auto_finish_boot("booting", False, False, 40.0))
        self.assertTrue(btv_led_ctl.should_auto_finish_boot("booting", False, False, 45.0))
        # Antes de 40s e sem started/local, mantem booting ativo
        self.assertFalse(btv_led_ctl.should_auto_finish_boot("booting", False, False, 12.0))
        # Preserva `btv leds semantic booting` manual apos boot ja concluido (/run/btv_boot_done=True)
        self.assertFalse(btv_led_ctl.should_auto_finish_boot("booting", True, True, 120.0))
        # Nunca dispara fora do estado booting
        self.assertFalse(btv_led_ctl.should_auto_finish_boot("wake", False, True, 100.0))

    def test_effects_engine_config_and_atomic_patch(self):
        ini = """
[global]
preset = standard
power_mode = green_pure
net_mode = activity
intensity_pct = 100
effect = heartbeat
effect_speed = fast

[protected]
pins = gpiochip2:11,gpiochip1:11

[led.power_ok]
label = btv:green:power
chip = gpiochip3
line = 21
active_low = false
default_duty = 35

[led.power_standby]
label = btv:red:standby
chip = gpiochip0
line = 1
active_low = false
standby_duty = 18

[led.net_link]
label = btv:green:net
chip = gpiochip2
line = 8
active_low = false
default_duty = 25

[led.net_err]
label = btv:red:net
chip = gpiochip2
line = 14
active_low = false

[state.green]
group = power
color = green
pins = gpiochip3:21=high@35,gpiochip0:1=low

[state.lime]
group = power
color = lime
pins = gpiochip3:21=high,gpiochip0:1=high

[state.orange]
group = power
color = orange
pins = gpiochip3:21=high@12,gpiochip0:1=high

[state.red_weak]
group = power
color = red_weak
pins = gpiochip3:21=low,gpiochip0:1=high@18

[state.red_strong]
group = power
color = red_strong
pins = gpiochip3:21=low,gpiochip0:1=high

[state.power_off]
group = power
color = off
pins = gpiochip3:21=low,gpiochip0:1=low

[state.net_green]
group = net
color = green
pins = gpiochip2:8=high@25,gpiochip2:14=low

[state.net_lime]
group = net
color = lime
pins = gpiochip2:8=high@35,gpiochip2:14=high

[state.net_orange]
group = net
color = orange
pins = gpiochip2:8=high@5,gpiochip2:14=high

[state.net_red_strong]
group = net
color = red_strong
pins = gpiochip2:8=low,gpiochip2:14=high

[state.net_off]
group = net
color = off
pins = gpiochip2:8=low,gpiochip2:14=low

[state.off]
group = all
color = all_off
pins = gpiochip3:21=low,gpiochip0:1=low,gpiochip2:8=low,gpiochip2:14=low

[semantics]
online = green
busy = lime
warning = orange
standby = red_weak
shutdown = red_strong
night = off
net_eth_idle = net_green
net_eth_txrx = blink:net_green
net_wifi_idle = net_lime
net_wifi_txrx = blink:net_lime
net_degraded = net_orange
net_down = net_red_strong
net_off = net_off
"""
        with tempfile.NamedTemporaryFile("w", delete=False, encoding="utf-8") as tmp:
            tmp.write(ini)
            tmp_path = tmp.name
        try:
            cfg = btv_led_ctl.load_config(tmp_path)
            self.assertEqual(cfg["effect"], "heartbeat")
            self.assertEqual(cfg["effect_speed"], "fast")

            # Invalid effect / speed fall back safely
            bad_cfg_text = ini.replace("effect = heartbeat", "effect = disco_invalid").replace(
                "effect_speed = fast", "effect_speed = warp"
            )
            with tempfile.NamedTemporaryFile("w", delete=False, encoding="utf-8") as btmp:
                btmp.write(bad_cfg_text)
                bad_path = btmp.name
            try:
                fallback_cfg = btv_led_ctl.load_config(bad_path)
                self.assertEqual(fallback_cfg["effect"], "solid")
                self.assertEqual(fallback_cfg["effect_speed"], "normal")
            finally:
                os.unlink(bad_path)

            base_targets = {
                ("gpiochip3", 21): ("high", 35),
                ("gpiochip0", 1): ("low", None),
                ("gpiochip2", 8): ("high", 25),
                ("gpiochip2", 14): ("low", None),
            }

            # All 6 effects behave cleanly; animated ones vary across phases and stay within bounds
            for eff_name in btv_led_ctl.VALID_EFFECTS:
                for spd_name in ("slow", "normal", "fast"):
                    ecfg = {**cfg, "effect": eff_name, "effect_speed": spd_name}
                    samples = [
                        btv_led_ctl.compute_effect_targets(
                            ecfg, base_targets, ph, state_mode="wake", power_warning=False
                        )
                        for ph in (0.0, 0.16, 0.45, 0.9, 1.7)
                    ]
                    for s in samples:
                        for (st, duty) in s.values():
                            self.assertIn(st, ("high", "low", "hiz"))
                            if duty is not None:
                                self.assertGreaterEqual(duty, 1)
                                self.assertLessEqual(duty, 99)
                        self.assertNotIn(("gpiochip2", 11), s)
                        self.assertNotIn(("gpiochip1", 11), s)
                    if eff_name == "solid":
                        self.assertTrue(all(s == base_targets for s in samples))
                    else:
                        self.assertGreater(len({tuple(sorted(s.items())) for s in samples}), 1)

            # Suppressed during standby, shutdown, booting, night, and power_warning=True
            for mode in ("standby", "shutdown", "booting", "night"):
                self.assertEqual(
                    btv_led_ctl.compute_effect_targets(cfg, base_targets, 0.5, state_mode=mode, power_warning=False),
                    base_targets,
                )
            self.assertEqual(
                btv_led_ctl.compute_effect_targets(cfg, base_targets, 0.5, state_mode="wake", power_warning=True),
                base_targets,
            )

            # Payload JSON serialization + atomic config patch
            payload = btv_led_ctl.build_status_payload(cfg)
            self.assertEqual(payload["effect"], "heartbeat")
            self.assertEqual(payload["effect_speed"], "fast")
            self.assertEqual(payload["effects"], list(btv_led_ctl.VALID_EFFECTS))

            state_box = {"val": "wake"}
            with mock.patch.object(btv_led_ctl, "read_power_state", side_effect=lambda: state_box["val"]), \
                 mock.patch.object(btv_led_ctl, "write_power_state", side_effect=lambda s: state_box.__setitem__("val", s)), \
                 mock.patch.object(btv_led_ctl, "is_daemon_running", return_value=True), \
                 mock.patch.object(btv_led_ctl.time, "sleep"):
                ok, err = btv_led_ctl.apply_config_patch(
                    cfg,
                    {
                        "preset": "cinema",
                        "intensity_pct": 45,
                        "standby_intensity_pct": 80,
                        "effect": "candle",
                        "effect_speed": "slow",
                        "semantics": {"busy": "blink:lime"},
                        "power_state": "busy",
                    },
                    conf_path=tmp_path,
                )
                self.assertTrue(ok, err)
                reloaded = btv_led_ctl.load_config(tmp_path)
                self.assertEqual(reloaded["preset"], "cinema")
                self.assertEqual(reloaded["intensity_pct"], 45)
                self.assertEqual(reloaded["standby_intensity_pct"], 80)
                self.assertEqual(reloaded["effect"], "candle")
                self.assertEqual(reloaded["effect_speed"], "slow")
                self.assertEqual(reloaded["semantics"]["busy"], "blink:lime")
                self.assertEqual(state_box["val"], "busy")

                # Clear standby_intensity_pct back to auto (None)
                ok2, err2 = btv_led_ctl.apply_config_patch(
                    reloaded, {"standby_intensity_pct": None, "effect": "solid"}, conf_path=tmp_path
                )
                self.assertTrue(ok2, err2)
                reloaded2 = btv_led_ctl.load_config(tmp_path)
                self.assertIsNone(reloaded2["standby_intensity_pct"])
                self.assertEqual(reloaded2["effect"], "solid")

                # Reject invalid field / value without overwriting config
                for bad_patch in (
                    {"unknown_key": 1},
                    {"intensity_pct": 101},
                    {"intensity_pct": True},
                    {"effect": "strobe"},
                    {"effect_speed": "turbo"},
                    {"semantics": {"standby": "net_green"}},
                ):
                    ok_b, err_b = btv_led_ctl.apply_config_patch(reloaded2, bad_patch, conf_path=tmp_path)
                    self.assertFalse(ok_b)
                    self.assertTrue(err_b)
        finally:
            os.unlink(tmp_path)

    def test_linuxtv_lime_power_and_thermal_orange_thresholds(self):
        self.assertEqual(btv_led_ctl.THERMAL_WARN_HIGH_MC, 88000)
        self.assertEqual(btv_led_ctl.THERMAL_WARN_CLEAR_MC, 82000)
        ini = """
[global]
preset = standard
power_mode = green_pure
net_mode = activity
intensity_pct = 100

[led.power_ok]
label = btv:green:power
chip = gpiochip3
line = 21
active_low = false
default_duty = 35

[led.power_standby]
label = btv:red:standby
chip = gpiochip0
line = 1
active_low = false
standby_duty = 18

[led.net_link]
label = btv:green:net
chip = gpiochip2
line = 8
active_low = false
default_duty = 25

[led.net_err]
label = btv:red:net
chip = gpiochip2
line = 14
active_low = false

[state.green]
group = power
color = green
pins = gpiochip3:21=high@35,gpiochip0:1=low

[state.lime]
group = power
color = lime
pins = gpiochip3:21=high@35,gpiochip0:1=high

[state.orange]
group = power
color = orange
pins = gpiochip3:21=high@12,gpiochip0:1=high

[state.net_green]
group = net
color = green
pins = gpiochip2:8=high@25,gpiochip2:14=low

[semantics]
online = green
busy = lime
warning = orange
net_eth_idle = net_green
"""
        with tempfile.NamedTemporaryFile("w", delete=False, encoding="utf-8") as tmp:
            tmp.write(ini)
            tmp_path = tmp.name
        try:
            cfg = btv_led_ctl.load_config(tmp_path)
            recorded = []
            fake_pwm = types.SimpleNamespace(set_targets=lambda t: recorded.append(dict(t)))
            fg = types.SimpleNamespace(set_state=lambda *a: True)

            btv_led_ctl.apply_snapshot(
                cfg, fg, state_override="wake", carrier=True, has_ipv4=True, transport="wired", net_status="ok", pwm_ctrl=fake_pwm, linuxtv_active=False
            )
            self.assertEqual(recorded[-1][("gpiochip3", 21)], ("high", 35))
            self.assertEqual(recorded[-1][("gpiochip0", 1)], ("low", None))

            btv_led_ctl.apply_snapshot(
                cfg, fg, state_override="wake", carrier=True, has_ipv4=True, transport="wired", net_status="ok", pwm_ctrl=fake_pwm, linuxtv_active=True
            )
            self.assertEqual(recorded[-1][("gpiochip3", 21)], ("high", 35))
            self.assertEqual(recorded[-1][("gpiochip0", 1)], ("high", None))

            btv_led_ctl.apply_snapshot(
                cfg, fg, state_override="wake", carrier=True, has_ipv4=True, transport="wired", net_status="ok", power_warning=True, pwm_ctrl=fake_pwm, linuxtv_active=True
            )
            self.assertEqual(recorded[-1][("gpiochip3", 21)], ("high", 12))
            self.assertEqual(recorded[-1][("gpiochip0", 1)], ("high", None))
        finally:
            os.unlink(tmp_path)

    def test_run_daemon_deduplicates_static_snapshots_and_compile_schedule(self):
        with tempfile.TemporaryDirectory() as td:
            conf_path = os.path.join(td, "leds.conf")
            pid_path = os.path.join(td, "led.pid")
            mode_path = os.path.join(td, "session_mode")
            with open(conf_path, "w", encoding="utf-8", newline="\n") as fh:
                fh.write("[global]\npreset = standard\npower_mode = green_pure\nnet_mode = activity\n")
            with open(mode_path, "w", encoding="utf-8", newline="\n") as fh:
                fh.write("linuxtv\n")

            class FakeGpio:
                def __init__(self, protected_pins):
                    self.protected = set(protected_pins)
                    self.handles = {}

                def set_state(self, chip, line, state):
                    if state != "hiz":
                        self.handles[(chip, line)] = 100 + line
                    return True

                def release_pin(self, chip, line):
                    self.handles.pop((chip, line), None)

                def close_all(self):
                    self.handles.clear()

            class FakePwm:
                def __init__(self, gpio, freq_hz=60.0):
                    self.started = False
                    self.stopped = False

                def start(self):
                    self.started = True

                def stop(self):
                    self.stopped = True

            # Verify _compile_schedule pre-builds duty stages sorted by duty
            pwm_real = btv_led_ctl.PwmController(FakeGpio(()), freq_hz=50.0)
            all_hfds, stages = pwm_real._compile_schedule(
                [("gpiochip3", 21, 35), ("gpiochip2", 8, 25)]
            )
            self.assertEqual(len(all_hfds), 2)
            self.assertEqual(len(stages), 2)
            self.assertAlmostEqual(stages[0][0], 0.02 * 0.25, places=6)
            self.assertAlmostEqual(stages[1][0], 0.02 * 0.35, places=6)

            handlers = {}
            wait_calls = {"n": 0}

            class FakeEvent:
                def wait(self, timeout=None):
                    wait_calls["n"] += 1
                    if wait_calls["n"] >= 3 and btv_led_ctl.signal.SIGTERM in handlers:
                        handlers[btv_led_ctl.signal.SIGTERM](btv_led_ctl.signal.SIGTERM, None)
                    return False

                def set(self):
                    pass

                def clear(self):
                    pass

            snap_calls = []

            def fake_snap(*args, **kwargs):
                snap_calls.append(kwargs.get("state_override"))

            with mock.patch.object(btv_led_ctl, "CONF_FILE", conf_path), \
                 mock.patch.object(btv_led_ctl, "PID_FILE", pid_path), \
                 mock.patch.object(btv_led_ctl, "SESSION_MODE_FILE", mode_path), \
                 mock.patch.object(btv_led_ctl, "stop_other_daemons"), \
                 mock.patch.object(btv_led_ctl, "release_kernel_gpio_leds"), \
                 mock.patch.object(btv_led_ctl, "GpioClient", FakeGpio), \
                 mock.patch.object(btv_led_ctl, "PwmController", FakePwm), \
                 mock.patch.object(btv_led_ctl.threading, "Event", FakeEvent), \
                 mock.patch.object(btv_led_ctl.signal, "signal", side_effect=lambda s, h: handlers.__setitem__(s, h)), \
                 mock.patch.object(btv_led_ctl, "read_net_ifaces", return_value={"eth0": {"kind": "wired", "carrier": True, "operstate": "up", "bytes": 0}}), \
                 mock.patch.object(btv_led_ctl, "read_ifaces_with_ipv4", return_value={"eth0"}), \
                 mock.patch.object(btv_led_ctl, "read_default_route_ifaces", return_value=["eth0"]), \
                 mock.patch.object(btv_led_ctl, "read_soc_temp_mc", return_value=52000), \
                 mock.patch.object(btv_led_ctl, "read_power_state", return_value="wake"), \
                 mock.patch.object(btv_led_ctl, "apply_snapshot", side_effect=fake_snap):
                btv_led_ctl.run_daemon()

            self.assertEqual(wait_calls["n"], 3)
            self.assertEqual(snap_calls, ["wake"])

    def test_soc_aware_gpio_limits_and_bus_protection(self):
        # RK3229 (and empty default) keeps RK322x critical bus pins and gpiochip0..3 (<32)
        self.assertTrue(btv_led_ctl.is_rk322x_soc("RK3229"))
        self.assertIsNone(btv_led_ctl._parse_chip_line("gpiochip4:10", soc="RK3229"))
        self.assertIsNone(btv_led_ctl._parse_chip_line("gpiochip0:75", soc="RK3229"))
        gpio_rk = btv_led_ctl.GpioClient([], soc="RK3229")
        self.assertIn(("gpiochip1", 22), gpio_rk.protected)
        self.assertFalse(gpio_rk.set_state("gpiochip1", 22, "high"))

        # Non-RK322x SoCs (Amlogic S905X3 / Allwinner H616) allow expanded banks and lines
        for soc in ("S905X3", "H616"):
            self.assertFalse(btv_led_ctl.is_rk322x_soc(soc))
            self.assertEqual(btv_led_ctl._parse_chip_line("gpiochip4:10", soc=soc), ("gpiochip4", 10))
            self.assertEqual(btv_led_ctl._parse_chip_line("gpiochip0:75", soc=soc), ("gpiochip0", 75))
            gpio_other = btv_led_ctl.GpioClient([("gpiochip1", 3)], soc=soc)
            self.assertNotIn(("gpiochip1", 22), gpio_other.protected)
            self.assertIn(("gpiochip1", 3), gpio_other.protected)


if __name__ == "__main__":
    unittest.main()
