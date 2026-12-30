"""The app no longer offers or launches an embedding service, even on an old install."""
from pathlib import Path
import subprocess
import sys
import unittest

import _paths
import rbxvault


class NoVectorService(unittest.TestCase):
    def test_cli_does_not_advertise_an_index_or_serve_one(self):
        cli = Path(_paths.REPO) / 'python/rbx.py'
        result = subprocess.run([sys.executable, str(cli), '--help'], capture_output=True, check=True)
        self.assertNotIn(b'knowledge index', result.stdout)
        self.assertFalse((cli.parent / 'rbxrag' / 'serve.py').exists())

    def test_no_service_discovery_or_remote_passages(self):
        for name in ('rag_endpoint', 'rag_search', '_rag_hits', '_rag_passages'):
            self.assertFalse(hasattr(rbxvault, name), name)

    def test_release_and_startup_do_not_install_or_launch_a_service(self):
        root = Path(_paths.REPO)
        builds = [root / name for name in ('python/install.py', 'packaging/rbxkit.spec', 'app-rs/src/main.rs')]
        builds.extend((root / '.github/workflows').glob('*.yml'))
        for path in builds:
            data = path.read_text(encoding='utf-8')
            for unused in ('fastembed', 'qdrant-client', 'rbxrag', 'rag::start_on_launch'):
                self.assertNotIn(unused, data, str(path))
