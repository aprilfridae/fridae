#!/usr/bin/env python3
"""Free Ed25519 release signing helper (uses standard `openssl`, no paid certs).

Usage:
  python3 packaging/sign_release.py keygen --out fridae-release.pem
  python3 packaging/sign_release.py sign --key fridae-release.pem --version 3.0.28 dist/Fridae.zip ...
  python3 packaging/sign_release.py verify --pubkey <64-hex> --version 3.0.28 dist/Fridae.zip
"""

import argparse
import hashlib
import os
import subprocess
import sys
import tempfile
from pathlib import Path


def sha256_file(path: Path) -> tuple[int, str]:
    h = hashlib.sha256()
    total = 0
    with path.open("rb") as f:
        while chunk := f.read(1 << 18):
            h.update(chunk)
            total += len(chunk)
    return total, h.hexdigest()


def release_payload(version: str, name: str, size: int, sha256_hex: str) -> bytes:
    return f"fridae-release-v1\n{version}\n{name}\n{size}\n{sha256_hex.lower()}\n".encode("utf-8")


def pubkey_hex_from_pem(key_path: Path) -> str:
    der = subprocess.check_output(
        ["openssl", "pkey", "-in", str(key_path), "-pubout", "-outform", "DER"],
        stderr=subprocess.DEVNULL,
    )
    # RFC 8410 SubjectPublicKeyInfo for Ed25519 is 12-byte header + 32-byte raw public key.
    if len(der) < 32:
        raise RuntimeError("Unexpected DER public key length from openssl")
    return der[-32:].hex()


def cmd_keygen(args: argparse.Namespace) -> int:
    out = Path(args.out)
    if out.exists() and not args.force:
        sys.stderr.write(f"Refusing to overwrite existing key: {out} (pass --force)\n")
        return 1
    out.parent.mkdir(parents=True, exist_ok=True)
    subprocess.check_call(["openssl", "genpkey", "-algorithm", "ED25519", "-out", str(out)])
    try:
        os.chmod(out, 0o600)
    except OSError:
        pass
    pub = pubkey_hex_from_pem(out)
    print(f"Private key saved to: {out}")
    print(f"UPDATE_PUBKEY = \"{pub}\"")
    return 0


def cmd_sign(args: argparse.Namespace) -> int:
    key = Path(args.key)
    for raw in args.files:
        p = Path(raw)
        size, digest = sha256_file(p)
        payload = release_payload(args.version, p.name, size, digest)
        with tempfile.TemporaryDirectory() as td:
            msg_path = Path(td) / "msg.txt"
            sig_bin = Path(td) / "sig.bin"
            msg_path.write_bytes(payload)
            subprocess.check_call([
                "openssl", "pkeyutl", "-sign", "-inkey", str(key),
                "-rawin", "-in", str(msg_path), "-out", str(sig_bin),
            ])
            sig_hex = sig_bin.read_bytes().hex()
        sig_out = p.with_name(p.name + ".sig")
        sig_out.write_text(sig_hex + "\n", encoding="utf-8")
        print(f"Signed {p.name} -> {sig_out.name} ({sig_hex[:16]}...)")
    return 0


def cmd_verify(args: argparse.Namespace) -> int:
    pub_bytes = bytes.fromhex(args.pubkey.strip())
    if len(pub_bytes) != 32:
        sys.stderr.write("Public key must be 64 hex characters (32 bytes).\n")
        return 1
    # RFC 8410 Ed25519 SubjectPublicKeyInfo DER prefix (12 bytes)
    spki_der = bytes.fromhex("302a300506032b6570032100") + pub_bytes
    for raw in args.files:
        p = Path(raw)
        sig_path = p.with_name(p.name + ".sig")
        sig_bytes = bytes.fromhex(sig_path.read_text(encoding="utf-8").strip())
        size, digest = sha256_file(p)
        payload = release_payload(args.version, p.name, size, digest)
        with tempfile.TemporaryDirectory() as td:
            pub_der_path = Path(td) / "pub.der"
            msg_path = Path(td) / "msg.txt"
            sig_bin = Path(td) / "sig.bin"
            pub_der_path.write_bytes(spki_der)
            msg_path.write_bytes(payload)
            sig_bin.write_bytes(sig_bytes)
            subprocess.check_call([
                "openssl", "pkeyutl", "-verify", "-pubin", "-keyform", "DER",
                "-inkey", str(pub_der_path), "-rawin",
                "-in", str(msg_path), "-sigfile", str(sig_bin),
            ])
        print(f"Verified {p.name}")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="Free Ed25519 release signer for Fridae.")
    sub = ap.add_subparsers(dest="cmd", required=True)

    p_gen = sub.add_parser("keygen", help="Generate a new Ed25519 signing keypair.")
    p_gen.add_argument("--out", required=True, help="Output PEM path for private key.")
    p_gen.add_argument("--force", action="store_true", help="Overwrite existing key file.")
    p_gen.set_defaults(fn=cmd_keygen)

    p_sign = sub.add_parser("sign", help="Sign one or more release archives (.sig alongside each).")
    p_sign.add_argument("--key", required=True, help="Private Ed25519 PEM key path.")
    p_sign.add_argument("--version", required=True, help="Release version string (e.g. 3.0.28).")
    p_sign.add_argument("files", nargs="+", help="Release archive files to sign.")
    p_sign.set_defaults(fn=cmd_sign)

    p_ver = sub.add_parser("verify", help="Verify release archives against .sig and 64-hex public key.")
    p_ver.add_argument("--pubkey", required=True, help="64-hex Ed25519 public key.")
    p_ver.add_argument("--version", required=True, help="Release version string.")
    p_ver.add_argument("files", nargs="+", help="Release archive files to verify.")
    p_ver.set_defaults(fn=cmd_verify)

    args = ap.parse_args()
    return args.fn(args)


if __name__ == "__main__":
    raise SystemExit(main())
