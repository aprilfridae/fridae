"""The tools' list of trusted certificates (rbxpaths.trust_certificates). The app's Python carries the OpenSSL it was
built with, which looks for certificates only where the build machine kept them, so on another Mac, or on Arch, every
download failed with CERTIFICATE_VERIFY_FAILED (2026-12-12: the speech model, on a Mac)."""
import os
import re
import shutil
import ssl
import sys
import tempfile
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ on the search path)
import rbxpaths


class TrustCertificatesTests(unittest.TestCase):
    def setUp(self):
        self.here = tempfile.mkdtemp(prefix="certs ")
        self.addCleanup(shutil.rmtree, self.here, True)
        for patch in (mock.patch.dict(os.environ, {}, clear=True), mock.patch.object(sys, "platform", "darwin"),
                      mock.patch.object(rbxpaths, "_certifi_bundle", return_value=None)):
            patch.start()
            self.addCleanup(patch.stop)
        self.missing = os.path.join(self.here, "missing.pem")

    def file(self, name, text="-----BEGIN CERTIFICATE-----\n"):
        path = os.path.join(self.here, name)
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
        return path

    def openssl_finds(self, cafile=None, capath=None):
        """What OpenSSL's own places hold, as ssl.get_default_verify_paths reports them (a path only when it exists)."""
        return mock.patch("ssl.get_default_verify_paths", return_value=ssl.DefaultVerifyPaths(
            cafile, capath, "SSL_CERT_FILE", "/build/machine/cert.pem", "SSL_CERT_DIR", "/build/machine/certs"))

    def test_with_none_of_its_own_the_systems_bundle_is_used(self):
        system = self.file("system.pem")
        with self.openssl_finds():
            self.assertEqual(rbxpaths.trust_certificates((self.missing, system)), system)
        self.assertEqual(os.environ["SSL_CERT_FILE"], system)

    def test_certifi_inside_the_app_when_the_system_has_no_bundle(self):
        bundled = self.file("cacert.pem")
        with self.openssl_finds(), mock.patch.object(rbxpaths, "_certifi_bundle", return_value=bundled):
            self.assertEqual(rbxpaths.trust_certificates((self.missing,)), bundled)
        self.assertEqual(os.environ["SSL_CERT_FILE"], bundled)

    def test_nothing_anywhere_changes_nothing(self):
        with self.openssl_finds():
            self.assertIsNone(rbxpaths.trust_certificates((self.missing,)))
        self.assertNotIn("SSL_CERT_FILE", os.environ)

    def test_openssls_own_file_is_left_alone(self):
        with self.openssl_finds(cafile=self.file("own.pem")):
            self.assertIsNone(rbxpaths.trust_certificates((self.file("system.pem"),)))
        self.assertNotIn("SSL_CERT_FILE", os.environ)

    def test_empty_files_count_as_none(self):
        empty, system = self.file("empty.pem", ""), self.file("system.pem")
        with self.openssl_finds(cafile=empty):
            self.assertEqual(rbxpaths.trust_certificates((empty, system)), system)

    def test_a_folder_counts_only_with_hashed_certificates_in_it(self):
        folder = os.path.join(self.here, "certs")
        os.makedirs(folder)
        self.file(os.path.join("certs", "README"))
        system = self.file("system.pem")
        with self.openssl_finds(capath=folder):
            self.assertEqual(rbxpaths.trust_certificates((system,)), system)
        del os.environ["SSL_CERT_FILE"]
        self.file(os.path.join("certs", "9d04f354.0"))
        with self.openssl_finds(capath=folder):
            self.assertIsNone(rbxpaths.trust_certificates((system,)))
        self.assertNotIn("SSL_CERT_FILE", os.environ)

    def test_the_users_own_setting_wins(self):
        for name in ("SSL_CERT_FILE", "SSL_CERT_DIR"):
            with self.subTest(name), mock.patch.dict(os.environ, {name: "/the/users/choice"}), self.openssl_finds():
                self.assertIsNone(rbxpaths.trust_certificates((self.file("system.pem"),)))
                self.assertEqual(os.environ[name], "/the/users/choice")
                self.assertEqual(len([k for k in os.environ if k.startswith("SSL_CERT_")]), 1)

    def test_windows_reads_its_own_store(self):
        with mock.patch.object(sys, "platform", "win32"), self.openssl_finds():
            self.assertIsNone(rbxpaths.trust_certificates((self.file("system.pem"),)))
        self.assertNotIn("SSL_CERT_FILE", os.environ)

    def test_openssl_really_loads_the_chosen_file(self):
        """Not only the variable: the next HTTPS check this process starts loads exactly that file's certificates."""
        real = next((f for f in (*rbxpaths.CA_BUNDLES, ssl.get_default_verify_paths().openssl_cafile)
                     if f and os.path.isfile(f) and os.path.getsize(f) > 0), None)
        if not real:
            self.skipTest("no certificate bundle on this computer to take certificates from")
        with open(real, encoding="utf-8", errors="replace") as f:
            pems = re.findall(r"-----BEGIN CERTIFICATE-----.+?-----END CERTIFICATE-----", f.read(), re.S)[:3]
        self.assertEqual(len(pems), 3)
        three = self.file("three.pem", "\n".join(pems) + "\n")
        with self.openssl_finds():
            self.assertEqual(rbxpaths.trust_certificates((three,)), three)
        self.assertEqual(ssl.create_default_context().cert_store_stats()["x509"], 3)


if __name__ == "__main__":
    unittest.main()
