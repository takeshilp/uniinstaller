# Env: THEME (default dark), SIZE=<w>,<h> (window size of the page, default 1280,860), BACKDROP=1.
# usage: selftest.py <shot>...  (focussb, keyssb, reskeyssb) -> prints the PASS/FAIL lines the page writes into its <pre>.
# Bundle once in a private directory. Independent suites can use different themes without sharing a page.
import html, os, re, subprocess, sys, tempfile
from pathlib import Path
from common import HERE, REPO, WORK, EDGE, bundle

BUDGET = {'findersb': 30000, 'rpsb': 60000, 'steamsb': 40000, 'startupkeyssb': 60000, 'startupsigchecksb': 60000, 'browserkeyssb': 60000, 'quietuac': 60000, 'quietslowsb': 800000, 'mgrsb': 60000, 'iwsb': 60000, 'sharedsb': 60000, 'sharedreviewsb': 60000, 'sharedexportsb': 60000, 'orphanssb': 60000, 'mentionsself': 60000, 'mentionscancelself': 60000, 'mentionscsvself': 60000, 'mentrowsself': 60000, 'navsb': 40000, 'progsb': 40000, 'panelsb': 40000, 'finderpanelsb': 40000, 'looksb': 30000, 'provkeyssb': 60000, 'pkgprovkeyssb': 60000, 'unblocksb': 60000}  # virtual ms of the page; a long self-test needs more than the default
SIZES = {'panelsb': '1180,800', 'panelrailsb': '1000,700', 'navrailsb': '1000,700', 'panelnarrowsb': '780,600', 'smallkeyssb': '720,496'}  # a self-test that needs another window size than 1280x860 (the panel and rail breakpoints are media queries)


def dump(browser, shot, page):
    # A disposable profile per run. Never open (or clean up) a normal browser profile.
    if WORK.resolve() != REPO / 'target' / 'ui-harness':
        raise RuntimeError('The UI harness scratch directory is redirected')
    with tempfile.TemporaryDirectory(prefix='selftest-', dir=WORK, ignore_cleanup_errors=True) as prof:
        return subprocess.run([
            browser, '--headless=new', '--disable-gpu', '--no-first-run', f'--user-data-dir={prof}',
            f'--virtual-time-budget={BUDGET.get(shot, 12000)}', '--window-size=' + os.environ.get('SIZE', SIZES.get(shot, '1280,860')),
            *os.environ.get('EDGE_FLAGS', '').split(), '--dump-dom',
            page + '?shot=' + shot + '&theme=' + os.environ.get('THEME', 'dark') + ('&backdrop=1' if os.environ.get('BACKDROP') else ''),
        ], capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=90)


if WORK.resolve() != REPO / 'target' / 'ui-harness':
    raise RuntimeError('The UI harness scratch directory is redirected')
WORK.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory(prefix='page-', dir=WORK) as tmp:
    bundle(Path(tmp), (HERE / 'mock.js').read_text(encoding='utf-8'))
    page = (Path(tmp) / 'index.html').as_uri()
    browser = EDGE
    chrome = Path(r'C:\Program Files\Google\Chrome\Application\chrome.exe')
    failed = False
    for shot in sys.argv[1:]:
        print('==', shot)
        r = dump(browser, shot, page)
        # Some Edge builds exit successfully with no DOM (docs/bugs-ui.md). An actual
        # page, including a failed test or a script exception, must never be retried.
        if browser == EDGE and not r.returncode and not r.stdout.strip() and chrome.is_file():
            print('Edge returned no DOM. Using headless Chrome for self-tests.')
            browser = str(chrome)
            r = dump(browser, shot, page)
        m = re.search(r'<pre id="selftest"[^>]*>(.*?)</pre>', r.stdout, re.S) or re.search(r'<pre[^>]*>(.*?)</pre>', r.stdout, re.S)
        output = html.unescape(re.sub(r'<br>', '\n', m.group(1))) if m else 'NO SELFTEST OUTPUT'
        print(output)
        if r.returncode or not output.startswith('PASS ') or re.search(r'^FAIL\b', output, re.M):
            failed = True
    sys.exit(int(failed))
