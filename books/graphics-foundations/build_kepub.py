#!/usr/bin/env python3
"""Build Kobo-optimized .kepub.epub for FerroSchem Graphics Foundations."""

from __future__ import annotations

import html
import os
import re
import subprocess
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent
CHAPTERS_DIR = ROOT / "chapters"
IMAGES_DIR = ROOT / "images"
RENDERED_DIR = IMAGES_DIR / "rendered"
OUTPUT_PATH = ROOT.parent / "ferroschem-graphics-foundations.kepub.epub"

RENDER_SCALE = 3.0

CHAPTER_MANIFEST = [
    ("preface", "00_preface.html", "Preface: How to Read This Book"),
    ("ch01", "01_pixels_vectors_pipeline.html", "1. How Computers Draw Pictures"),
    ("ch02", "02_coordinates_and_bounds.html", "2. Coordinate Spaces & Axis Conventions"),
    ("ch03", "03_camera_math.html", "3. 2D Camera Math (Derived From Scratch)"),
    ("ch04", "04_vectors_matrices_transforms.html", "4. Vectors, Matrices & Instance Transforms"),
    ("ch05", "05_arcs_curves_hittesting.html", "5. Curves, Arcs & Hit-Testing"),
    ("ch06", "06_schematic_graphics_palettes.html", "6. Schematic Capture Graphics, Palettes & Infinite Grids"),
    ("ch07", "07_rust_for_graphics.html", "7. Rust Patterns for Graphics & Rendering"),
    ("ch08", "08_offscreen_svg_and_tiny_skia.html", "8. Offscreen Rendering (SVG & tiny-skia)"),
    ("ch09", "09_egui_and_wgpu.html", "9. Immediate-Mode UI (egui) & GPU Rendering (wgpu)"),
    ("ch10", "10_cad_shell_architecture.html", "10. Infinite-Canvas CAD Shell Architecture"),
    ("appendix", "11_solutions_and_reference.html", "Appendix A: Worked Solutions & Formula Reference"),
]

