# usage: contrast.py  -> WCAG contrast ratios of the palette in ui/styles.css (dark `:root`, light `html[data-theme=light]`).
# Text needs 4.5, control borders and UI 3; `--stroke` is decorative. The results are recorded in docs/ui.md "UI style".
import re
from common import UI

css = (UI / 'styles.css').read_text(encoding='utf-8')


def block(sel):
    m = re.search(re.escape(sel) + r'\s*\{(.*?)\n\}', css, re.S)
    return dict(re.findall(r'--([\w-]+):\s*(#[0-9A-Fa-f]{6,8})\b', m.group(1)))


dark = block(':root')
light = {**dark, **block('html[data-theme=light]')}


def rgba(h):
    h = h.lstrip('#')
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4)) + ((int(h[6:8], 16) / 255) if len(h) == 8 else 1,)


def over(fg, bg):
    return tuple(round(fg[3] * c + (1 - fg[3]) * d) for c, d in zip(fg[:3], bg[:3]))


def lum(c):
    f = lambda v: (v / 255 / 12.92) if v / 255 <= 0.03928 else (((v / 255) + 0.055) / 1.055) ** 2.4
    return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])


def ratio(a, b):
    x, y = sorted([lum(a), lum(b)], reverse=True)
    return (x + 0.05) / (y + 0.05)


fails = 0
for name, t in (('dark', dark), ('light', light)):
    c = lambda k: rgba(t[k])[:3]
    tint = lambda k, on: over(rgba(t[k]), rgba(t[on]))
    rows = [('text/bg', 'text', 'bg-base', 4.5), ('text/surface', 'text', 'surface', 4.5), ('muted/surface', 'muted', 'surface', 4.5),
            ('muted/bg', 'muted', 'bg-base', 4.5), ('muted/surface2', 'muted', 'surface2', 4.5), ('faint/surface', 'faint', 'surface', 4.5),
            ('faint/surface2', 'faint', 'surface2', 4.5), ('faint/bg', 'faint', 'bg-base', 4.5), ('on-accent/accent', 'on-accent', 'accent', 4.5),
            ('accent/bg (button edge)', 'accent', 'bg-base', 3), ('accent/surface', 'accent', 'surface', 3),
            ('stroke-strong/surface', 'stroke-strong', 'surface', 3), ('stroke-strong/bg', 'stroke-strong', 'bg-base', 3),
            ('stroke-strong/surface2', 'stroke-strong', 'surface2', 3)]
    rows = [(n, c(a), c(b), m) for n, a, b, m in rows]
    for k in ('success', 'info', 'warn', 'danger'):
        rows += [(k + ' on surface', c(k), c('surface'), 4.5), (k + ' on its tint over surface', c(k), tint(k + '-soft', 'surface'), 4.5),
                 (k + ' on its tint over bg', c(k), tint(k + '-soft', 'bg-base'), 4.5)]
    print('==', name)
    for n, a, b, m in rows:
        r = ratio(a, b)
        fails += r < m
        print(f'{n:34s} {r:5.2f}  need {m}  {"ok" if r >= m else "FAIL"}')
raise SystemExit(1 if fails else 0)
