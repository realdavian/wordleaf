//! Small Markdown files, used by the tests of more than one crate.

/// Small files, each with its own difficulty.
pub const SMALL: &[&str] = &[
    "One paragraph.",
    "# Head ##\n\nSet *text*\nunder\n----\n\n### `code` head\n",
    "- a\n- b\n\n  more of b\n\n  1. deep\n  2. deeper\n\n- [ ] open\n- [x] done\n",
    "> quote\n> - list\n>\n>       code\n> > deeper **bold\n> > over lines**\n",
    "| a `x\\|y` | b \\| c | |\n|:--|:-:|--:|\n| *d* | [e](f) | g |\nh\n",
    "[in](l 'title') [ref][g] [g][] [g] <http://a.example> <b@c.example> [](e) [![i](p)](q)\n\n[g]: u \"t\"\n",
    "![a picture *of* [a](b)](c.png \"A title\") and ![](d.png 'Only a title')\n",
    "To [the top](#the-top) and [again](#the-top-1).\n\n# The top\n\n# The *top*\n\n[x]: #the-top\nSee [x].\n",
    "Note[^a] and[^b].\n\n[^a]: First.\n[^b]: Second\n    goes on.\n\n    - in a list\n",
    "Press <kbd>Ctrl</kbd>+<kbd>C</kbd>, <span style=\"a\">then</span> <!-- not --> go.\n\n<div>\n  kept\n</div>\n\nAfter.\n",
    "Euler: $e^{i\\pi}+1=0$ costs $5, or US$5 to US$5 ($5).\n\n$$\nx\n$$\n\n```math\ny\n```\n",
    "---\ntitle: Kept\ntags: [a]\n---\n\n# Body\n\nText.\n\n---\n\nAfter the rule.\n",
    "\u{feff}Windows\r\nlines.\r\n\r\n> and  \r\n> breaks\\\r\n> here\r\n",
    "水位上涨了，\n请**立即**撤离。见[地图](m)\n和`代码`。\n\n日本語の*文章*です。\n",
    "مرحبا **بالعالم** [هنا](u).\n\n- שלום `קוד`\n\n😀 *party* 🎉.\n",
    "one  \ntwo\\\nthree *four  \nfive*\n",
    "\\# \\* \\[x](y) &amp; &lt;tag> 1\\. a\\\\b `\\*` snake_case 2*3*4 a_b_c.\n",
    "> [!NOTE]\n> Take note.\n\n> [!WARNING]\n> - of this\n",
    "See www.example.com/a_b_c, https://en.wikipedia.org/wiki/A_(b) or x.y@z.example!\n",
    "__under__ _score_ ~one~ ~~two~~ ***both*** **a *b* c** *d **e** f* **[g](h)** [**i**](j)\n",
    "Title\n=\n\nParagraph\n- then a list\n```\nand code\n```\nand text\n| not | a table |\n",
    "*  item\n\n\tcode in the item\n\nA line with trailing spaces.   \n",
    "1) First\n2) Second\n   continued lazily\nhere\n",
    "Text<br/>with <br> breaks<sup>1</sup> and H<sub>2</sub>O.\n",
];