STYLE_CSS = """/* Kobo Libra Colour optimized stylesheet (300 PPI text + Day/Dark/Sepia safe) */
body {
  font-family: Georgia, "Noto Serif", serif;
  line-height: 1.55;
  margin: 0;
  padding: 0 0.4em;
}

h1, h2, h3, h4 {
  font-family: "Helvetica Neue", Helvetica, Arial, sans-serif;
  line-height: 1.25;
  page-break-after: avoid;
  break-after: avoid;
}

h1 {
  font-size: 1.45em;
  border-bottom: 2px solid #0066CC;
  padding-bottom: 0.28em;
  margin-top: 0.4em;
  margin-bottom: 0.8em;
}

h2 {
  font-size: 1.18em;
  margin-top: 1.35em;
  margin-bottom: 0.45em;
  border-bottom: 1px solid #888888;
  padding-bottom: 0.14em;
}

h3 {
  font-size: 1.03em;
  margin-top: 1.05em;
  margin-bottom: 0.35em;
}

p {
  margin: 0.55em 0;
}

ul, ol {
  margin: 0.5em 0 0.7em 0;
  padding-left: 1.35em;
}

li {
  margin: 0.28em 0;
}

code {
  font-family: "Courier New", Courier, monospace;
  font-size: 0.88em;
  background: transparent;
  border: 1px solid #999999;
  padding: 0.04em 0.24em;
  border-radius: 3px;
}

pre.code {
  font-family: "Courier New", Courier, monospace;
  font-size: 0.78em;
  line-height: 1.42;
  background: transparent;
  border: 1px solid #888888;
  border-left: 4px solid #334155;
  border-radius: 6px;
  padding: 0.65em 0.75em;
  margin: 0.75em 0;
  white-space: pre-wrap;
  overflow-wrap: break-word;
}

/* Syntax highlight tokens (high contrast in both Day and Dark themes) */
.tok-kw { color: #6B21A8; font-weight: bold; }
.tok-ty { color: #0066CC; font-weight: bold; }
.tok-num { color: #B45309; }
.tok-str { color: #007A3D; }
.tok-cmt { color: #666666; font-style: italic; }
.tok-tag { color: #0066CC; font-weight: bold; }
.tok-attr { color: #6B21A8; font-weight: bold; }

figure {
  margin: 0.9em 0;
  padding: 0;
  text-align: center;
  page-break-inside: avoid;
  break-inside: avoid;
}

img.diagram {
  width: 100%;
  max-width: 100%;
  height: auto;
  display: block;
  margin: 0 auto;
  border-radius: 4px;
}

figcaption {
  font-family: "Helvetica Neue", Helvetica, Arial, sans-serif;
  font-size: 0.86em;
  margin-top: 0.35em;
  text-align: left;
  page-break-before: avoid;
  break-before: avoid;
}

.derivation, .example, .check, .callout {
  background: transparent;
  border: 1px solid #888888;
  border-radius: 6px;
  padding: 0.6em 0.85em;
  margin: 0.85em 0;
}

.derivation {
  border-left: 4px solid #0066CC;
}

.example {
  border-left: 4px solid #007A3D;
}

.check {
  border-left: 4px solid #C86400;
}

.callout.note {
  border-left: 4px solid #6B21A8;
}

.callout.tip {
  border-left: 4px solid #0D9488;
}

.box-title, .callout-title {
  font-family: "Helvetica Neue", Helvetica, Arial, sans-serif;
  font-weight: bold;
  font-size: 0.95em;
  margin-bottom: 0.35em;
  page-break-after: avoid;
  break-after: avoid;
}

.math-block {
  font-family: "Courier New", Courier, monospace;
  font-size: 0.86em;
  line-height: 1.45;
  background: transparent;
  border: 1px solid #888888;
  border-radius: 5px;
  padding: 0.45em 0.65em;
  margin: 0.45em 0;
  white-space: pre-wrap;
  overflow-wrap: break-word;
  page-break-inside: avoid;
  break-inside: avoid;
}

.cover-page {
  text-align: center;
  margin: 0;
  padding: 0;
}

.cover-img {
  width: 100%;
  max-height: 96vh;
  height: auto;
}

nav#toc ol {
  list-style-type: none;
  padding-left: 0;
}

nav#toc li {
  margin: 0.45em 0;
  border-bottom: 1px dotted #888888;
  padding-bottom: 0.25em;
}

nav#toc a {
  text-decoration: none;
  color: inherit;
  font-family: "Helvetica Neue", Helvetica, Arial, sans-serif;
}
"""


def ensure_cover_png(out_path: Path) -> None:
    """Render crisp cover.png via Swift CoreGraphics + CoreText."""
    swift_script = ROOT / "render_cover.swift"
    subprocess.run(
        ["swift", "-module-cache-path", "/tmp/swift_mod_cache", str(swift_script), str(out_path)],
        check=True,
    )


def render_diagrams_to_png(svg_files: list[Path], out_dir: Path, scale: float) -> list[Path]:
    """Batch-render all SVG diagrams into high-DPI lossless PNGs for crisp Kobo display."""
    out_dir.mkdir(parents=True, exist_ok=True)
    swift_script = ROOT / "render_svg.swift"
    cmd = [
        "swift",
        "-module-cache-path",
        "/tmp/swift_mod_cache",
        str(swift_script),
        f"{scale}",
    ]
    png_files: list[Path] = []
    for svg in sorted(svg_files):
        png_path = out_dir / f"{svg.stem}.png"
        cmd.extend([str(svg), str(png_path)])
        png_files.append(png_path)
    subprocess.run(cmd, check=True)
    return png_files


RUST_KEYWORDS = {
    "pub", "fn", "let", "mut", "struct", "enum", "trait", "impl", "for", "if", "else",
    "match", "return", "use", "const", "where", "in", "as", "continue", "break", "loop",
    "while", "mod", "self", "true", "false",
}
RUST_TYPES = {
    "Point", "BoundingBox", "Camera2d", "ViewportRect", "YAxisDirection", "Rotation",
    "HasBounds", "Scene2d", "DrawCmd", "LayerRole", "LayerPalette", "Affine2d", "Wire",
    "Arc", "Pin", "Instance", "Schematic", "Symbol", "Polygon", "Option", "Some", "None",
    "Result", "Ok", "Err", "Vec", "String", "Pixmap", "PathBuilder", "Paint", "Stroke",
    "LineCap", "Color", "Transform", "RenderError", "f64", "f32", "u8", "u16", "u32",
    "bool", "Self",
}


