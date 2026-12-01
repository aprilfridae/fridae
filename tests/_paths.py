"""Puts the repo's python/ (the tools) and packaging/ (the build's helpers) on the search path. Every test file that
imports a tool imports this first, so the tests run the same however they are started: `python -m unittest discover
tests` from the repo's top folder (each file loaded on its own) or `python -m unittest tests.test_x`."""
import os
import sys

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
for _dir in ("packaging", "python"):
    _p = os.path.join(REPO, _dir)
    if _p not in sys.path:
        sys.path.insert(0, _p)
