# Env: THEME (default dark), SIZE=<w>,<h> (window size of the page, default 1280,860), BACKDROP=1.
# usage: selftest.py <shot>...  (focussb, keyssb, reskeyssb) -> prints the PASS/FAIL lines the page writes into its <pre>.
# Bundles the page first through shoot.py (one throwaway screenshot), then dumps the DOM.
import html, os, re, subprocess, sys, tempfile
from common import HERE, WORK, EDGE

subprocess.run([sys.executable, str(HERE / 'shoot.py'), 'st', '200', '200', 'list'], capture_output=True, check=True)
BUDGET = {'findersb': 30000, 'rpsb': 60000, 'steamsb': 40000, 'startupkeyssb': 60000, 'startupsigchecksb': 60000, 'browserkeyssb': 60000, 'quietuac': 60000, 'quietslowsb': 800000, 'mgrsb': 60000, 'iwsb': 60000, 'sharedsb': 60000, 'sharedreviewsb': 60000, 'sharedexportsb': 60000, 'orphanssb': 60000, 'mentionsself': 60000, 'navsb': 40000, 'progsb': 40000, 'panelsb': 40000, 'finderpanelsb': 40000, 'looksb': 30000, 'provkeyssb': 60000, 'pkgprovkeyssb': 60000, 'unblocksb': 60000}  # virtual ms of the page; a long self-test needs more than the default
SIZES = {'panelsb': '1180,800', 'panelrailsb': '1000,700', 'navrailsb': '1000,700', 'panelnarrowsb': '780,600'}  # a self-test that needs another window size than 1280x860 (the panel and rail breakpoints are media queries)
for shot in sys.argv[1:]:
    prof = tempfile.mkdtemp(prefix='edge-', dir=WORK)
    r = subprocess.run([EDGE, '--headless=new', '--disable-gpu', '--no-first-run', f'--user-data-dir={prof}', f'--virtual-time-budget={BUDGET.get(shot, 12000)}', '--window-size=' + os.environ.get('SIZE', SIZES.get(shot, '1280,860')), *os.environ.get('EDGE_FLAGS', '').split(), '--dump-dom',
                        (WORK / 'run-st' / 'index.html').as_uri() + '?shot=' + shot + '&theme=' + os.environ.get('THEME', 'dark') + ('&backdrop=1' if os.environ.get('BACKDROP') else '')],
                       capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=90)
    m = re.search(r'<pre[^>]*>(.*?)</pre>', r.stdout, re.S)
    print('==', shot)
    print(html.unescape(re.sub(r'<br>', '\n', m.group(1))) if m else 'NO SELFTEST OUTPUT')