def highlight_xml_tag(tag: str) -> str:
    """Highlight an individual XML tag's name, attribute names, and quoted values."""
    m = re.match(r"^(</?)([A-Za-z0-9:_-]+)(.*?)(\s*/?>)$", tag, flags=re.DOTALL)
    if not m:
        return f'<span class="tok-tag">{html.escape(tag)}</span>'
    open_br, tag_name, rest, close_br = m.groups()
    out = [f'<span class="tok-tag">{html.escape(open_br + tag_name)}</span>']
    pos = 0
    for am in re.finditer(r'(\s+)([A-Za-z0-9:_-]+)(=)("[^"]*"|\'[^\']*\')', rest):
        out.append(html.escape(rest[pos : am.start()]))
        ws, attr, eq, val = am.groups()
        out.append(html.escape(ws))
        out.append(f'<span class="tok-attr">{html.escape(attr)}</span>')
        out.append(html.escape(eq))
        out.append(f'<span class="tok-str">{html.escape(val)}</span>')
        pos = am.end()
    out.append(html.escape(rest[pos:]))
    out.append(f'<span class="tok-tag">{html.escape(close_br)}</span>')
    return "".join(out)


def highlight_code(raw_text: str) -> str:
    """Produce safe HTML spans for Rust or XML code snippets."""
    stripped = raw_text.lstrip()
    if stripped.startswith("<"):
        out = []
        pos = 0
        for m in re.finditer(r"(<[^>]+>)", raw_text):
            out.append(html.escape(raw_text[pos : m.start()]))
            out.append(highlight_xml_tag(m.group(1)))
            pos = m.end()
        out.append(html.escape(raw_text[pos:]))
        return "".join(out)

    # Rust tokenizer
    pattern = re.compile(
        r"(//[^\n]*)"
        r'|("(?:\\.|[^"\\])*")'
        r"|(\b\d+(?:_\d+)*(?:\.\d+(?:_\d+)*)?\b)"
        r"|(\b[A-Za-z_][A-Za-z0-9_]*\b)"
    )
    out = []
    pos = 0
    for m in pattern.finditer(raw_text):
        out.append(html.escape(raw_text[pos : m.start()]))
        cmt, string, num, ident = m.groups()
        if cmt is not None:
            out.append(f'<span class="tok-cmt">{html.escape(cmt)}</span>')
        elif string is not None:
            out.append(f'<span class="tok-str">{html.escape(string)}</span>')
        elif num is not None:
            out.append(f'<span class="tok-num">{html.escape(num)}</span>')
        elif ident is not None:
            esc = html.escape(ident)
            if ident in RUST_KEYWORDS:
                out.append(f'<span class="tok-kw">{esc}</span>')
            elif ident in RUST_TYPES:
                out.append(f'<span class="tok-ty">{esc}</span>')
            else:
                out.append(esc)
        pos = m.end()
    out.append(html.escape(raw_text[pos:]))
    return "".join(out)


def preprocess_code_blocks(fragment: str) -> str:
    """Syntax-highlight <pre class=\"code\">...</pre> blocks."""
    def repl(match: re.Match[str]) -> str:
        inner = html.unescape(match.group(1))
        return f'<pre class="code">{highlight_code(inner)}</pre>'

    return re.sub(r'<pre class="code">(.*?)</pre>', repl, fragment, flags=re.DOTALL)


def add_kobo_spans(body_el: ET.Element) -> None:
    """Wrap readable prose sentences in Kobo koboSpan elements without breaking code/math."""
    p_counter = 0

    def wrap_text_nodes(el: ET.Element, para_id: int, seg_counter: list[int]) -> None:
        cls = el.attrib.get("class", "")
        if el.tag in {"pre", "code", "svg"} or "math-block" in cls:
            return

        if el.text and el.text.strip():
            text = el.text
            el.text = None
            parts = re.split(r"(?<=[.!?])\s+", text)
            idx = 0
            for part_idx, part in enumerate(parts):
                if not part:
                    continue
                seg_counter[0] += 1
                span = ET.Element(
                    "span",
                    {"class": "koboSpan", "id": f"kobo.{para_id}.{seg_counter[0]}"},
                )
                suffix = " " if part_idx < len(parts) - 1 else ""
                span.text = part + suffix
                el.insert(idx, span)
                idx += 1
            children = list(el)[idx:]
        else:
            children = list(el)

        for child in children:
            wrap_text_nodes(child, para_id, seg_counter)
            if child.tail and child.tail.strip():
                tail = child.tail
                child.tail = None
                seg_counter[0] += 1
                span = ET.Element(
                    "span",
                    {"class": "koboSpan", "id": f"kobo.{para_id}.{seg_counter[0]}"},
                )
                span.text = tail
                pos = list(el).index(child)
                el.insert(pos + 1, span)

    block_tags = {"h1", "h2", "h3", "h4", "p", "li", "figcaption"}
    for elem in body_el.iter():
        if elem.tag in block_tags:
            p_counter += 1
            wrap_text_nodes(elem, p_counter, [0])


