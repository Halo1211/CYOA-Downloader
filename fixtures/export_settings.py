"""Generate Rust settings parity cases; run from the repository root."""
import json
import sys
import tempfile
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "old"))
from cyoa_downloader_app.config import settings

DOCS = [
    {}, {"_meta": {"schema_version": 4}}, {"archive_strategy": "classic"},
    {"_meta": {"schema_version": 1}, "archive_strategy": "classic"},
    {"dns": "https://dns.example/query"}, {"dns": "1.1.1.1:53"},
    {"proxy": "http://localhost:8080"}, {"archive_max_pages": -5},
    {"archive_max_depth": 999}, {"ai_max_html_chars": 999999999},
    {"dns_port": "65536", "dns_timeout": "0"}, {"ai_enabled": " YES "},
    {"serve_enabled": 2}, {"theme_mode": "dark"}, {"language": "FR"},
    {"ai_temperature": "NaN"}, {"ai_temperature": 9},
    {"cyoa_mgr_enabled": "yes"}, {"cyoa_mgr_db_path": 7},
    {"_section_01_demo": "heading", "discord_enabled": True},
    {"unknown_extension": {"nested": [1, True, None]}},
    {"unicode": "???? ?? cafÃ©"}, {"nested": {"array": [1, 2, {"x": "y"}]}},
    {"settings": {"archive_strategy": "smart", "language": "id"}},
    {"ai_max_calls_per_download": 10**100},
]
import random  # noqa: E402

_rng = random.Random(20261223)
_KEYS = ["archive_strategy", "archive_max_pages", "archive_max_depth", "dns", "dns_protocol",
         "dns_port", "dns_timeout", "proxy", "proxy_mode", "http2_enabled", "theme_mode",
         "language", "ai_enabled", "ai_temperature", "ai_max_calls_per_download",
         "cyoa_mgr_enabled", "cyoa_mgr_db_path", "serve_enabled", "cheat_enabled",
         "image_cache_max_mb", "offline_viewer_json_enabled", "offline_viewer_preferred_id",
         "flaresolverr_timeout", "cloudflare_mode", "archive_strategy_extra", "_meta",
         "unknown_key", "_section_02_fuzz", "discord_enabled", "itch_enabled"]
_VALUES = ["classic", "smart", "auto", "browser", "AUTO", " AUTO ", 0, 1, -1, 5, 999999,
           -999, 1.5, 6.8, True, False, None, "", " ", "yes", "no", "ON", "off", "id", "FR",
           "Light", "dark", "SYSTEM", "NaN", "Infinity", "1_0", "1.5", [1], {"a": 1},
           {"nested": [True, None]}, "x" * 300, "../../etc", "C:\\x\\y", "é😀", 10 ** 30,
           "http://localhost:8080", "localhost,127.0.0.1", "udp", "tcp", "system"]
FUZZ_DOCS = []
for _ in range(60):
    doc = {}
    for _ in range(_rng.randint(1, 8)):
        doc[_rng.choice(_KEYS)] = _rng.choice(_VALUES)
    if _rng.random() < 0.15:
        doc = {"settings": doc}
    FUZZ_DOCS.append(doc)

# The first 30 cases keep their fixed order (named tests map to indices).
INPUTS = [json.dumps(x, ensure_ascii=False) for x in DOCS]
INPUTS += ["[]", "null", "{broken", "1", "\ufeff{" + '"theme_mode":"Light"}']
INPUTS += [json.dumps(x, ensure_ascii=False) for x in FUZZ_DOCS]

class MissingKeyring:
    def get_password(self, *_args):
        return None


def main():
    output = ROOT / "fixtures/settings/cases.json"
    output.parent.mkdir(parents=True, exist_ok=True)
    cases = []
    with tempfile.TemporaryDirectory() as td, patch.dict(sys.modules, {"keyring": MissingKeyring()}):
        settings._SETTINGS_FILE = str(Path(td) / "active.json")
        for index, text in enumerate(INPUTS):
            try:
                decoded = json.loads(text.lstrip("\ufeff"))
            except (ValueError, RecursionError):
                decoded = {}
            source = decoded.get("settings") if isinstance(decoded, dict) and isinstance(decoded.get("settings"), dict) else decoded
            if not isinstance(source, dict):
                source = {}
            normalized = settings._normalize_loaded_settings(source, migrate=False)
            formatted = settings._format_settings_json(normalized)
            target = Path(td) / f"case-{index}.json"
            target.write_text(text, encoding="utf-8-sig" if text.startswith("\ufeff") else "utf-8")
            settings._SETTINGS_FILE = str(target)
            loaded = settings._load_settings()
            cases.append({"input": text, "normalized": normalized, "formatted": formatted,
                          "loaded": loaded, "corrupt_created": Path(str(target) + ".corrupt").exists()})
    output.write_text(json.dumps(cases, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

if __name__ == "__main__":
    main()


