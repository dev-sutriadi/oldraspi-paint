#!/usr/bin/env python3
"""Icons of Ruztpi Paint and Ruztpi Screenshot: original artwork on a 32x32 grid,
in the colours of DESIGN.md in oldraspi-desktop. Needs cairosvg and Pillow."""
import io, os
import cairosvg
from PIL import Image

INK='#3a1020'; RED='#b8143c'; PINK='#ec5a80'; GREEN='#3f8f3a'; LEAF='#8ccb52'; CREAM='#fff3dc'; TAN='#e0c8a8'; SKY='#bfe3f2'

def box(x, y, w, h, fill, rx=2):
    return (f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{rx+1}" fill="{INK}"/>'
            f'<rect x="{x+2}" y="{y+2}" width="{w-4}" height="{h-4}" rx="{rx-1}" fill="{fill}"/>')
def dot(x, y, r, fill):
    return f'<circle cx="{x}" cy="{y}" r="{r}" fill="{fill}"/>'
def path(d, fill, stroke=INK, width=2):
    return f'<path d="{d}" fill="{fill}" stroke="{stroke}" stroke-width="{width}" stroke-linejoin="round" stroke-linecap="round"/>'

ICONS = {
    # A painter's palette with a brush.
    'paint': path('M15 4C7 4 1 9 1 16C1 24 8 30 16 29C20 28.5 20 25 18 23C17 21 18 19 21 19H25C28 19 30 17 29 14C28 8 23 4 15 4Z', CREAM)
        + dot(8, 12, 2.8, RED) + dot(15, 9.5, 2.8, GREEN) + dot(8, 20, 2.8, '#ffd24a') + dot(14, 24, 2.6, PINK)
        + path('M29 2L31 4L20 18L16 20L17 16Z', TAN, width=1.6) + path('M17 16L20 18L17.5 21.5L12.5 23L14.5 19Z', RED, width=1.6),
    # A camera in front of selection corners.
    'screenshot': ''.join(path(d, 'none', INK, 2.4) for d in ('M2 8V2H8', 'M24 2H30V8', 'M30 24V30H24', 'M8 30H2V24'))
        + box(10, 7, 12, 6, RED) + box(4, 10, 24, 17, RED) + f'<rect x="6" y="12" width="20" height="2" fill="{PINK}"/>'
        + dot(16, 19, 6.5, INK) + dot(16, 19, 4.6, SKY) + dot(14.5, 17.5, 1.6, '#ffffff') + dot(24, 15, 1.4, LEAF),
}

here = os.path.dirname(os.path.abspath(__file__))
for name, body in ICONS.items():
    svg = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="32" height="32">{body}</svg>\n'
    open(f'{here}/ruztpi-{name}.svg', 'w').write(svg)
    for n in (16, 32, 48):
        png = cairosvg.svg2png(bytestring=svg.encode(), output_width=n, output_height=n)
        open(f'{here}/ruztpi-{name}-{n}.png', 'wb').write(png)
        if n < 48:
            rgba = Image.open(io.BytesIO(png)).convert('RGBA').tobytes()
            argb = bytearray(rgba)
            argb[0::4], argb[2::4] = rgba[2::4], rgba[0::4]
            if name == 'paint':
                open(f'{here}/icon-{n}.argb', 'wb').write(argb)
            if n == 16:
                # The Start menu of rdesk reads this from <data dir>/rdesk/icons.
                open(f'{here}/ruztpi-{name}.argb', 'wb').write(argb)
