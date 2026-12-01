"""The Python tests (see _paths.py for how they find the tools). Started as `python -m unittest tests.test_x`, this
folder goes on the search path so each file's `import _paths` works then too."""
import os
import sys

_HERE = os.path.dirname(os.path.abspath(__file__))
if _HERE not in sys.path:
    sys.path.insert(0, _HERE)
import _paths  # noqa: E402,F401
