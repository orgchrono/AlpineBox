from __future__ import annotations

import importlib.machinery
import importlib.util
from pathlib import Path
import re
import tomllib
import unittest

REPO_ROOT = Path(__file__).resolve().parents[2]
I18N_DIR = REPO_ROOT / "i18n"
DEFAULTS_TOML = REPO_ROOT / "catalog" / "defaults.toml"
LOCALES = ("en-US", "pt-BR", "es-ES")
EXPECTED_SECTIONS = {"cli", "tui", "errors", "ir", "netflix", "webhub", "kodi", "splash"}
PLACEHOLDER_RE = re.compile(r"\{([A-Za-z0-9_]+)\}")


def _extract_placeholders(text: str) -> list[str]:
    return sorted(PLACEHOLDER_RE.findall(text))


class TestSsotIntegrity(unittest.TestCase):
    def test_defaults_and_i18n_tomls_valid_and_pure_lf(self) -> None:
        self.assertTrue(DEFAULTS_TOML.is_file(), "catalog/defaults.toml missing")
        raw_def = DEFAULTS_TOML.read_bytes()
        self.assertNotIn(b"\r\n", raw_def, "CRLF forbidden in catalog/defaults.toml")
        defaults = tomllib.loads(raw_def.decode("utf-8"))
        for sec in ("defaults", "network", "paths", "ir", "leds", "hardware"):
            self.assertIn(sec, defaults, f"catalog/defaults.toml missing section [{sec}]")

        dicts: dict[str, dict] = {}
        for loc in LOCALES:
            path = I18N_DIR / f"{loc}.toml"
            self.assertTrue(path.is_file(), f"Missing dictionary {path}")
            raw = path.read_bytes()
            self.assertNotIn(b"\r\n", raw, f"CRLF forbidden in {path}")
            parsed = tomllib.loads(raw.decode("utf-8"))
            self.assertEqual(set(parsed.keys()), EXPECTED_SECTIONS, f"Section mismatch in {loc}")
            dicts[loc] = parsed

        base = dicts["en-US"]
        kodi_keys = set(base["kodi"].keys())
        self.assertEqual(kodi_keys, {f"s{i}" for i in range(32001, 32099)})

        for loc, doc in dicts.items():
            for sec, base_map in base.items():
                cur_map = doc[sec]
                self.assertEqual(set(cur_map.keys()), set(base_map.keys()), f"Key mismatch in {loc} [{sec}]")
                for key, base_val in base_map.items():
                    cur_val = cur_map[key]
                    self.assertIsInstance(cur_val, str)
                    self.assertTrue(cur_val.strip(), f"Empty string {loc} [{sec}].{key}")
                    self.assertEqual(
                        _extract_placeholders(cur_val),
                        _extract_placeholders(base_val),
                        f"Placeholder mismatch in {loc} [{sec}].{key}",
                    )

    def test_linuxtv_init_skin_strings_match_i18n_ssot(self) -> None:
        init_path = REPO_ROOT / "assets" / "usr-local-bin" / "linuxtv-init"
        loader = importlib.machinery.SourceFileLoader("linuxbox_linuxtv_init_ssot", str(init_path))
        spec = importlib.util.spec_from_loader("linuxbox_linuxtv_init_ssot", loader)
        mod = importlib.util.module_from_spec(spec)
        loader.exec_module(mod)

        en_doc = tomllib.loads((I18N_DIR / "en-US.toml").read_text(encoding="utf-8"))["kodi"]
        pt_doc = tomllib.loads((I18N_DIR / "pt-BR.toml").read_text(encoding="utf-8"))["kodi"]
        es_doc = tomllib.loads((I18N_DIR / "es-ES.toml").read_text(encoding="utf-8"))["kodi"]

        expected = tuple(
            (idx, en_doc[f"s{idx}"], pt_doc[f"s{idx}"], es_doc[f"s{idx}"])
            for idx in range(32001, 32099)
        )
        self.assertEqual(mod.LINUXBOX_SKIN_STRINGS, expected)

    def test_no_forbidden_hardcodes_or_legacy_root_ipc_in_target_scripts(self) -> None:
        bin_dir = REPO_ROOT / "assets" / "usr-local-bin"
        for path in bin_dir.iterdir():
            if not path.is_file():
                continue
            txt = path.read_text(encoding="utf-8", errors="ignore")
            self.assertNotIn(
                'uid = "1000"',
                txt,
                f"Forbidden hardcoded fallback uid=\"1000\" in {path.name}",
            )
            self.assertNotIn(
                "/tmp/linuxbox-kodi-action.json",
                txt,
                f"Forbidden legacy root IPC file /tmp/linuxbox-kodi-action.json in {path.name}",
            )
            if path.name == "linuxtv-init":
                # Verify Home.xml Netflix clicks never launch plugin://plugin.video.netflix directly bypassing accounts wrapper
                for line in txt.splitlines():
                    if "plugin.video.netflix" in line and "ActivateWindow(Videos," in line:
                        self.fail(f"Unguarded direct Netflix ActivateWindow in linuxtv-init: {line.strip()}")


if __name__ == "__main__":
    unittest.main()
