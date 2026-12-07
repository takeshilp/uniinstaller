# usage: sheet.py <out.png> <cols> <img>...  -> a contact sheet of screenshots through headless Edge.
import pathlib, shutil, subprocess, sys, tempfile, time
from struct import unpack
from common import WORK, EDGE

out = pathlib.Path(sys.argv[1]).resolve()
cols = int(sys.argv[2])
imgs = [pathlib.Path(p).resolve() for p in sys.argv[3:]]
w = 1600
cw = (w - 8 * (cols + 1)) // cols
html = ('<body style="margin:0;background:#777;display:grid;grid-template-columns:repeat(%d,1fr);gap:8px;padding:8px">' % cols
        + ''.join(f'<div><div style="font:12px sans-serif;color:#fff">{p.stem}</div><img src="{p.as_uri()}" style="width:100%;display:block"></div>' for p in imgs)
        + '</body>')
WORK.mkdir(parents=True, exist_ok=True)
tmp = pathlib.Path(tempfile.mkdtemp(prefix='sheet-', dir=WORK))
(tmp / 's.html').write_text(html, encoding='utf-8')
size = lambda p: unpack('>II', open(p, 'rb').read(24)[16:24])  # PNG IHDR width, height
h = 8
for r in range(0, len(imgs), cols):
    h += max(size(p)[1] * cw / size(p)[0] for p in imgs[r:r + cols]) + 8 + 16
prof = tempfile.mkdtemp(prefix='edge-', dir=WORK)
subprocess.run([EDGE, '--headless=new', '--disable-gpu', '--no-first-run', f'--user-data-dir={prof}', f'--window-size={w},{int(h)}', '--force-device-scale-factor=1',
                '--allow-file-access-from-files', '--virtual-time-budget=4000', f'--screenshot={out}', (tmp / 's.html').as_uri()], capture_output=True, timeout=60)
for _ in range(100):
    if out.exists() and out.stat().st_size:
        break
    time.sleep(0.1)
shutil.rmtree(prof, ignore_errors=True)
shutil.rmtree(tmp, ignore_errors=True)
print(out, out.exists())
