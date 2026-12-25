# /// script
# requires-python = ">=3.11"
# dependencies = ["fonttools==4.63.0"]
# ///
"""Makes the fonts that translated PDF files are set in.

    uv run engine/fonts/make_fonts.py                the program's fonts, to engine/fonts/files
    uv run engine/fonts/make_fonts.py --for-tests    a few letters of them, for the tests of file-formats

The originals are fetched from one state of https://github.com/google/fonts and checked. Each holds every weight;
a regular and a bold font are made of it, because a PDF can hold only a font of one weight.
"""

import hashlib
import sys
import urllib.parse
import urllib.request
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

STATE = "ba5b6e57f9ba58c967fbe54dafb5eaa12fcc77c9"

# The path of each below "ofl", with the number git has for its content.
ORIGINALS = {
    "notosans/NotoSans[wdth,wght].ttf": "75575046c015ff623a848096a15779867ba71453",
    "notosans/NotoSans-Italic[wdth,wght].ttf": "429692da4c3f2751f50bdfab7d0fdb3639717524",
    "notoserif/NotoSerif[wdth,wght].ttf": "7664d59c95d6c589f7b15017a218f7a42b93f86d",
    "notoserif/NotoSerif-Italic[wdth,wght].ttf": "0e60f3e9248b524e6c9a28d38fbfc147463b1f5a",
    "notosanssc/NotoSansSC[wght].ttf": "fb0637bafbcd804fe32152370a1225990745b4bc",
    "notosanstc/NotoSansTC[wght].ttf": "82943579ad39c281212df8f14ac999824694a6ab",
    "notosansjp/NotoSansJP[wght].ttf": "cdd8f083c1f5928ff3361f8cda4d3fc9462cbe89",
    "notosanskr/NotoSansKR[wght].ttf": "b386890ba945e1f39448a6b59f20c5d194f58808",
    "notoserifsc/NotoSerifSC[wght].ttf": "eab063faf229160a52d3760f5555150e4eb9e5bf",
    "notoseriftc/NotoSerifTC[wght].ttf": "f27659681d4141ddc96fe29cccf77e23a3d3b639",
    "notoserifjp/NotoSerifJP[wght].ttf": "bd98d809e02880e32f20f1f2a91ef97854f52f57",
    "notoserifkr/NotoSerifKR[wght].ttf": "cc85b383766708c9291f72baeeab05760774f492",
}
LICENCE = {"notosans/OFL.txt": "6843f31878c9945e1e71e1baa275546b4eefead8"}

HERE = Path(__file__).parent
FOR_TESTS = HERE.parent / "crates/file-formats/tests/fonts"
TEST_FONTS = {"NotoSans", "NotoSerif", "NotoSerif-Italic", "NotoSerifSC"}
TEST_LETTERS = (
    "".join(map(chr, range(0x20, 0x180)))
    # Those the stand-in translator uses.
    + "ẽṽɱƀƒẋẑ"
    + "‐–—‘’“”„•…⁠"
    + "，。、：；（）《》！？图像识别的深度残差学习我们提出了一个框架使网络更容易训练见第节表方法结果基线全文完整介绍与结论摘要章"
)


def original(path: str, number: str) -> Path:
    """The file, fetched unless it is there already."""
    file = HERE / "originals" / Path(path).name
    if not file.exists():
        file.parent.mkdir(exist_ok=True)
        url = f"https://raw.githubusercontent.com/google/fonts/{STATE}/ofl/{urllib.parse.quote(path)}"
        print("fetching", path)
        with urllib.request.urlopen(url) as answer:
            file.write_bytes(answer.read())
    content = file.read_bytes()
    if hashlib.sha1(b"blob %d\0" % len(content) + content).hexdigest() != number:
        raise SystemExit(f"{file} is not the file it should be; remove it and try again")
    return file


def font_of_one_weight(font: TTFont, family: str, weight: int, is_italic: bool) -> TTFont:
    axes = {"wght": weight}
    if any(axis.axisTag == "wdth" for axis in font["fvar"].axes):
        axes["wdth"] = 100
    font = instancer.instantiateVariableFont(font, axes)
    is_bold = weight == 700
    look = {(False, False): "Regular", (True, False): "Bold", (False, True): "Italic", (True, True): "BoldItalic"}
    look = look[(is_bold, is_italic)]
    font["OS/2"].usWeightClass = weight
    # Bit 0 says italic, bit 5 bold and bit 6 regular.
    kept = font["OS/2"].fsSelection & ~0b1100001
    font["OS/2"].fsSelection = kept | is_italic | is_bold << 5 | (look == "Regular") << 6
    font["head"].macStyle = is_bold | is_italic << 1
    font["name"].setName(look, 2, 3, 1, 0x409)
    font["name"].setName(f"{family}-{look}", 6, 3, 1, 0x409)
    return font


def with_few_letters(font: TTFont) -> None:
    options = subset.Options(hinting=False, name_IDs=["*"], layout_features=["kern", "liga", "chws", "mark"])
    tool = subset.Subsetter(options)
    tool.populate(text=TEST_LETTERS)
    tool.subset(font)


def make(path: str, number: str, weight: int, into: Path, is_for_tests: bool) -> str:
    name = Path(path).name.split("[")[0]
    font = TTFont(original(path, number))
    if is_for_tests:
        with_few_letters(font)
    family = name.removesuffix("-Italic")
    font = font_of_one_weight(font, family, weight, is_italic=name != family)
    file = into / f"{font['name'].getDebugName(6)}.ttf"
    font.save(file)
    return f"{file.name} {file.stat().st_size}"


def main() -> None:
    is_for_tests = "--for-tests" in sys.argv[1:]
    into = FOR_TESTS if is_for_tests else HERE / "files"
    into.mkdir(exist_ok=True)
    wanted = {
        path: number
        for path, number in ORIGINALS.items()
        if not is_for_tests or Path(path).name.split("[")[0] in TEST_FONTS
    }
    for path, number in wanted.items():
        original(path, number)
    with ProcessPoolExecutor(max_workers=3) as pool:
        jobs = [
            pool.submit(make, path, number, weight, into, is_for_tests)
            for path, number in wanted.items()
            for weight in (400, 700)
        ]
        for job in jobs:
            print(job.result())
    for path, number in LICENCE.items():
        (into / "OFL.txt").write_bytes(original(path, number).read_bytes())


if __name__ == "__main__":
    main()
