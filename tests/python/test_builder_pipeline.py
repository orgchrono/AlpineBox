#!/usr/bin/env python3
"""Testes unitarios do patcher DTB SSOT e integridade dos scripts de build/CI."""

from __future__ import annotations

import importlib.util
from pathlib import Path
import re
import sys
import tomllib
import unittest

REPO_ROOT = Path(__file__).resolve().parents[2]
PATCH_DTB_PATH = REPO_ROOT / "builder" / "patch-dtb.py"

RK3229_DTS_FIXTURE = """/dts-v1/;

/ {
\tmodel = "Generic RK322x Tv Box board";
\tcompatible = "rockchip,rk3229";

\taliases {
\t\tgpio0 = "/pinctrl/gpio@11110000";
\t\tgpio1 = "/pinctrl/gpio@11120000";
\t\tgpio2 = "/pinctrl/gpio@11130000";
\t\tgpio3 = "/pinctrl/gpio@11140000";
\t};

\tgpu@20000000 {
\t\tcompatible = "arm,mali-400";
\t\tstatus = "disabled";
\t};

\thdmi@200a0000 {
\t\tcompatible = "rockchip,rk3228-dw-hdmi";
\t\tstatus = "disabled";
\t};

\tpinctrl {
\t\tgpio@11110000 {
\t\t\tcompatible = "rockchip,gpio-bank";
\t\t\tgpio-controller;
\t\t\tphandle = <0xa6>;
\t\t};
\t\tgpio@11120000 {
\t\t\tcompatible = "rockchip,gpio-bank";
\t\t\tgpio-controller;
\t\t\tphandle = <0x12>;
\t\t};
\t\tgpio@11130000 {
\t\t\tcompatible = "rockchip,gpio-bank";
\t\t\tgpio-controller;
\t\t\tphandle = <0x66>;
\t\t};
\t\tgpio@11140000 {
\t\t\tcompatible = "rockchip,gpio-bank";
\t\t\tgpio-controller;
\t\t\tphandle = <0x62>;
\t\t};
\t};

\tgpio-leds {
\t\tcompatible = "gpio-leds";
\t\tphandle = <0xd2>;

\t\tworking {
\t\t\tgpios = <0x62 0x15 0x00>;
\t\t\tlabel = "working";
\t\t\tdefault-state = "on";
\t\t\tlinux,default-trigger = "timer";
\t\t};
\t};
};
"""


def _load_patch_dtb():
    spec = importlib.util.spec_from_file_location("btv_patch_dtb", str(PATCH_DTB_PATH))
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    sys.modules["btv_patch_dtb"] = mod
    spec.loader.exec_module(mod)
    return mod


