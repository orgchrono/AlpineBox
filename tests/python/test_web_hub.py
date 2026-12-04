import importlib.machinery
import importlib.util
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

REPO_ROOT = Path(__file__).resolve().parents[2]
WEB_HUB_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "web-hub"


def _load_web_hub_with_env(extra_env):
    loader = importlib.machinery.SourceFileLoader("linuxbox_web_hub_test_mod", str(WEB_HUB_PATH))
    spec = importlib.util.spec_from_loader("linuxbox_web_hub_test_mod", loader)
    mod = importlib.util.module_from_spec(spec)
    with mock.patch.dict(os.environ, extra_env, clear=False):
        loader.exec_module(mod)
    return mod


class TestWebHubWorkerArgsAndCsrf(unittest.TestCase):
    def test_env_csrf_token_overrides_generated_token(self):
        mod = _load_web_hub_with_env({"LINUXBOX_WEB_HUB_CSRF_TOKEN": "deadbeef12345678"})
        self.assertEqual(mod.CSRF_TOKEN, "deadbeef12345678")

        with tempfile.TemporaryDirectory() as td:
            tok_file = Path(td) / "web-hub.token"
            mod.persist_csrf_token(str(tok_file))
            self.assertEqual(tok_file.read_text(encoding="utf-8").strip(), "deadbeef12345678")

    def test_build_arg_parser_accepts_loopback_worker_flags(self):
        mod = _load_web_hub_with_env({})
        parser = mod.build_arg_parser()
        args = parser.parse_args(["--bind", "127.0.0.1", "--port", "8180", "--idle-timeout", "60"])
        self.assertEqual(args.bind, "127.0.0.1")
        self.assertEqual(args.port, 8180)
        self.assertEqual(args.idle_timeout, 60.0)


if __name__ == "__main__":
    unittest.main()
