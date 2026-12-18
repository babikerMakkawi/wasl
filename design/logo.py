"""Draws the logo: a rocket's flame, made of dots, that is also the arrow of a
download. `python design/logo.py` writes logo.svg (large) and logo-small.svg (up
to 48 pixels) beside this file, and all icon files with the help of Chrome.
"""
import base64, json, math, os, re, struct, subprocess, sys, tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
GREEN = "#39FF88"
CHROME = os.environ.get("CHROME", "C:/Program Files/Google/Chrome/Application/chrome.exe")

def tile(body):
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256">'
        '<rect width="256" height="256" rx="58" fill="#070B09"/>'
        f'<rect x="3" y="3" width="250" height="250" rx="55" fill="none" stroke="{GREEN}" stroke-opacity=".25" stroke-width="6"/>'
        f"{body}</svg>\n"
    )

def shape(points, soft):
    path = "M" + "L".join(f"{x} {y}" for x, y in points) + "Z"
    return f'<path d="{path}" fill="{GREEN}" stroke="{GREEN}" stroke-width="{soft}" stroke-linejoin="round"/>'

def small():
    nozzle = shape([(104, 34), (152, 34), (170, 68), (86, 68)], 12)
    return tile(nozzle + shape([(94, 104), (162, 104), (188, 130), (128, 222), (68, 130)], 16))

def large():
    out = shape([(108, 32), (148, 32), (166, 68), (90, 68)], 8)
    step, rows = 15.2, 11
    for j in range(rows):
        t = j / (rows - 1)
        y = 92 + j * step * 0.89
        wide = 38 + 100 * t if t <= 0.25 else 66 * ((1 - t) / 0.75) ** 0.85
        for i in range(-6, 7):
            x = 128 + (i + (0.5 if j % 2 else 0)) * step
            if abs(x - 128) > wide + 1:
                continue
            # The hottest part, right under the nozzle, is nearly clear.
            hot = math.hypot((x - 128) / 24, (y - 98) / 32) <= 1
            r, o = (3.3, 0.35) if hot else (6.9 - 1.3 * t, 1 - 0.28 * abs(x - 128) / 66)
            out += f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{r:.1f}" fill="{GREEN}" opacity="{o:.2f}"/>'
    return tile(out)

def pictures(wanted):
    """PNG files and plain pixels of drawings: [(svg, size)] -> [(png, rgba)]"""
    page = """<pre id=o></pre><script>(async () => { const out = [];
    for (const [svg, n] of WANTED) { const i = new Image(); i.src = "data:image/svg+xml;base64," + btoa(svg); await i.decode();
      const c = document.createElement("canvas"); c.width = c.height = n; const g = c.getContext("2d"); g.imageSmoothingQuality = "high"; g.drawImage(i, 0, 0, n, n);
      let s = ""; for (const b of g.getImageData(0, 0, n, n).data) s += String.fromCharCode(b); out.push([c.toDataURL().split(",")[1], btoa(s)]); }
    o.textContent = "@@" + JSON.stringify(out) + "@@"; })()</script>""".replace("WANTED", json.dumps(wanted).replace("</", "<\\/"))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
        file = Path(d, "page.html")
        file.write_text(page, encoding="utf-8")
        args = ["--headless=new", f"--user-data-dir={d}/p", "--virtual-time-budget=5000", "--dump-dom", file.as_uri()]
        dom = subprocess.run([CHROME, *args], capture_output=True, text=True, encoding="utf-8").stdout
    found = re.search(r"@@(\[.*?\])@@</pre>", dom, re.S)
    if not found:
        sys.exit("Chrome gave no pictures")
    return [tuple(base64.b64decode(x) for x in one) for one in json.loads(found[1])]

def icon(pngs):
    """An .ico with one picture for each size."""
    at, head, data = 6 + 16 * len(pngs), b"", b""
    for size, png in pngs:
        head += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(png), at + len(data))
        data += png
    return struct.pack("<HHH", 0, 1, len(pngs)) + head + data

if __name__ == "__main__":
    big, little = large(), small()
    (HERE / "logo.svg").write_text(big, encoding="utf-8")
    (HERE / "logo-small.svg").write_text(little, encoding="utf-8")
    sizes = [16, 24, 32, 48, 64, 128, 256]
    all_ = pictures([(little if n <= 48 else big, n) for n in sizes] + [(little, 64)])
    assets = ROOT / "gui/assets"
    (assets / "app.ico").write_bytes(icon([(n, p) for n, (p, _) in zip(sizes, all_)]))
    (assets / "logo.png").write_bytes(all_[6][0])
    (assets / "logo64.rgba").write_bytes(all_[7][1])
    (ROOT / "extension/icon.png").write_bytes(all_[6][0])
    print("drawn:", ", ".join(f"{n}" for n in sizes))
