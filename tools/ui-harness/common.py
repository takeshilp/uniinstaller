# Shared paths of the UI harness (dev only, never shipped): the repo's ui/, the scratch folder under target/ and headless Edge.
import pathlib
import re
import shutil

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parent.parent
UI = REPO / 'ui'
WORK = REPO / 'target' / 'ui-harness'
EDGE = r'C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe'


def bundle(run, stub, *, ui=UI, experiment=None):
    """Write an offline fixture with mock Tauri IPC and the actual UI modules."""
    def read(path):
        return path.read_text(encoding='utf-8')

    app = read(ui / 'app.js')
    modules = re.findall(r"^import .* from '\./([a-z0-9-]+\.js)';$", app, flags=re.M)
    assert modules and len(modules) == len(re.findall(r'^import ', app, flags=re.M)), 'update the harness for the new import'
    sources = [re.sub(r'^export ', '', read(ui / module), flags=re.M) for module in modules]
    app = re.sub(r'^import [^\n]*\n', '', app, flags=re.M)
    if experiment:
        app, sep, _ = app.partition('(async function init() {')
        assert sep, 'update the harness for the new startup function'
    code = '\n'.join([';(() => {', *sources, app, experiment or '', '})();', ''])
    tag = '<script type="module" src="app.js"></script>'
    html = read(ui / 'index.html')
    assert tag in html and '<head>' in html, 'update the harness for the new entry point'
    # Seed localStorage before the real pre-paint theme script reads it.
    (run / 'stub.js').write_text(stub, encoding='utf-8')
    html = html.replace('<head>', '<head><script src="stub.js"></script>')
    if '<script src="theme.js">' in html:
        shutil.copyfile(ui / 'theme.js', run / 'theme.js')
    shutil.copyfile(ui / 'styles.css', run / 'styles.css')
    (run / 'bundle.js').write_text(code, encoding='utf-8')
    (run / 'index.html').write_text(html.replace(tag, '<script src="bundle.js"></script>'), encoding='utf-8')
