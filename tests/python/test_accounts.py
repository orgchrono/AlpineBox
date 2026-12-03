from __future__ import annotations

import importlib.machinery
import importlib.util
import io
import json
from pathlib import Path
import sqlite3
import stat
import struct
import sys
import tempfile
import unittest
from unittest import mock
import urllib.error
import xml.etree.ElementTree as ET
import zlib

REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPT_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "account-hub"


def _load_hub():
    loader = importlib.machinery.SourceFileLoader("linuxbox_account_hub", str(SCRIPT_PATH))
    spec = importlib.util.spec_from_loader("linuxbox_account_hub", loader)
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


# Independent GF(256) tables (primitive poly 0x11D) for RS syndrome verification.
def _build_gf256() -> tuple[list[int], list[int]]:
    exp = [0] * 512
    log = [0] * 256
    val = 1
    for i in range(255):
        exp[i] = val
        log[val] = i
        val <<= 1
        if val & 0x100:
            val ^= 0x11D
    for i in range(255, 512):
        exp[i] = exp[i - 255]
    return exp, log


_GF_EXP, _GF_LOG = _build_gf256()


def _gf_mul(a: int, b: int) -> int:
    if a == 0 or b == 0:
        return 0
    return _GF_EXP[_GF_LOG[a] + _GF_LOG[b]]


def _rs_syndromes(block_bytes: list[int], ec_count: int) -> list[int]:
    syndromes: list[int] = []
    for i in range(ec_count):
        root = _GF_EXP[i]
        acc = 0
        for byte_val in block_bytes:
            acc = _gf_mul(acc, root) ^ byte_val
        syndromes.append(acc)
    return syndromes