def wrap_xhtml(title: str, inner_html: str, is_kobo_prose: bool = True) -> bytes:
    """Wrap HTML fragment into strict Kobo-ready XHTML5 bytes."""
    highlighted = preprocess_code_blocks(inner_html)
    wrapper_xml = f"<div id=\"book-inner\">{highlighted}</div>"
    inner_el = ET.fromstring(wrapper_xml)
    if is_kobo_prose:
        add_kobo_spans(inner_el)
    book_cols = ET.Element("div", {"id": "book-columns"})
    book_cols.append(inner_el)
    serialized_body = ET.tostring(book_cols, encoding="unicode", method="xml")

    doc = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        "<!DOCTYPE html>\n"
        '<html xmlns="http://www.w3.org/1999/xhtml" '
        'xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="en" lang="en">\n'
        "<head>\n"
        '  <meta charset="utf-8"/>\n'
        f"  <title>{html.escape(title)}</title>\n"
        '  <link rel="stylesheet" type="text/css" href="../style.css"/>\n'
        "</head>\n"
        "<body>\n"
        f"{serialized_body}\n"
        "</body>\n"
        "</html>\n"
    )
    ET.fromstring(doc)
    return doc.encode("utf-8")


def build_cover_xhtml() -> bytes:
    doc = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        "<!DOCTYPE html>\n"
        '<html xmlns="http://www.w3.org/1999/xhtml" '
        'xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="en" lang="en">\n'
        "<head>\n"
        '  <meta charset="utf-8"/>\n'
        "  <title>Cover</title>\n"
        '  <link rel="stylesheet" type="text/css" href="style.css"/>\n'
        "</head>\n"
        '<body class="cover-page">\n'
        '  <div class="cover-page">\n'
        '    <img class="cover-img" src="images/cover.png" alt="Foundations of 2D CAD, Schematic Graphics &amp; Rust UI Cover"/>\n'
        "  </div>\n"
        "</body>\n"
        "</html>\n"
    )
    ET.fromstring(doc)
    return doc.encode("utf-8")


def build_nav_xhtml() -> bytes:
    items = "\n".join(
        f'        <li><a href="chapters/{cid}.xhtml">{html.escape(title)}</a></li>'
        for cid, _, title in CHAPTER_MANIFEST
    )
    doc = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        "<!DOCTYPE html>\n"
        '<html xmlns="http://www.w3.org/1999/xhtml" '
        'xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="en" lang="en">\n'
        "<head>\n"
        '  <meta charset="utf-8"/>\n'
        "  <title>Table of Contents</title>\n"
        '  <link rel="stylesheet" type="text/css" href="style.css"/>\n'
        "</head>\n"
        "<body>\n"
        '  <div id="book-columns"><div id="book-inner">\n'
        '    <nav epub:type="toc" id="toc">\n'
        "      <h1>Table of Contents</h1>\n"
        "      <ol>\n"
        f"{items}\n"
        "      </ol>\n"
        "    </nav>\n"
        "  </div></div>\n"
        "</body>\n"
        "</html>\n"
    )
    ET.fromstring(doc)
    return doc.encode("utf-8")


