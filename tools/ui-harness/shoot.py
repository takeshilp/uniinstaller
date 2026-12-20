# usage: shoot.py <out prefix> [width height] [shots...]
# Renders the real ui/ with mock data (mock.js) in headless Edge, one PNG per shot: <out prefix>-<shot>.png.
# The page is bundled into one classic script: modules did not finish before the headless screenshot.
# Env: THEME=dark|light|glass, DSF (device scale factor, default 1), ALPHA (glass transparency percent, 10..65), BACKDROP=1 (the core reports a Mica backdrop;
# the page paints a stand-in under the transparent root, STANDIN=<css colour>), EDGE_FLAGS (e.g. --force-high-contrast), VT (virtual time budget, ms).
import os, pathlib, re, shutil, subprocess, sys, tempfile, time, urllib.parse
from common import HERE, UI, WORK, EDGE

out = pathlib.Path(sys.argv[1])
out = out if out.is_absolute() else WORK / out
w, h = (sys.argv[2], sys.argv[3]) if len(sys.argv) > 3 else ('1280', '860')
shots = sys.argv[4:] or ['list', 'card', 'confirm', 'review', 'pick', 'history', 'result']
out.parent.mkdir(parents=True, exist_ok=True)
run = WORK / ('run-' + out.name)
shutil.rmtree(run, ignore_errors=True)
run.mkdir(parents=True)
for f in ['styles.css', 'index.html']:
    shutil.copy(UI / f, run / f)
read = lambda p: p.read_text(encoding='utf-8')
strings = re.sub(r'^export ', '', read(UI / 'strings.js'), flags=re.M)
review = re.sub(r'^export ', '', read(UI / 'review.js'), flags=re.M)
recovery = re.sub(r'^export ', '', read(UI / 'recovery.js'), flags=re.M)
app = re.sub(r'^import [^\n]*\n', '', read(UI / 'app.js'), flags=re.M)
(run / 'bundle.js').write_text('\n'.join([read(HERE / 'mock.js'), strings, ';(() => {', review, recovery, app, '})();', '']), encoding='utf-8')
tag = '<script type="module" src="app.js"></script>'
html = read(run / 'index.html')
assert tag in html, 'index.html no longer loads app.js as a module: update shoot.py'
(run / 'index.html').write_text(html.replace(tag, '<script src="bundle.js"></script>'), encoding='utf-8')
theme = ''.join(f'&{q}=' + urllib.parse.quote(os.environ[k]) for k, q in (('THEME', 'theme'), ('ALPHA', 'alpha'), ('BACKDROP', 'backdrop'), ('STANDIN', 'standin')) if os.environ.get(k))
for shot in shots:
    png = out.parent / f'{out.name}-{shot}.png'
    png.unlink(missing_ok=True)
    prof = tempfile.mkdtemp(prefix='edge-', dir=WORK)
    subprocess.run([EDGE, '--headless=new', '--disable-gpu', '--no-first-run', f'--user-data-dir={prof}', f'--window-size={w},{h}',
                    '--force-device-scale-factor=' + os.environ.get('DSF', '1'), *os.environ.get('EDGE_FLAGS', '').split(), '--virtual-time-budget=' + os.environ.get('VT', '8000'),
                    f'--screenshot={png}', (run / 'index.html').as_uri() + '?shot=' + shot + theme], capture_output=True, timeout=60)
    for _ in range(200):
        if png.exists() and png.stat().st_size:
            break
        time.sleep(0.1)
    time.sleep(0.5)
    print(shot, png.stat().st_size if png.exists() else 'missing')
    shutil.rmtree(prof, ignore_errors=True)
