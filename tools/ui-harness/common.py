# Shared paths of the UI harness (dev only, never shipped): the repo's ui/, the scratch folder under target/ and headless Edge.
import pathlib

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parent.parent
UI = REPO / 'ui'
WORK = REPO / 'target' / 'ui-harness'
EDGE = r'C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe'
