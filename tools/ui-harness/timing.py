"""Build a local page for real-time list/history or --batch measurements. See docs/performance.md."""
import argparse
from common import HERE, WORK, bundle


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--batch', action='store_true')
    batch = parser.parse_args().batch
    run = WORK / ('batch-timing' if batch else 'timing')
    run.mkdir(parents=True, exist_ok=True)
    # No application startup, host calls, profile data or network requests.
    stub = """window.timingEvents = {}; window.__TAURI__ = {
      core: { invoke: async () => null }, window: { getCurrentWindow: () => ({}) },
      event: { listen: (name, fn) => { window.timingEvents[name] = fn; } }
    };"""
    experiment = 'batch-timing.js' if batch else 'timing.js'
    bundle(run, stub, experiment=(HERE / experiment).read_text(encoding='utf-8'))
    url = (run / 'index.html').as_uri()
    print(url)
    print(url + '?reverse')


if __name__ == '__main__':
    main()
