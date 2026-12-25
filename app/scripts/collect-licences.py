"""Writes the licences of everything the app comes with into one file, which Settings opens. `collect-helpers.sh` runs it.

    collect-licences.py <folder with the checkouts of the Swift packages> <the file>"""

import json
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
APP, ENGINE = ROOT / "app", ROOT / "engine"
# The Rust programs in the app: the folder of each workspace, and the package that is built from it.
PROGRAMS = ((APP / "src-tauri", "wordleaf"), (ENGINE, "paddleocr"))
NAMES = ("licen", "copying", "notice", "unlicense", "copyright", "ofl")
NOT_TEXTS = {".rs", ".js", ".ts", ".json", ".html", ".py", ".toml", ".spdx"}
LINE = "=" * 100


def texts_in(folder: Path) -> list[str]:
    """The licences that lie in the folder of a package, or in one of that name in it."""
    found = []
    for file in sorted(folder.iterdir()):
        if not file.name.lower().startswith(NAMES):
            continue
        files = sorted(file.iterdir()) if file.is_dir() else [file]
        found += [f for f in files if f.is_file() and f.suffix.lower() not in NOT_TEXTS]
    return [file.read_text(encoding="utf-8", errors="replace").strip() for file in found]


def rust_packages(workspace: Path, program: str) -> list[tuple[str, str, Path]]:
    """What is built into a program on the Mac, without what only its build or its tests need."""
    command = ["cargo", "metadata", "--format-version=1", "--locked"]
    command += ["--filter-platform=aarch64-apple-darwin"]
    answer = json.loads(subprocess.check_output(command, cwd=workspace))
    packages = {package["id"]: package for package in answer["packages"]}
    nodes = {node["id"]: node for node in answer["resolve"]["nodes"]}
    waiting = [id for id, package in packages.items() if package["name"] == program]
    seen = set(waiting)
    while waiting:
        for needed in nodes[waiting.pop()]["deps"]:
            is_built_in = any(kind["kind"] is None for kind in needed["dep_kinds"])
            if is_built_in and needed["pkg"] not in seen:
                seen.add(needed["pkg"])
                waiting.append(needed["pkg"])
    return [
        (
            f"{package['name']} {package['version']} ({package['repository'] or 'crates.io'})",
            package["license"] or "see its licence",
            Path(package["manifest_path"]).parent,
        )
        for id, package in packages.items()
        if id in seen and package["source"]
    ]


def window_packages() -> list[tuple[str, str, Path]]:
    lock = json.loads((APP / "package-lock.json").read_text())
    found = []
    for place, package in lock["packages"].items():
        folder = APP / place
        if place and not package.get("dev") and folder.is_dir():
            name = place.rpartition("node_modules/")[2]
            address = f"https://www.npmjs.com/package/{name}"
            licence = package.get("license", "see its licence")
            found.append((f"{name} {package['version']} ({address})", licence, folder))
    return found


def swift_packages(checkouts: Path) -> list[tuple[str, str, Path]]:
    inside = checkouts / "mlx-swift" / "Source" / "Cmlx"
    folders = [checkouts / name for name in ("mlx-swift", "swift-argument-parser", "swift-numerics")]
    folders += [inside / name for name in ("mlx", "mlx-c", "fmt", "json", "metal-cpp")]
    return [(folder.name, "see its licence", folder) for folder in folders]


def main(checkouts: Path, target: Path) -> None:
    packages = [package for program in PROGRAMS for package in rust_packages(*program)]
    packages += window_packages() + swift_packages(checkouts)
    packages += [
        ("Noto fonts (https://github.com/google/fonts)", "OFL-1.1", ENGINE / "fonts" / "files"),
        (
            "PP-OCRv6, PP-OCRv5 and PP-DocLayoutV4 (https://github.com/PaddlePaddle/PaddleOCR)",
            "Apache-2.0",
            ENGINE / "text-models" / "files",
        ),
        ("mlx-lm (https://github.com/ml-explore/mlx-lm)", "MIT", ROOT / "mac-programs"),
    ]
    owners: dict[str, set[str]] = defaultdict(set)
    without: set[str] = set()
    for name, licence, folder in packages:
        texts = texts_in(folder)
        for text in texts:
            owners[text].add(f"{name}, {licence}")
        if not texts:
            without.add(f"{name}, {licence}")

    parts = ["Wordleaf\n\n" + (ROOT / "LICENSE").read_text(encoding="utf-8").strip()]
    parts.append("Wordleaf is made with the work of others. Their licences follow.")
    if without:
        parts.append(
            "These say which licence they are under and do not come with its text:\n\n"
            + "\n".join(sorted(without))
        )
    for text, names in sorted(owners.items(), key=lambda entry: sorted(entry[1])[0].lower()):
        parts.append("\n".join(sorted(names)) + "\n\n" + text)
    target.write_text(f"\n\n{LINE}\n\n".join(parts) + "\n", encoding="utf-8")
    print(f"{len(packages)} packages, {len(owners)} texts, {len(without)} without one: {target}")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
