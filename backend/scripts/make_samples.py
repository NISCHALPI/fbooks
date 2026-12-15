"""Write sample books for the browser tests: uv run python scripts/make_samples.py <dir>"""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from tests.samples import make_epub, make_scanned_pdf, make_text_pdf  # noqa: E402

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
(out / "analysis.pdf").write_bytes(make_text_pdf("e2e"))
(out / "scan.pdf").write_bytes(make_scanned_pdf("e2e"))
(out / "functional.epub").write_bytes(make_epub("e2e"))
print(f"samples in {out}")
