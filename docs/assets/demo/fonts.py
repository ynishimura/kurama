# /// script
# requires-python = ">=3.12"
# dependencies = ["fonttools[woff]==4.60.1"]
# ///
"""Cut the fonts of the site down to the characters it shows: site/fonts/*.woff2.

    uv run docs/assets/demo/fonts.py

JetBrains Mono draws the recorded screens, whose frames have gaps in a font
that lacks the box characters, and Shippori Mincho the headings. Both are under
the SIL Open Font License (site/fonts/OFL.txt). Run it again after a change of
a heading or of the screens; until then a new character is shown in a font of
the reader's own.
"""

import json
import re
import string
import urllib.request
from io import BytesIO
from pathlib import Path

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont

SITE = Path(__file__).resolve().parents[3] / "site"
GOOGLE = "https://raw.githubusercontent.com/google/fonts/main/ofl"


def cut(url: str, characters: set[str], name: str) -> None:
    with urllib.request.urlopen(f"{GOOGLE}/{url}") as answer:
        font = TTFont(BytesIO(answer.read()))
    options = Options()
    options.flavor = "woff2"
    options.layout_features = ["kern", "palt"]
    subsetter = Subsetter(options)
    subsetter.populate(text="".join(characters))
    subsetter.subset(font)
    font.flavor = "woff2"
    font.save(SITE / "fonts" / name)
    print(name, (SITE / "fonts" / name).stat().st_size, "bytes")


pages = "".join(page.read_text() for page in SITE.glob("*.html"))
headings = "".join(re.findall(r"<h[12][ >].*?</h[12]>|<dd.*?</dd>", pages, re.S))
screens = json.dumps(json.loads((SITE / "screens.json").read_text()), ensure_ascii=False)
printable = set(string.printable.strip()) | {" "}
cut("jetbrainsmono/JetBrainsMono%5Bwght%5D.ttf", printable | {c for c in screens if c < "　"}, "mono.woff2")
cut("shipporimincho/ShipporiMincho-SemiBold.ttf", printable | set(headings), "mincho.woff2")
