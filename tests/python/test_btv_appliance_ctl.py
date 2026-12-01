import ast
import json
import re
import tempfile
import tomllib
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
APPLIANCE_CTL = REPO_ROOT / "assets" / "usr-local-bin" / "btv-appliance-ctl"
PROFILES_DIR = REPO_ROOT / "profiles"


class TestBtvApplianceCtl(unittest.TestCase):
    def setUp(self):
        self.raw_bytes = APPLIANCE_CTL.read_bytes()
        self.text = self.raw_bytes.decode("utf-8")

    def test_lf_line_endings_and_shebang(self):
        self.assertNotIn(b"\r\n", self.raw_bytes, "btv-appliance-ctl must use Unix LF line endings")
        self.assertTrue(self.text.startswith("#!/bin/sh\n"))

    def test_ssot_profiles_catalog_and_aliases(self):
        self.assertIn("/etc/btv/profiles.json", self.text)
        self.assertNotIn("apk add --no-cache \"$pkg\"", self.text)
        for alias in ("hub_sala", "cloud_seedbox", "produtividade_kiosk", "iot_print_cam"):
            self.assertIn(alias, self.text)

        ssot_ids = set()
        for toml_path in sorted(PROFILES_DIR.glob("*.toml")):
            spec = tomllib.loads(toml_path.read_text(encoding="utf-8"))
            ssot_ids.add(spec["id"])

        for canonical in ("hub-sala", "jukebox", "nas-cloud", "kiosk", "iot-print-cam"):
            self.assertIn(canonical, ssot_ids)
            self.assertIn(canonical, self.text)

    def test_embedded_python_snippets_parse_and_query(self):
        snippets = re.findall(r"<< '(EOF_[A-Z]+)'\n(.*?)\n\1", self.text, flags=re.S)
        py_snippets = [body for tag, body in snippets if tag in ("EOF_PY", "EOF_LIST")]
        self.assertEqual(len(py_snippets), 2)
        for code in py_snippets:
            ast.parse(code)

        catalog = {}
        for toml_path in sorted(PROFILES_DIR.glob("*.toml")):
            spec = tomllib.loads(toml_path.read_text(encoding="utf-8"))
            catalog[spec["id"]] = spec

        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False, encoding="utf-8") as tmp:
            json.dump(catalog, tmp)
            tmp_path = Path(tmp.name)

        try:
            loaded = json.loads(tmp_path.read_text(encoding="utf-8"))
            self.assertIn("hub-sala", loaded)
            self.assertIn("avahi", loaded["hub-sala"]["packages"]["alpine_optional"])
            self.assertEqual(
                loaded["hub-sala"]["openrc"]["default"][0],
                "avahi-daemon",
            )
        finally:
            tmp_path.unlink(missing_ok=True)

    def test_install_auto_elevates_and_adblock_blocks_ipv4_ipv6(self):
        self.assertIn('exec sudo -n "$0" "$@"', self.text)
        for domain in (
            "doubleclick.net",
            "googlesyndication.com",
            "googleadservices.com",
            "adservice.google.com",
            "pagead2.googlesyndication.com",
        ):
            self.assertIn(f"address=/{domain}/", self.text)
            self.assertNotIn(f"address=/{domain}/0.0.0.0", self.text)


if __name__ == "__main__":
    unittest.main()
