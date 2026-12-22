#!/usr/bin/env python
"""rbxkit MCP server (stdio transport): what agents connect to. The server itself is rbxtools.py: Python keeps a compiled
copy of a module it imports, but compiles the file it is started with again on every start."""
import os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import rbxtools

if __name__ == "__main__":
    rbxtools.main()
else:
    sys.modules[__name__] = rbxtools