def _decode_qr_reference(tc: unittest.TestCase, mod, matrix: list[list[bool]]) -> str:
    """Independently decode & verify an ISO/IEC 18004 EC-M QR matrix."""
    size = len(matrix)
    tc.assertGreaterEqual(size, 21)
    for row in matrix:
        tc.assertEqual(len(row), size)

    version = (size - 17) // 4
    tc.assertEqual(21 + (version - 1) * 4, size)
    tc.assertIn(version, mod.QR_VERSION_SPECS)

    # 1. Verify Finder patterns + 1-module white separators
    for r0, c0 in ((0, 0), (0, size - 7), (size - 7, 0)):
        for dr in range(-1, 8):
            for dc in range(-1, 8):
                r, c = r0 + dr, c0 + dc
                if 0 <= r < size and 0 <= c < size:
                    in_outer = 0 <= dr <= 6 and 0 <= dc <= 6 and (dr in (0, 6) or dc in (0, 6))
                    in_core = 2 <= dr <= 4 and 2 <= dc <= 4
                    tc.assertEqual(matrix[r][c], in_outer or in_core, f"finder mismatch ({r},{c})")

    # 2. Verify timing patterns and dark module
    for idx in range(8, size - 8):
        tc.assertEqual(matrix[6][idx], (idx % 2) == 0, f"timing row mismatch col={idx}")
        tc.assertEqual(matrix[idx][6], (idx % 2) == 0, f"timing col mismatch row={idx}")
    tc.assertTrue(matrix[4 * version + 9][8], "dark module must be True")

    # 3. Verify & decode Format info (EC Level M == 0b00, mask 0..7)
    fmt_a_coords = (
        [(8, i) for i in range(6)]
        + [(8, 7), (8, 8), (7, 8)]
        + [(5 - i, 8) for i in range(6)]
    )
    fmt_b_coords = (
        [(size - 1 - i, 8) for i in range(7)]
        + [(8, size - 8 + i) for i in range(8)]
    )
    fmt_a = 0
    for r, c in fmt_a_coords:
        fmt_a = (fmt_a << 1) | int(matrix[r][c])
    fmt_b = 0
    for r, c in fmt_b_coords:
        fmt_b = (fmt_b << 1) | int(matrix[r][c])
    tc.assertEqual(fmt_a, fmt_b, "format info copies disagree")

    raw_fmt = fmt_a ^ 0x5412
    fmt_rem = raw_fmt
    for shift in range(14, 9, -1):
        if fmt_rem & (1 << shift):
            fmt_rem ^= 0x537 << (shift - 10)
    tc.assertEqual(fmt_rem, 0, "format BCH(15,5) syndrome != 0")

    fmt_info = raw_fmt >> 10
    ec_level_bits = (fmt_info >> 3) & 0x3
    mask = fmt_info & 0x7
    tc.assertEqual(ec_level_bits, 0b00, "expected EC Level M (0b00)")

    # 4. Verify version bits for Version >= 7
    if version >= 7:
        ver_bl = 0
        ver_tr = 0
        for k in range(18):
            r = size - 11 + (k % 3)
            c = k // 3
            ver_bl |= int(matrix[r][c]) << k
            ver_tr |= int(matrix[c][r]) << k
        tc.assertEqual(ver_bl, ver_tr, "version info blocks disagree")
        vrem = ver_bl
        for shift in range(17, 11, -1):
            if vrem & (1 << shift):
                vrem ^= 0x1F25 << (shift - 12)
        tc.assertEqual(vrem, 0, "version BCH(18,6) syndrome != 0")
        tc.assertEqual(ver_bl >> 12, version)

    # 5. Reconstruct function map & verify alignment patterns
    _, data_cw_total, ec_len, g1_cnt, g1_len, g2_cnt, g2_len, align_coords = mod.QR_VERSION_SPECS[version]
    is_func = [[False] * size for _ in range(size)]
    for r0, c0 in ((0, 0), (0, size - 7), (size - 7, 0)):
        for dr in range(-1, 8):
            for dc in range(-1, 8):
                r, c = r0 + dr, c0 + dc
                if 0 <= r < size and 0 <= c < size:
                    is_func[r][c] = True
    for cy in align_coords:
        for cx in align_coords:
            if (cy <= 8 and cx <= 8) or (cy <= 8 and cx >= size - 8) or (cy >= size - 8 and cx <= 8):
                continue
            for dr in range(-2, 3):
                for dc in range(-2, 3):
                    tc.assertEqual(matrix[cy + dr][cx + dc], max(abs(dr), abs(dc)) in (0, 2))
                    is_func[cy + dr][cx + dc] = True
    for idx in range(size):
        is_func[6][idx] = True
        is_func[idx][6] = True
    is_func[4 * version + 9][8] = True
    for r, c in fmt_a_coords + fmt_b_coords:
        is_func[r][c] = True
    if version >= 7:
        for k in range(18):
            r = size - 11 + (k % 3)
            c = k // 3
            is_func[r][c] = True
            is_func[c][r] = True

    def _mask_cond(m: int, r: int, c: int) -> bool:
        if m == 0:
            return (r + c) % 2 == 0
        if m == 1:
            return r % 2 == 0
        if m == 2:
            return c % 3 == 0
        if m == 3:
            return (r + c) % 3 == 0
        if m == 4:
            return (r // 2 + c // 3) % 2 == 0
        if m == 5:
            return ((r * c) % 2 + (r * c) % 3) == 0
        if m == 6:
            return (((r * c) % 2 + (r * c) % 3) % 2) == 0
        return (((r + c) % 2 + (r * c) % 3) % 2) == 0

    # 6. Extract unmasked data+EC zigzag bits
    bits: list[int] = []
    upward = True
    right = size - 1
    while right >= 1:
        if right == 6:
            right -= 1
        rows = range(size - 1, -1, -1) if upward else range(size)
        for r in rows:
            for dc in (0, 1):
                c = right - dc
                if not is_func[r][c]:
                    bits.append(int(matrix[r][c] ^ _mask_cond(mask, r, c)))
        upward = not upward
        right -= 2

    total_blocks = g1_cnt + g2_cnt
    total_cw = data_cw_total + ec_len * total_blocks
    codewords: list[int] = []
    for i in range(total_cw):
        val = 0
        for b in bits[i * 8 : (i + 1) * 8]:
            val = (val << 1) | b
        codewords.append(val)

    # 7. De-interleave blocks & verify Reed-Solomon syndromes == 0
    block_lengths = [g1_len] * g1_cnt + [g2_len] * g2_cnt
    data_blocks: list[list[int]] = [[] for _ in range(total_blocks)]
    ec_blocks: list[list[int]] = [[] for _ in range(total_blocks)]
    pos = 0
    max_len = max(block_lengths)
    for col in range(max_len):
        for bidx, blen in enumerate(block_lengths):
            if col < blen:
                data_blocks[bidx].append(codewords[pos])
                pos += 1
    for _ in range(ec_len):
        for bidx in range(total_blocks):
            ec_blocks[bidx].append(codewords[pos])
            pos += 1

    for bidx in range(total_blocks):
        full_block = data_blocks[bidx] + ec_blocks[bidx]
        tc.assertEqual(_rs_syndromes(full_block, ec_len), [0] * ec_len, f"RS error in V{version} blk {bidx}")

    # 8. Decode Byte-mode payload and verify ISO 0xEC / 0x11 padding
    data_stream = [b for blk in data_blocks for b in blk]
    tc.assertEqual(len(data_stream), data_cw_total)
    data_bits: list[int] = []
    for byte_val in data_stream:
        for shift in range(7, -1, -1):
            data_bits.append((byte_val >> shift) & 1)

    def _take_bits(start: int, width: int) -> tuple[int, int]:
        out = 0
        for b in data_bits[start : start + width]:
            out = (out << 1) | b
        return out, start + width

    mode, cursor = _take_bits(0, 4)
    tc.assertEqual(mode, 0b0100, "expected Byte mode 0b0100")
    count_bits = 8 if version <= 9 else 16
    byte_count, cursor = _take_bits(cursor, count_bits)
    payload_bytes = bytearray()
    for _ in range(byte_count):
        val, cursor = _take_bits(cursor, 8)
        payload_bytes.append(val)

    # Verify remainder pad bytes alternate 0xEC, 0x11
    next_byte_idx = (cursor + 4 + 7) // 8
    pad_seq = (0xEC, 0x11)
    for idx, actual in enumerate(data_stream[next_byte_idx:]):
        tc.assertEqual(actual, pad_seq[idx & 1], f"pad byte mismatch at idx={idx}")

    return bytes(payload_bytes).decode("utf-8")


class TestBtvAccountHub(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.mod = _load_hub()

    def test_qr_encoder_roundtrip_versions_1_to_10(self):
        samples = [
            "ok",  # V1 (2 <= 14)
            "http://10.0.0.5:8080",  # V2 (20 <= 26)
            "http://192.168.100.5:8080/accounts",  # V3 (34 <= 42)
            "https://www.google.com/device?user_code=KXZ-XYB-QGWK",  # V4 (52 <= 62)
            "https://www.disneyplus.com/begin?profile=" + "a" * 34,  # V5 (75 <= 84)
            "https://paramountplus.com/activate?" + "x=1&" * 15,  # V6 (95 <= 106)
            "https://www.youtube.com/activate?" + "k=9&" * 21,  # V7 (117 <= 122, has version bits)
            "https://example.com/auth?" + "v=" + "B" * 115,  # V8 (142 <= 152, mixed groups)
            "https://example.com/auth?" + "v=" + "C" * 145,  # V9 (172 <= 180, mixed groups)
            "https://example.com/auth?" + "v=" + "D" * 175,  # V10 (202 <= 213, 16-bit byte length)
        ]
        seen_versions = set()
        for sample in samples:
            matrix = self.mod.encode_qr_matrix(sample)
            version = (len(matrix) - 17) // 4
            seen_versions.add(version)
            decoded = _decode_qr_reference(self, self.mod, matrix)
            self.assertEqual(decoded, sample)
        self.assertEqual(seen_versions, set(range(1, 11)))

        with self.assertRaises(ValueError):
            self.mod.encode_qr_matrix("X" * 214)

    def test_qr_png_rendering_and_write_pruning(self):
        url = "https://www.google.com/device?user_code=KXZ-XYB-QGWK"
        matrix = self.mod.encode_qr_matrix(url)
        box_size = 6
        border = 4
        expected_dim = (len(matrix) + border * 2) * box_size

        png_bytes = self.mod.render_qr_png(url, box_size=box_size, border=border)
        self.assertTrue(png_bytes.startswith(b"\x89PNG\r\n\x1a\n"))

        # Parse PNG chunks (IHDR + IDAT + IEND)
        pos = 8
        chunks: list[tuple[bytes, bytes]] = []
        while pos < len(png_bytes):
            length = struct.unpack(">I", png_bytes[pos : pos + 4])[0]
            tag = png_bytes[pos + 4 : pos + 8]
            data = png_bytes[pos + 8 : pos + 8 + length]
            crc_actual = struct.unpack(">I", png_bytes[pos + 8 + length : pos + 12 + length])[0]
            self.assertEqual(crc_actual, zlib.crc32(tag + data) & 0xFFFFFFFF)
            chunks.append((tag, data))
            pos += 12 + length

        self.assertEqual(chunks[0][0], b"IHDR")
        width, height, bit_depth, color_type, *_ = struct.unpack(">IIBBBBB", chunks[0][1])
        self.assertEqual((width, height), (expected_dim, expected_dim))
        self.assertEqual((bit_depth, color_type), (8, 0))
        self.assertEqual(chunks[-1][0], b"IEND")

        raw_img = zlib.decompress(b"".join(d for tag, d in chunks if tag == b"IDAT"))
        self.assertEqual(len(raw_img), expected_dim * (1 + expected_dim))

        with tempfile.TemporaryDirectory() as tmp:
            tdir = Path(tmp)
            p1 = self.mod.write_qr_png("https://www.google.com/device?user_code=AAA-BBB-CCC", out_dir=tdir, prefix="linuxbox-test-")
            p2 = self.mod.write_qr_png(url, out_dir=tdir, prefix="linuxbox-test-")
            self.assertNotEqual(p1, p2)
            self.assertFalse(p1.exists(), "previous prefixed QR PNG should be pruned")
            self.assertTrue(p2.is_file())
            self.assertTrue(p2.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"))

    def test_extract_device_login_variants(self):
        yt = self.mod.extract_device_login(
            "Sign In",
            "[B]Go to google.com/device[/B][CR]and enter the following code: [B]KXZ-XYB-QGWK[/B]",
        )
        self.assertIsNotNone(yt)
        self.assertEqual(yt["url"], "google.com/device")
        self.assertEqual(yt["code"], "KXZ-XYB-QGWK")
        self.assertEqual(yt["qr_url"], "https://www.google.com/device?user_code=KXZ-XYB-QGWK")

        yt_act = self.mod.extract_device_login(
            "YouTube",
            "Visit youtube.com/activate and enter code: ABCD-EFGH",
        )
        self.assertIsNotNone(yt_act)
        self.assertEqual(yt_act["code"], "ABCD-EFGH")
        self.assertEqual(yt_act["qr_url"], "https://www.youtube.com/activate?user_code=ABCD-EFGH")

        disney = self.mod.extract_device_login(
            "Disney+",
            "Go to https://www.disneyplus.com/begin and enter code 1234-5678",
        )
        self.assertIsNotNone(disney)
        self.assertEqual(disney["code"], "1234-5678")
        self.assertEqual(disney["qr_url"], "https://www.disneyplus.com/begin")

        max_info = self.mod.extract_device_login(
            "Max",
            "Acesse max.com/providers e informe o codigo XY98ZT",
        )
        self.assertIsNotNone(max_info)
        self.assertEqual(max_info["code"], "XY98ZT")
        self.assertEqual(max_info["qr_url"], "https://max.com/providers")

        pplus = self.mod.extract_device_login(
            "Paramount+",
            "Go to paramountplus.com/activate\nCode: Q1W2E3",
        )
        self.assertIsNotNone(pplus)
        self.assertEqual(pplus["code"], "Q1W2E3")
        self.assertEqual(pplus["qr_url"], "https://paramountplus.com/activate")

        self.assertIsNone(self.mod.extract_device_login("Exit Kodi?", "Are you sure you want to exit?"))
        self.assertIsNone(self.mod.extract_device_login("", "Buffering stream 45%"))

    def test_detect_streaming_services_non_destructive(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            addons = home / ".kodi" / "addons"
            addon_data = home / ".kodi" / "userdata" / "addon_data"
            for aid in (
                "plugin.video.youtube",
                "slyguy.disney.plus",
                "plugin.video.netflix",
                "plugin.video.amazon-test",
                "slyguy.max",
                "slyguy.pluto.tv.provider",
            ):
                (addons / aid).mkdir(parents=True, exist_ok=True)
                (addon_data / aid).mkdir(parents=True, exist_ok=True)

            # YouTube access_manager.json
            (addon_data / "plugin.video.youtube" / "access_manager.json").write_text(
                json.dumps(
                    {
                        "access_manager": {
                            "current_user": "0",
                            "users": {
                                "0": {
                                    "name": "Sala YouTube",
                                    "access_token": "yt-secret",
                                    "refresh_token": "yt-refresh",
                                }
                            },
                        }
                    }
                ),
                encoding="utf-8",
            )

            # SlyGuy settings.db (Disney+ active, Max without token)
            sly_db = addon_data / "script.module.slyguy" / "settings.db"
            sly_db.parent.mkdir(parents=True, exist_ok=True)
            con = sqlite3.connect(str(sly_db))
            con.execute("CREATE TABLE settings (addon_id TEXT, key TEXT, value TEXT, PRIMARY KEY (addon_id, key))")
            con.execute("INSERT INTO settings VALUES ('slyguy.disney.plus', 'userdata_access_token', '\"tok-123\"')")
            con.execute("INSERT INTO settings VALUES ('slyguy.disney.plus', 'userdata_profile', '\"Daniel\"')")
            con.execute("INSERT INTO settings VALUES ('slyguy.max', 'userdata_device_id', '\"dev-1\"')")
            con.commit()
            con.close()
            sly_mtime_before = sly_db.stat().st_mtime_ns

            # Netflix nf_local.sqlite3
            nf_db = addon_data / "plugin.video.netflix" / "database" / "nf_local.sqlite3"
            nf_db.parent.mkdir(parents=True, exist_ok=True)
            ncon = sqlite3.connect(str(nf_db))
            ncon.execute("CREATE TABLE profiles (Guid TEXT, ProfileName TEXT)")
            ncon.execute("CREATE TABLE session (name TEXT, value TEXT)")
            ncon.execute("INSERT INTO profiles VALUES ('p1', 'Familia')")
            ncon.execute("INSERT INTO session VALUES ('cookie', 'keep')")
            ncon.commit()
            ncon.close()
            nf_mtime_before = nf_db.stat().st_mtime_ns

            # Amazon VOD accounts.lst
            amz_cfg = addon_data / "plugin.video.amazon-test" / "config"
            amz_cfg.mkdir(parents=True, exist_ok=True)
            (amz_cfg / "accounts.lst").write_text(
                json.dumps([{"name": "Casa Amazon", "cookie": {"ubid": "123"}}]),
                encoding="utf-8",
            )

            detected = {item["id"]: item for item in self.mod.detect_streaming_services(home)}
            self.assertEqual(detected["youtube"]["status"], "partial")
            self.assertFalse(detected["youtube"]["connected"])
            self.assertEqual(detected["youtube"]["account_label"], "Sala YouTube")
            self.assertEqual(detected["ytfree"]["status"], "not_installed")
            self.assertEqual(detected["disney"]["status"], "connected")
            self.assertEqual(detected["disney"]["account_label"], "Daniel")
            self.assertEqual(detected["netflix"]["status"], "connected")
            self.assertEqual(detected["netflix"]["account_label"], "Familia")
            self.assertEqual(detected["prime"]["status"], "connected")
            self.assertEqual(detected["prime"]["account_label"], "Casa Amazon")
            self.assertEqual(detected["max"]["status"], "disconnected")
            self.assertEqual(detected["pluto"]["status"], "free")
            self.assertEqual(detected["paramount"]["status"], "not_installed")

            self.assertEqual(sly_db.stat().st_mtime_ns, sly_mtime_before)
            self.assertEqual(nf_db.stat().st_mtime_ns, nf_mtime_before)

    def test_vault_crud_redaction_and_youtube_api_keys(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            yt_dir = home / ".kodi" / "userdata" / "addon_data" / "plugin.video.youtube"
            yt_dir.mkdir(parents=True, exist_ok=True)
            yt_settings = yt_dir / "settings.xml"
            yt_settings.write_text(
                '<settings version="2">\n'
                '  <setting id="kodion.thumbnail.size" default="false">5</setting>\n'
                '</settings>\n',
                encoding="utf-8",
            )
            (yt_dir / "api_keys.json").write_text(
                json.dumps({"keys": {"developer": {"script.test": {"origin": "script.test"}}, "user": {}}}),
                encoding="utf-8",
            )

            vault = self.mod.upsert_profile(
                home,
                {
                    "label": "Sala",
                    "email": "sala@example.com",
                    "default_password": "secret-default",
                    "service_passwords": {"netflix": "secret-nf"},
                    "youtube_api_key": "AIzaKey",
                    "youtube_client_id": "cid-123.apps.googleusercontent.com",
                    "youtube_client_secret": "GOCSPX-secret",
                },
            )
            self.assertEqual(vault["default_profile"], "sala")

            # Editing without re-sending password preserves existing secrets
            vault2 = self.mod.upsert_profile(
                home,
                {"id": "sala", "label": "Sala TV", "default_password": ""},
            )
            self.assertEqual(vault2["profiles"][0]["label"], "Sala TV")
            self.assertEqual(vault2["profiles"][0]["default_password"], "secret-default")

            # Add second profile and test default switching
            self.mod.upsert_profile(home, {"label": "Quarto", "email": "quarto@example.com"})
            self.mod.set_default_profile(home, "quarto")
            self.assertEqual(self.mod.load_vault(home)["default_profile"], "quarto")

            # Public view never leaks plaintext passwords/secrets
            pub_text = json.dumps(self.mod.public_vault_view(self.mod.load_vault(home)))
            self.assertNotIn("secret-default", pub_text)
            self.assertNotIn("secret-nf", pub_text)
            self.assertNotIn("GOCSPX-secret", pub_text)

            # Credential resolution uses service override first, fallback to default_password
            self.assertEqual(
                self.mod.resolve_profile_credentials(home, "sala", "netflix"),
                ("sala", "sala@example.com", "secret-nf"),
            )
            self.assertEqual(
                self.mod.resolve_profile_credentials(home, "sala", "prime"),
                ("sala", "sala@example.com", "secret-default"),
            )

            # Non-destructive YouTube API key application to settings.xml + api_keys.json
            apply_res = self.mod.apply_youtube_api_keys(home, "sala")
            self.assertEqual(apply_res["status"], "applied")
            self.assertIn("plugin://plugin.video.youtube/api/update/", apply_res["kodi_update_builtin"])

            yt_root = ET.parse(yt_settings).getroot()
            by_id = {el.attrib["id"]: el.text for el in yt_root.findall("./setting")}
            self.assertEqual(by_id["kodion.thumbnail.size"], "5")
            self.assertEqual(by_id["youtube.api.key"], "AIzaKey")
            self.assertEqual(by_id["youtube.api.id"], "cid-123")
            self.assertEqual(by_id["youtube.api.secret"], "GOCSPX-secret")

            store = json.loads((yt_dir / "api_keys.json").read_text(encoding="utf-8"))
            self.assertEqual(store["keys"]["developer"], {"script.test": {"origin": "script.test"}})
            self.assertEqual(
                store["keys"]["user"],
                {"api_key": "AIzaKey", "client_id": "cid-123", "client_secret": "GOCSPX-secret"},
            )

            self.mod.delete_profile(home, "quarto")
            self.assertEqual(self.mod.load_vault(home)["default_profile"], "sala")

    def test_youtube_auth_state_four_states_and_oauth_steps(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            yt_dir = home / ".kodi" / "userdata" / "addon_data" / "plugin.video.youtube"
            yt_dir.mkdir(parents=True, exist_ok=True)

            # 1. Nothing configured -> api_missing
            st0 = self.mod.youtube_auth_state(home)
            self.assertEqual(st0["status"], "api_missing")
            self.assertFalse(st0["api_v3_ready"])
            self.assertEqual(st0["step_label"], "Passo 1/2: YouTube on TV")

            # 2. tv + vr present in access_manager.json, no API v3 -> partial
            (yt_dir / "access_manager.json").write_text(
                json.dumps(
                    {
                        "access_manager": {
                            "current_user": 0,
                            "users": {
                                "0": {
                                    "name": "Default",
                                    "access_token": "tok_tv||tok_vr|",
                                    "refresh_token": "ref_tv||ref_vr|",
                                }
                            },
                        }
                    }
                ),
                encoding="utf-8",
            )
            st1 = self.mod.youtube_auth_state(home)
            self.assertEqual(st1["status"], "partial")
            self.assertEqual(st1["slots"], {"tv": True, "user": False, "vr": True})
            self.assertEqual(st1["missing_slots"], [])

            # 3. Configure API v3 keys while tv+vr already ok -> still partial needing only 1 user step
            self.mod.apply_youtube_api_keys(
                home,
                api_key="AIzaSy" + "X" * 24,
                client_id="999-abc.apps.googleusercontent.com",
                client_secret="GOCSPX-abc",
            )
            st2 = self.mod.youtube_auth_state(home)
            self.assertEqual(st2["status"], "partial")
            self.assertTrue(st2["api_v3_ready"])
            self.assertTrue(st2["keys_synced"])
            self.assertEqual(st2["next_slot"], "user")
            self.assertEqual(st2["step_total"], 1)
            self.assertEqual(st2["step_label"], "Passo 1/1: Sua API Google (YouTube)")

            # 4. All 3 OAuth slots present + API v3 -> connected
            (yt_dir / "access_manager.json").write_text(
                json.dumps(
                    {
                        "access_manager": {
                            "current_user": 0,
                            "users": {
                                "0": {
                                    "name": "Daniel",
                                    "access_token": "tok_tv|tok_user|tok_vr|",
                                    "refresh_token": "ref_tv|ref_user|ref_vr|",
                                }
                            },
                        }
                    }
                ),
                encoding="utf-8",
            )
            st3 = self.mod.youtube_auth_state(home)
            self.assertEqual(st3["status"], "connected")
            self.assertEqual(st3["slots"], {"tv": True, "user": True, "vr": True})
            self.assertEqual(st3["step_label"], "")

            # 5. API v3 configured cleanly without tokens -> ready_for_oauth
            (yt_dir / "access_manager.json").unlink()
            st4 = self.mod.youtube_auth_state(home)
            self.assertEqual(st4["status"], "ready_for_oauth")
            self.assertEqual(st4["step_total"], 3)
            self.assertEqual(st4["step_label"], "Passo 1/3: YouTube on TV")

    def test_parse_google_oauth_json_and_validate_api_key(self):
        installed_raw = json.dumps(
            {
                "installed": {
                    "client_id": "12345-xyz.apps.googleusercontent.com",
                    "client_secret": "GOCSPX-secret-val",
                }
            }
        )
        p1 = self.mod.parse_google_oauth_json(installed_raw)
        self.assertEqual(p1, {"client_id": "12345-xyz", "client_secret": "GOCSPX-secret-val", "api_key": ""})

        web_raw = json.dumps({"web": {"client_id": "67890-web", "client_secret": "sec-2", "api_key": "AIza-123"}})
        self.assertEqual(
            self.mod.parse_google_oauth_json(web_raw),
            {"client_id": "67890-web", "client_secret": "sec-2", "api_key": "AIza-123"},
        )

        with self.assertRaises(ValueError):
            self.mod.parse_google_oauth_json("{}")

        # Format guard without HTTP call
        short = self.mod.validate_youtube_api_key("short")
        self.assertFalse(short["valid"])
        self.assertEqual(short["reason"], "format_invalid")

        # HTTP 200 valid response
        class _Resp:
            status = 200
            def __enter__(self):
                return self
            def __exit__(self, *a):
                return False

        with mock.patch("urllib.request.urlopen", return_value=_Resp()):
            ok_res = self.mod.validate_youtube_api_key("AIzaSyValidKey123456789012345")
            self.assertTrue(ok_res["valid"])
            self.assertEqual(ok_res["reason"], "ok")

        # HTTPError accessNotConfigured
        err_payload = json.dumps({"error": {"message": "disabled", "errors": [{"reason": "accessNotConfigured"}]}}).encode("utf-8")
        http_err = urllib.error.HTTPError("https://www.googleapis.com/", 403, "Forbidden", {}, io.BytesIO(err_payload))
        try:
            with mock.patch("urllib.request.urlopen", side_effect=http_err):
                bad_res = self.mod.validate_youtube_api_key("AIzaSyDisabled123456789012345")
                self.assertFalse(bad_res["valid"])
                self.assertEqual(bad_res["reason"], "accessNotConfigured")
        finally:
            http_err.close()

    def test_extract_device_login_key_requirement_and_oauth_hint(self):
        gate = self.mod.extract_device_login(
            "YouTube: accessNotConfigured",
            "The YouTube add-on now requires that you use your own API keys.[CR]https://ytaddon.page.link/keys",
            hub_url="http://192.168.100.5:8080/accounts",
        )
        self.assertIsNotNone(gate)
        self.assertEqual(gate["kind"], "api_key_required")
        self.assertEqual(gate["code"], "API v3")
        self.assertEqual(gate["qr_url"], "http://192.168.100.5:8080/accounts#google")

        yt_oauth = self.mod.extract_device_login(
            "Sign In",
            "Go to google.com/device code: ABCD-EFGH",
            yt_state={"step_label": "Passo 1/1: Sua API Google (YouTube)"},
        )
        self.assertIsNotNone(yt_oauth)
        self.assertEqual(yt_oauth["kind"], "youtube_oauth")
        self.assertEqual(yt_oauth["hint"], "Passo 1/1: Sua API Google (YouTube)")

    def test_discover_existing_emails_and_netflix_authkey(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            addon_data = home / ".kodi" / "userdata" / "addon_data"
            sly_db = addon_data / "script.module.slyguy" / "settings.db"
            sly_db.parent.mkdir(parents=True, exist_ok=True)
            con = sqlite3.connect(str(sly_db))
            con.execute("CREATE TABLE settings (addon_id TEXT, key TEXT, value TEXT, PRIMARY KEY (addon_id, key))")
            con.execute("INSERT INTO settings VALUES ('slyguy.disney.plus', 'userdata_username', '\"user@example.com\"')")
            con.execute("INSERT INTO settings VALUES ('slyguy.max', 'userdata_username', '\"USER@example.com\"')")
            con.commit()
            con.close()
            mtime_before = sly_db.stat().st_mtime_ns

            amz_cfg = addon_data / "plugin.video.amazon-test" / "config"
            amz_cfg.mkdir(parents=True, exist_ok=True)
            (amz_cfg / "accounts.lst").write_text(
                json.dumps([{"email": "prime@example.com"}]),
                encoding="utf-8",
            )

            found = self.mod.discover_existing_emails(home)
            self.assertEqual([f["email"] for f in found], ["user@example.com", "prime@example.com"])
            self.assertEqual(sly_db.stat().st_mtime_ns, mtime_before)

            with self.assertRaises(ValueError):
                self.mod.save_netflix_authkey(home, b"short")

            self.assertFalse(self.mod.has_netflix_authkey(home))
            saved_p = self.mod.save_netflix_authkey(home, b"NF_AUTH_KEY_PAYLOAD_0123456789")
            self.assertTrue(self.mod.has_netflix_authkey(home))
            self.assertEqual(saved_p.read_bytes(), b"NF_AUTH_KEY_PAYLOAD_0123456789")
            if sys.platform != "win32":
                self.assertEqual(stat.S_IMODE(saved_p.stat().st_mode), 0o600)

    def test_ytfree_video_id_parser_renderers_and_state(self):
        self.assertEqual(self.mod.ytfree_extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=5"), "dQw4w9WgXcQ")
        self.assertEqual(self.mod.ytfree_extract_video_id("https://youtu.be/rFZHOHl-L8A"), "rFZHOHl-L8A")
        self.assertEqual(self.mod.ytfree_extract_video_id("https://youtube.com/shorts/n61ULEU7CO0"), "n61ULEU7CO0")
        self.assertEqual(self.mod.ytfree_extract_video_id("zW5wpJY1rgQ"), "zW5wpJY1rgQ")
        self.assertEqual(self.mod.ytfree_extract_video_id("busca normal sem id"), "")

        sample_json = {
            "contents": [
                {
                    "videoRenderer": {
                        "videoId": "rFZHOHl-L8A",
                        "title": {"runs": [{"text": "Video Um"}]},
                        "ownerText": {"runs": [{"text": "Canal A"}]},
                        "lengthText": {"simpleText": "10:15"},
                        "shortViewCountText": {"simpleText": "1,2 mi"},
                    }
                },
                {
                    "compactVideoRenderer": {
                        "videoId": "n61ULEU7CO0",
                        "title": {"simpleText": "Video Dois"},
                        "shortBylineText": {"runs": [{"text": "Canal B"}]},
                        "lengthText": {"simpleText": "3:05"},
                    }
                },
            ]
        }
        items = self.mod._ytfree_parse_renderers(sample_json)
        self.assertEqual(len(items), 2)
        self.assertEqual(items[0]["title"], "Video Um")
        self.assertEqual(items[0]["thumb"], "https://i.ytimg.com/vi/rFZHOHl-L8A/hq720.jpg")
        self.assertEqual(items[1]["channel"], "Canal B")

        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            self.mod.ytfree_record_search(home, "rock anos 80")
            self.mod.ytfree_record_search(home, "natureza 4k")
            st = self.mod.ytfree_load_state(home)
            self.assertEqual(st["history"], ["natureza 4k", "rock anos 80"])

            added, st_fav = self.mod.ytfree_toggle_favorite(home, items[0])
            self.assertTrue(added)
            self.assertEqual(len(st_fav["favorites"]), 1)
            added2, st_fav2 = self.mod.ytfree_toggle_favorite(home, items[0])
            self.assertFalse(added2)
            self.assertEqual(st_fav2["favorites"], [])


if __name__ == "__main__":
    unittest.main()
