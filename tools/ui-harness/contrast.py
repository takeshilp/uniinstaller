# usage: contrast.py  -> WCAG contrast ratios of the three themes in ui/styles.css (Светлая `:root`, Тёмная `html[data-theme=dark]`, Прозрачная
# `html[data-theme=glass]`). Text needs 4.5, control borders and UI 3; `--stroke` is decorative. The results are recorded in docs/ui.md "UI style".
# Прозрачная is composited the way the page paints it: window colour (cream, or the Mica floor), the three glows at their strongest, the ivory workspace layer at the
# lowest opacity the slider allows (the most see-through, so the darkest result under dark text), then the panel, input or selected-row layer. The sidebar sits on the glows
# without the ivory layer. The worst case of each pair is the one printed.
# shortcut: the Mica floor #CBCBCB is a measured stand-in for Windows' own backdrop (it follows the wallpaper, so a darker wallpaper is not covered), measure again on a real dark wallpaper
import itertools
import re
from common import UI

css = (UI / 'styles.css').read_text(encoding='utf-8')


def block(sel):
    m = re.search(re.escape(sel) + r'\s*\{(.*?)\n\}', css, re.S)
    return dict(re.findall(r'--([\w-]+):\s*(#[0-9A-Fa-f]{6,8})\b', m.group(1)))


light = block(':root')
dark = {**light, **block('html[data-theme=dark]')}
glass = {**light, **block('html[data-theme=glass]')}
MICA_FLOOR = '#CBCBCB'
A_MIN, A_MAX = 0.35, 0.90  # --glass-a at 65 % and at 10 % transparency


def rgba(h):
    h = h.lstrip('#')
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4)) + ((int(h[6:8], 16) / 255) if len(h) == 8 else 1,)


def over(fg, bg):
    return tuple(fg[3] * c + (1 - fg[3]) * d for c, d in zip(fg[:3], bg[:3])) + (1,)


def lum(c):
    f = lambda v: (v / 255 / 12.92) if v / 255 <= 0.03928 else (((v / 255) + 0.055) / 1.055) ** 2.4
    return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])


def ratio(a, b):
    x, y = sorted([lum(a), lum(b)], reverse=True)
    return (x + 0.05) / (y + 0.05)


fails = 0


def report(title, rows):
    """rows: (name, [(fg, bg), ...] cases, minimum): the lowest ratio over the cases is checked."""
    global fails
    print('==', title)
    for n, cases, m in rows:
        r = min(ratio(a, b) for a, b in cases)
        fails += r < m
        print(f'{n:44s} {r:5.2f}  need {m}  {"ok" if r >= m else "FAIL"}')


def solid(name, t):
    c = lambda k: rgba(t[k])
    tint = lambda k, on: over(rgba(t[k]), rgba(t[on]))
    surfaces = ['bg-base', 'side', 'panel', 'input', 'surface', 'surface2', 'sel']
    rows = []
    for fg in ('text', 'muted'):
        for bg in surfaces:
            rows.append((f'{fg}/{bg}', [(c(fg), c(bg))], 4.5))
    for bg in ('bg-base', 'side', 'sel', 'surface2'):
        rows.append((f'link/{bg}', [(c('link'), c(bg))], 4.5))
    rows += [('on-primary/primary', [(c('on-primary'), c('primary'))], 4.5), ('on-primary/primary-hi', [(c('on-primary'), c('primary-hi'))], 4.5),
             ('primary/bg-base (button edge)', [(c('primary'), c('bg-base'))], 1.0), ('edge/surface2 (secondary button)', [(c('edge'), c('surface2'))], 1.3),
             ('stroke-strong/input (field, checkbox)', [(c('stroke-strong'), c('input'))], 3), ('stroke-strong/bg-base', [(c('stroke-strong'), c('bg-base'))], 3),
             ('stroke-strong/surface2', [(c('stroke-strong'), c('surface2'))], 3), ('focus ring/bg-base', [(c('text'), c('bg-base'))], 3)]
    for k in ('success', 'info', 'warn', 'danger'):
        rows += [(f'{k} on surface', [(c(k), c('surface'))], 4.5), (f'{k} on its tint over surface', [(c(k), tint(k + '-soft', 'surface'))], 4.5),
                 (f'{k} on its tint over bg-base', [(c(k), tint(k + '-soft', 'bg-base'))], 4.5)]
    report(name, rows)


def glass_report(base_hex, label):
    t = glass
    c = lambda k: rgba(t[k])
    glows = [c('glow-peach'), c('glow-apricot'), c('glow-rose')]
    base = rgba(base_hex)
    # the page under the layer: no glow, each glow alone, all three (the strongest overlap)
    under = [base] + [over(g, base) for g in glows]
    allg = base
    for g in glows:
        allg = over(g, allg)
    under.append(allg)
    ivory = rgba(t['ws'])
    ws = [over((*ivory[:3], a), u) for u in under for a in (A_MIN, A_MAX)]
    layers = {'workspace': ws, 'panel': [over(c('panel'), w) for w in ws], 'input': [over(c('input'), w) for w in ws], 'selected row': [over(c('sel'), w) for w in ws],
              'sidebar': [over(c('side'), u) for u in under], 'raised (opaque)': [c('surface2')]}
    rows = []
    for fg in ('text', 'muted'):
        for n, bgs in layers.items():
            rows.append((f'{fg}/{n}', [(c(fg), b) for b in bgs], 4.5))
    for n in ('workspace', 'sidebar', 'selected row', 'raised (opaque)'):
        rows.append((f'link/{n}', [(c('link'), b) for b in layers[n]], 4.5))
    rows += [('on-primary/primary', [(c('on-primary'), c('primary'))], 4.5),
             ('stroke-strong/input', [(c('stroke-strong'), b) for b in layers['input']], 3),
             ('stroke-strong/workspace', [(c('stroke-strong'), b) for b in layers['workspace']], 3),
             ('focus ring/workspace', [(c('text'), b) for b in layers['workspace']], 3)]
    soft = lambda k, bgs: [over(rgba(t[k + '-soft']), b) for b in bgs]
    for k in ('success', 'info', 'warn', 'danger'):
        rows += [(f'{k} on its tint over panel', [(c(k), s) for s in soft(k, layers['panel'])], 4.5), (f'{k} on its tint over workspace', [(c(k), s) for s in soft(k, layers['workspace'])], 4.5)]
    report(label, rows)


solid('Светлая', light)
solid('Тёмная', dark)
glass_report(glass['glass-base'], 'Прозрачная over the cream window colour (no backdrop)')
glass_report(MICA_FLOOR, 'Прозрачная over the Mica floor ' + MICA_FLOOR)
raise SystemExit(1 if fails else 0)
