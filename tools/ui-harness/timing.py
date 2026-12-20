"""Build a local page for real-time filtering and history measurements. See docs/performance.md."""
from common import HERE, WORK, bundle


def main():
    run = WORK / 'timing'
    run.mkdir(parents=True, exist_ok=True)
    # No application startup, host calls, profile data or network requests.
    stub = """window.__TAURI__ = {
      core: { invoke: async () => null }, window: { getCurrentWindow: () => ({}) }, event: { listen: () => {} }
    };"""
    bundle(run, stub, experiment=(HERE / 'timing.js').read_text(encoding='utf-8'))
    url = (run / 'index.html').as_uri()
    print(url)
    print(url + '?reverse')


if __name__ == '__main__':
    main()