def build_toc_ncx(book_id: str) -> bytes:
    nav_points = []
    for idx, (cid, _, title) in enumerate(CHAPTER_MANIFEST, start=1):
        nav_points.append(
            f'    <navPoint id="navPoint-{idx}" playOrder="{idx}">\n'
            f"      <navLabel><text>{html.escape(title)}</text></navLabel>\n"
            f'      <content src="chapters/{cid}.xhtml"/>\n'
            "    </navPoint>"
        )
    ncx = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">\n'
        "  <head>\n"
        f'    <meta name="dtb:uid" content="{book_id}"/>\n'
        '    <meta name="dtb:depth" content="1"/>\n'
        '    <meta name="dtb:totalPageCount" content="0"/>\n'
        '    <meta name="dtb:maxPageNumber" content="0"/>\n'
        "  </head>\n"
        "  <docTitle><text>Foundations of 2D CAD, Schematic Graphics &amp; Rust UI</text></docTitle>\n"
        "  <navMap>\n"
        + "\n".join(nav_points)
        + "\n  </navMap>\n</ncx>\n"
    )
    ET.fromstring(ncx)
    return ncx.encode("utf-8")


def build_content_opf(book_id: str, png_files: list[Path]) -> bytes:
    manifest_items = [
        '    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>',
        '    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>',
        '    <item id="css" href="style.css" media-type="text/css"/>',
        '    <item id="cover" href="cover.xhtml" media-type="application/xhtml+xml"/>',
        '    <item id="cover-image" href="images/cover.png" media-type="image/png" properties="cover-image"/>',
    ]
    for png in sorted(png_files):
        safe_id = "img-" + re.sub(r"[^a-zA-Z0-9_-]", "-", png.stem)
        manifest_items.append(
            f'    <item id="{safe_id}" href="images/{png.name}" media-type="image/png"/>'
        )
    spine_items = [
        '    <itemref idref="cover"/>',
        '    <itemref idref="nav"/>',
    ]
    for cid, _, _ in CHAPTER_MANIFEST:
        manifest_items.append(
            f'    <item id="{cid}" href="chapters/{cid}.xhtml" media-type="application/xhtml+xml"/>'
        )
        spine_items.append(f'    <itemref idref="{cid}"/>')

    opf = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="bookid">\n'
        '  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">\n'
        f'    <dc:identifier id="bookid">{book_id}</dc:identifier>\n'
        "    <dc:title>Foundations of 2D CAD, Schematic Graphics &amp; Rust UI</dc:title>\n"
        "    <dc:creator>FerroSchem Architecture &amp; Graphics Series</dc:creator>\n"
        "    <dc:language>en</dc:language>\n"
        "    <dc:description>First-principles guide to 2D graphics, camera and transform math, schematic rendering, offscreen SVG/tiny-skia rasterization, immediate-mode egui, wgpu, and infinite-canvas CAD shell architecture.</dc:description>\n"
        '    <meta property="dcterms:modified">2026-11-20T08:00:00Z</meta>\n'
        '    <meta name="cover" content="cover-image"/>\n'
        "  </metadata>\n"
        "  <manifest>\n"
        + "\n".join(manifest_items)
        + "\n  </manifest>\n"
        '  <spine toc="ncx">\n'
        + "\n".join(spine_items)
        + "\n  </spine>\n"
        "</package>\n"
    )
    ET.fromstring(opf)
    return opf.encode("utf-8")


def check_no_backticks_in_prose(root: ET.Element, chapter_name: str) -> None:
    """Fail build if raw Markdown backticks leaked outside pre/code elements."""
    def walk(el: ET.Element) -> None:
        tag = el.tag.split("}")[-1]
        if tag in {"pre", "code"}:
            return
        if el.text and "`" in el.text:
            raise AssertionError(f"Raw backtick leaked in {chapter_name}: {el.text!r}")
        for child in el:
            walk(child)
            if child.tail and "`" in child.tail:
                raise AssertionError(f"Raw backtick leaked in {chapter_name}: {child.tail!r}")

    walk(root)