class TestBuilderPipeline(unittest.TestCase):
    def test_patch_dts_text_enables_hdmi_gpu_silences_leds_and_is_idempotent(self) -> None:
        mod = _load_patch_dtb()
        plan = {
            "board": {
                "leds": [
                    {"role": "power_ok", "label": "btv:green:power", "chip": "gpiochip3", "line": 21, "active_low": False},
                    {"role": "power_standby", "label": "btv:red:standby", "chip": "gpiochip0", "line": 1, "active_low": False},
                    {"role": "net_link", "label": "btv:green:net", "chip": "gpiochip2", "line": 8, "active_low": False},
                    {"role": "net_err", "label": "btv:red:net", "chip": "gpiochip2", "line": 14, "active_low": False},
                ]
            }
        }
        patched, stats = mod.patch_dts_text(RK3229_DTS_FIXTURE, plan)
        self.assertEqual(stats["nodes_enabled"], 2)
        self.assertEqual(stats["existing_leds_silenced"], 1)
        self.assertEqual(stats["leds_injected"], 3)
        self.assertEqual(
            stats["gpio_phandles"],
            {"gpiochip0": 0xA6, "gpiochip1": 0x12, "gpiochip2": 0x66, "gpiochip3": 0x62},
        )

        self.assertNotIn('status = "disabled";', patched)
        self.assertIn('default-state = "off";', patched)
        self.assertNotIn('default-state = "on";', patched)
        self.assertIn('linux,default-trigger = "none";', patched)
        self.assertNotIn('linux,default-trigger = "timer";', patched)
        self.assertEqual(patched.count("working {"), 1)
        self.assertIn("power-standby {", patched)
        self.assertIn("gpios = <0xa6 0x01 0x00>;", patched)
        self.assertIn("net-link {", patched)
        self.assertIn("gpios = <0x66 0x08 0x00>;", patched)
        self.assertIn("net-err {", patched)
        self.assertIn("gpios = <0x66 0x0e 0x00>;", patched)

        patched_2, stats_2 = mod.patch_dts_text(patched, plan)
        self.assertEqual(patched_2, patched)
        self.assertEqual(stats_2["nodes_enabled"], 0)
        self.assertEqual(stats_2["existing_leds_silenced"], 0)
        self.assertEqual(stats_2["leds_injected"], 0)

    def test_patch_uboot_fit_leds_dts_silences_ephy_and_is_idempotent(self) -> None:
        mod = _load_patch_dtb()
        uboot_dts = """/dts-v1/;

/ {
\tmodel = "Generic RK322x Tv Box board";
\tcompatible = "rockchip,rk3229";

\taliases {
\t\tgpio0 = "/pinctrl/gpio@11110000";
\t\tgpio1 = "/pinctrl/gpio@11120000";
\t\tgpio2 = "/pinctrl/gpio@11130000";
\t\tgpio3 = "/pinctrl/gpio@11140000";
\t};

\tethernet@30200000 {
\t\tcompatible = "rockchip,rk3228-gmac";
\t\tpinctrl-names = "default";
\t\tpinctrl-0 = <0x48>;
\t\tstatus = "okay";
\t};

\tpinctrl {
\t\tpinctrl-names = "default";
\t\tpinctrl-0 = <0x49>;
\t\tpcfg-pull-none {
\t\t\tbias-disable;
\t\t\tphandle = <0x4b>;
\t\t};
\t\tpcfg-pull-down {
\t\t\tbias-pull-down;
\t\t\tphandle = <0x4c>;
\t\t};
\t\tgmac {
\t\t\tphy-pins {
\t\t\t\trockchip,pins = <0x02 0x0e 0x02 0x4b 0x02 0x08 0x02 0x4b>;
\t\t\t\tphandle = <0x48>;
\t\t\t};
\t\t};
\t\tgpio {
\t\t\tgpio-leds {
\t\t\t\trockchip,pins = <0x03 0x15 0x00 0x4c>;
\t\t\t\tphandle = <0x49>;
\t\t\t};
\t\t};
\t\tgpio@11110000 {
\t\t\tgpio-controller;
\t\t\tphandle = <0x81>;
\t\t};
\t\tgpio@11120000 {
\t\t\tgpio-controller;
\t\t\tphandle = <0x82>;
\t\t};
\t\tgpio@11130000 {
\t\t\tgpio-controller;
\t\t\tphandle = <0x83>;
\t\t};
\t\tgpio@11140000 {
\t\t\tgpio-controller;
\t\t\tphandle = <0x84>;
\t\t};
\t};

\tleds {
\t\tcompatible = "gpio-leds";

\t\tmain {
\t\t\tgpios = <0x84 0x15 0x01>;
\t\t\tdefault-state = "on";
\t\t};
\t};
};
"""
        plan = {
            "board": {
                "leds": [
                    {"role": "power_ok", "window": "power", "label": "btv:green:power", "chip": "gpiochip3", "line": 21, "active_low": False},
                    {"role": "power_standby", "window": "power", "label": "btv:red:standby", "chip": "gpiochip0", "line": 1, "active_low": False},
                    {"role": "net_link", "window": "net", "label": "btv:green:net", "chip": "gpiochip2", "line": 8, "active_low": False},
                    {"role": "net_err", "window": "net", "label": "btv:red:net", "chip": "gpiochip2", "line": 14, "active_low": False},
                ]
            }
        }
        patched, stats = mod.patch_uboot_fit_leds_dts(uboot_dts, plan)
        self.assertEqual(stats["phy_pins_patched"], 2)
        self.assertEqual(stats["ethernet_disabled"], 1)
        self.assertEqual(stats["existing_leds_silenced"], 1)
        self.assertEqual(stats["leds_injected"], 3)

        self.assertIn("rockchip,pins = <0x02 0x0e 0x00 0x4c 0x02 0x08 0x00 0x4c>;", patched)
        self.assertIn("pinctrl-0 = <0x49 0x48>;", patched)
        self.assertIn("pinctrl-0 = <0x48>;", patched)
        self.assertIn("gpios = <0x84 0x15 0x00>;", patched)
        self.assertNotIn("gpios = <0x84 0x15 0x01>;", patched)
        self.assertIn('status = "disabled";', patched)
        self.assertIn('default-state = "off";', patched)
        self.assertNotIn('default-state = "on";', patched)
        self.assertIn("power-standby {", patched)
        self.assertIn("net-link {", patched)
        self.assertIn("net-err {", patched)

        patched_2, stats_2 = mod.patch_uboot_fit_leds_dts(patched, plan)
        self.assertEqual(patched_2, patched)
        self.assertEqual(stats_2["phy_pins_patched"], 0)
        self.assertEqual(stats_2["ethernet_disabled"], 0)
        self.assertEqual(stats_2["existing_leds_silenced"], 0)
        self.assertEqual(stats_2["leds_injected"], 0)

    def test_builder_and_ci_files_are_pure_lf(self) -> None:
        targets = [
            REPO_ROOT / "builder" / "patch-dtb.py",
            REPO_ROOT / "builder" / "build-image.sh",
            REPO_ROOT / "builder" / "build-ffmpeg-v4l2request.sh",
            REPO_ROOT / "builder" / "check-image.sh",
            REPO_ROOT / "builder" / "Dockerfile",
            REPO_ROOT / ".github" / "workflows" / "ci.yml",
            REPO_ROOT / ".github" / "workflows" / "build-image.yml",
            REPO_ROOT / ".github" / "workflows" / "release.yml",
            REPO_ROOT / "tests" / "python" / "test_builder_pipeline.py",
            REPO_ROOT / "docs" / "UPSTREAM-REFERENCES.md",
            REPO_ROOT / "docs" / "ABOUT.md",
            REPO_ROOT / "docs" / "COMPATIBLE-DEVICES.md",
            REPO_ROOT / "docs" / "ROADMAP.md",
            REPO_ROOT / "docs" / "architecture-ssot.md",
            REPO_ROOT / "docs" / "linuxtv-kodi-vpu.md",
            REPO_ROOT / "docs" / "hardware-btv-e9.md",
            REPO_ROOT / "docs" / "flashing-and-pipeline.md",
            REPO_ROOT / "docs" / "i18n" / "pt-BR" / "README.md",
            REPO_ROOT / "docs" / "i18n" / "es" / "README.md",
            REPO_ROOT / "CONTRIBUTING.md",
            REPO_ROOT / "sources.toml",
            REPO_ROOT / "catalog" / "defaults.toml",
            REPO_ROOT / "i18n" / "en-US.toml",
            REPO_ROOT / "i18n" / "pt-BR.toml",
            REPO_ROOT / "i18n" / "es-ES.toml",
            REPO_ROOT / "schemas" / "board.schema.json",
            REPO_ROOT / "schemas" / "config.schema.json",
            REPO_ROOT / "schemas" / "defaults.schema.json",
            REPO_ROOT / "schemas" / "edition.schema.json",
            REPO_ROOT / "schemas" / "i18n.schema.json",
            REPO_ROOT / "schemas" / "profile.schema.json",
            REPO_ROOT / "schemas" / "remote.schema.json",
            REPO_ROOT / "schemas" / "sources.schema.json",
            REPO_ROOT / "README.md",
            REPO_ROOT / "AGENTS.md",
        ]
        for p in targets:
            self.assertTrue(p.is_file(), f"Arquivo esperado ausente: {p}")
            raw = p.read_bytes()
            self.assertNotIn(b"\r\n", raw, f"CRLF proibido em {p}")

        ff_script = (REPO_ROOT / "builder" / "build-ffmpeg-v4l2request.sh").read_text(encoding="utf-8")
        self.assertTrue(ff_script.startswith("#!/bin/bash\n"))
        self.assertIn("9b16b8731d78e596b4be0d720428ca42df642bb2d78342881ff7f5bc29fc9623", ff_script)
        self.assertIn("--enable-v4l2-request", ff_script)
        self.assertIn("h264_v4l2request", ff_script)

        img_script = (REPO_ROOT / "builder" / "build-image.sh").read_text(encoding="utf-8")
        for needle in (
            '"$TARGET" = "fusion"',
            '"$TARGET" = "tv"',
            '"$TARGET" = "pcbox"',
            '"$TARGET" = "libreelec"',
            '--rootfs-cache',
            '--uboot-fdt',
            'core-rootfs',
        ):
            self.assertIn(needle, img_script)

    def test_sources_toml_covers_armbian_nura_libreelec_and_kodi(self) -> None:
        data = tomllib.loads((REPO_ROOT / "sources.toml").read_text(encoding="utf-8"))
        hex64 = re.compile(r"^[0-9a-f]{64}$")

        self.assertRegex(data["rkbin"]["loader_sha256"], hex64)
        self.assertRegex(data["rootfs"]["minirootfs_sha256"], hex64)
        self.assertRegex(data["images"]["armbian"]["sha256"], hex64)
        self.assertRegex(data["images"]["libreelec"]["sha256"], hex64)

        nura = data["nura"]
        for key in ("home_url", "wiki_url", "pmbootstrap_repo", "pmaports_repo", "device_target"):
            self.assertTrue(nura[key].strip(), f"nura.{key} vazio")

        repo_ids = {r["id"] for r in data["kodi"]["repos"]}
        self.assertEqual(repo_ids, {"kodi_omega", "slyguy", "castagnait", "sandmann79"})

        refs_doc = (REPO_ROOT / "docs" / "UPSTREAM-REFERENCES.md").read_text(encoding="utf-8")
        for expected in ("armbian.com/boards/rk322x-box", "nura.eco", "ilmich.libreelec.tv", "mirrors.kodi.tv", "slyguy.uk"):
            self.assertIn(expected, refs_doc)

    def test_check_image_avoids_sigpipe_pipefail_on_large_dts(self) -> None:
        script = (REPO_ROOT / "builder" / "check-image.sh").read_text(encoding="utf-8")
        self.assertNotIn('printf \'%s\\n\' "$DTB_DTS"', script)
        self.assertNotIn('| grep -q "okay"', script)
        self.assertNotIn('| grep -q \'default-state = "off"\'', script)
        self.assertIn('TMP_DTS=$(mktemp', script)
        self.assertIn('rm -f "$TMP_DTS"', script)
        self.assertIn('/hdmi@200a0000/', script)
        self.assertIn('gpio-leds', script)
        self.assertIn('default-state = "off"', script)


if __name__ == "__main__":
    unittest.main()
