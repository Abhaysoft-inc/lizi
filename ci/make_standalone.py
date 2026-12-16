"""Packages Lizi for a GitHub release.

Outputs (in the --out folder):
  Lizi.exe              the app on its own
  Lizi-standalone.exe   the app with whisper-server + speech model appended as a zip.
                        On first run Lizi finds that zip at the end of its own file and
                        extracts it to %LOCALAPPDATA%\\Lizi\\whisper (see stt.rs).
  SHA256SUMS.txt        checksums for both

Python's zipfile, opened in append mode on a file that isn't a zip, writes a zip
after the existing bytes with offsets counted from the start of the file, so any zip
reader (including the `zip` crate Lizi uses) can open the exe as an archive.
"""

import argparse
import hashlib
import shutil
import sys
import zipfile
from pathlib import Path


def whisper_files(whisper_zip: Path) -> list[tuple[str, bytes]]:
    """whisper-server.exe and the DLLs next to it, from a whisper.cpp release zip."""
    with zipfile.ZipFile(whisper_zip) as z:
        names = z.namelist()
        server = next((n for n in names if n.lower().endswith("whisper-server.exe")), None)
        if server is None:
            sys.exit(f"{whisper_zip} has no whisper-server.exe")
        folder = server.rsplit("/", 1)[0] + "/" if "/" in server else ""
        keep = [
            n for n in names
            if n.startswith(folder) and "/" not in n[len(folder):]
            and (n.lower().endswith(".dll") or n == server)
        ]
        return [(n[len(folder):], z.read(n)) for n in keep]


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True, type=Path, help="target/release/lizi.exe")
    ap.add_argument("--whisper-zip", required=True, type=Path, help="whisper.cpp whisper-bin-x64.zip")
    ap.add_argument("--model", required=True, type=Path, help="ggml-*.bin speech model")
    ap.add_argument("--out", required=True, type=Path)
    a = ap.parse_args()

    a.out.mkdir(parents=True, exist_ok=True)
    plain = a.out / "Lizi.exe"
    standalone = a.out / "Lizi-standalone.exe"
    shutil.copyfile(a.exe, plain)
    shutil.copyfile(a.exe, standalone)

    files = whisper_files(a.whisper_zip)
    with zipfile.ZipFile(standalone, "a") as z:
        for name, data in files:
            z.writestr(name, data, compress_type=zipfile.ZIP_DEFLATED)
        # The model barely compresses; storing it keeps first-run extraction fast.
        z.write(a.model, a.model.name, compress_type=zipfile.ZIP_STORED)

    # Check the result opens as an archive and has what Lizi looks for.
    with zipfile.ZipFile(standalone) as z:
        names = z.namelist()
        assert "whisper-server.exe" in names, names
        assert a.model.name in names, names
        bad = z.testzip()
        assert bad is None, f"corrupt entry: {bad}"

    sums = a.out / "SHA256SUMS.txt"
    sums.write_text("".join(f"{sha256(p)}  {p.name}\n" for p in (plain, standalone)))
    for p in (plain, standalone):
        print(f"{p.name}: {p.stat().st_size / 1e6:.1f} MB")
    print(f"bundled: {', '.join(n for n, _ in files)}, {a.model.name}")


if __name__ == "__main__":
    main()
