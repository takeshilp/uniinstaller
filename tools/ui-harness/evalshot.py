# usage: evalshot.py <shot>  -> renders one shot and prints the page's console messages (render errors, console.error).
import subprocess, sys, tempfile
from common import HERE, WORK, EDGE

shot = sys.argv[1]
subprocess.run([sys.executable, str(HERE / 'shoot.py'), 'eval', '200', '200', 'list'], capture_output=True, check=True)
prof = tempfile.mkdtemp(prefix='edge-', dir=WORK)
r = subprocess.run([EDGE, '--headless=new', '--disable-gpu', '--no-first-run', f'--user-data-dir={prof}', '--enable-logging=stderr', '--v=0',
                    '--virtual-time-budget=8000', '--dump-dom', (WORK / 'run-eval' / 'index.html').as_uri() + '?shot=' + shot + '&theme=dark'],
                   capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=60)
for line in ((r.stderr or '') + (r.stdout or '')).splitlines():
    if 'CONSOLE' in line and 'ProtocolLaunch' not in line:
        print(line[:400])