def validate_archive(epub_path: Path) -> tuple[int, int]:
    """Validate XML well-formedness, PNG references, CSS rules, and prose hygiene."""
    total_words = 0
    fig_png_count = 0
    with zipfile.ZipFile(epub_path, "r") as zf:
        names = set(zf.namelist())
        assert zf.namelist()[0] == "mimetype", "mimetype must be first entry"
        info = zf.getinfo("mimetype")
        assert info.compress_type == zipfile.ZIP_STORED, "mimetype must be uncompressed"
        assert zf.read("mimetype") == b"application/epub+zip"

        css_text = zf.read("OEBPS/style.css").decode("utf-8")
        assert "inline-grid" not in css_text, "CSS must not use fragile inline-grid on Kobo"

        for name in sorted(names):
            if name.startswith("OEBPS/images/fig") and name.endswith(".png"):
                data = zf.read(name)
                assert len(data) > 0, f"Empty PNG image {name}"
                assert data[:8] == b"\x89PNG\r\n\x1a\n", f"Invalid PNG header in {name}"
                fig_png_count += 1
            if name.endswith((".xhtml", ".opf", ".ncx", ".xml")):
                data = zf.read(name).decode("utf-8")
                root = ET.fromstring(data)
                if name.startswith("OEBPS/chapters/") and name.endswith(".xhtml"):
                    check_no_backticks_in_prose(root, name)
                    text = "".join(root.itertext())
                    total_words += len(text.split())
                    for img in root.iter("{http://www.w3.org/1999/xhtml}img"):
                        src = img.attrib.get("src", "")
                        resolved = os.path.normpath(os.path.join(os.path.dirname(name), src))
                        assert resolved.endswith(".png"), f"Diagram must be PNG, got {resolved} in {name}"
                        assert resolved in names, f"Missing image target {resolved} from {name}"
                        assert len(zf.read(resolved)) > 0, f"Empty image target {resolved}"
    return total_words, fig_png_count


def main() -> None:
    book_id = "urn:uuid:f4e8c210-7b6a-4f19-9a3e-0192837465af"
    cover_png = IMAGES_DIR / "cover.png"
    ensure_cover_png(cover_png)

    svg_files = sorted(IMAGES_DIR.glob("fig*.svg"))
    png_files = render_diagrams_to_png(svg_files, RENDERED_DIR, RENDER_SCALE)

    container_xml = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">\n'
        "  <rootfiles>\n"
        '    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>\n'
        "  </rootfiles>\n"
        "</container>\n"
    ).encode("utf-8")

    with zipfile.ZipFile(OUTPUT_PATH, "w") as zf:
        # 1. mimetype MUST be first and uncompressed
        zf.writestr("mimetype", b"application/epub+zip", compress_type=zipfile.ZIP_STORED)
        # 2. container & metadata
        zf.writestr("META-INF/container.xml", container_xml, compress_type=zipfile.ZIP_DEFLATED)
        zf.writestr("OEBPS/style.css", STYLE_CSS.encode("utf-8"), compress_type=zipfile.ZIP_DEFLATED)
        zf.writestr("OEBPS/cover.xhtml", build_cover_xhtml(), compress_type=zipfile.ZIP_DEFLATED)
        zf.writestr("OEBPS/nav.xhtml", build_nav_xhtml(), compress_type=zipfile.ZIP_DEFLATED)
        zf.writestr("OEBPS/toc.ncx", build_toc_ncx(book_id), compress_type=zipfile.ZIP_DEFLATED)
        zf.writestr("OEBPS/content.opf", build_content_opf(book_id, png_files), compress_type=zipfile.ZIP_DEFLATED)

        # 3. cover png + all rendered PNG figures
        zf.write(cover_png, "OEBPS/images/cover.png", compress_type=zipfile.ZIP_DEFLATED)
        for png in png_files:
            zf.write(png, f"OEBPS/images/{png.name}", compress_type=zipfile.ZIP_DEFLATED)

        # 4. chapters
        for cid, filename, title in CHAPTER_MANIFEST:
            raw_html = (CHAPTERS_DIR / filename).read_text(encoding="utf-8")
            xhtml_bytes = wrap_xhtml(title, raw_html, is_kobo_prose=True)
            zf.writestr(f"OEBPS/chapters/{cid}.xhtml", xhtml_bytes, compress_type=zipfile.ZIP_DEFLATED)

    words, figs = validate_archive(OUTPUT_PATH)
    size_kb = OUTPUT_PATH.stat().st_size / 1024.0
    print(f"Built: {OUTPUT_PATH}")
    print(f"Size: {size_kb:.1f} KB | Chapters: {len(CHAPTER_MANIFEST)} | Words: {words} | PNG Figures: {figs}")


if __name__ == "__main__":
    main()
