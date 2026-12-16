//! Pure-Rust RFC 8032 Ed25519 signature verification (zero external certs or extra crates).
//!
//! Uses `sha2::Sha512` and TweetNaCl-style 16-limb `i64` field arithmetic modulo `p = 2^255 - 19`
//! to verify detached release signatures without requiring paid code-signing certificates.

use sha2::{Digest, Sha512};

type Fe = [i64; 16];
type Point = [Fe; 4]; // Extended twisted Edwards coordinates (X, Y, Z, T) with X*Y = Z*T

const GF0: Fe = [0; 16];
const GF1: Fe = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// Edwards curve constant `d = -121665 / 121666 mod (2^255 - 19)`.
const D: Fe = [
    0x78a3, 0x1359, 0x4dca, 0x75eb, 0xd8ab, 0x4141, 0x0a4d, 0x0070,
    0xe898, 0x7779, 0x4079, 0x8cc7, 0xfe73, 0x2b6f, 0x6cee, 0x5203,
];
/// `2 * d mod p`.
const D2: Fe = [
    0xf159, 0x26b2, 0x9b94, 0xebd6, 0xb156, 0x8283, 0x149a, 0x00e0,
    0xd130, 0xeef3, 0x80f2, 0x198e, 0xfce7, 0x56df, 0xd9dc, 0x2406,
];
/// Base point `B` coordinates `(X, Y)`.
const BX: Fe = [
    0xd51a, 0x8f25, 0x2d60, 0xc956, 0xa7b2, 0x9525, 0xc760, 0x692c,
    0xdc5c, 0xfdd6, 0xe231, 0xc0a4, 0x53fe, 0xcd6e, 0x36d3, 0x2169,
];
const BY: Fe = [
    0x6658, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666,
    0x6666, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666,
];
/// `sqrt(-1) mod p = 2^((p-1)/4) mod p`.
const I: Fe = [
    0xa0b0, 0x4a0e, 0x1b27, 0xc4ee, 0xe478, 0xad2f, 0x1806, 0x2f43,
    0xd7a7, 0x3dfb, 0x0099, 0x2b4d, 0xdf0b, 0x4fc1, 0x2480, 0x2b83,
];
/// Subgroup order `L = 2^252 + 27742317777372353535851937790883648493` (little-endian).
const L: [u8; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58,
    0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10,
];
/// Field prime `p = 2^255 - 19` (little-endian, for canonical `y < p` checks).
const P_LE: [u8; 32] = [
    0xed, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f,
];

fn car25519(o: &mut Fe) {
    for i in 0..16 {
        o[i] += 1 << 16;
        let c = o[i] >> 16;
        if i < 15 {
            o[i + 1] += c - 1;
        } else {
            o[0] += 38 * (c - 1);
        }
        o[i] -= c << 16;
    }
}

fn fe_add(a: Fe, b: Fe) -> Fe {
    let mut o = [0i64; 16];
    for i in 0..16 {
        o[i] = a[i] + b[i];
    }
    o
}

fn fe_sub(a: Fe, b: Fe) -> Fe {
    let mut o = [0i64; 16];
    for i in 0..16 {
        o[i] = a[i] - b[i];
    }
    o
}

fn fe_mul(a: Fe, b: Fe) -> Fe {
    let mut t = [0i64; 31];
    for i in 0..16 {
        for j in 0..16 {
            t[i + j] += a[i] * b[j];
        }
    }
    for i in 0..15 {
        t[i] += 38 * t[i + 16];
    }
    let mut o = [0i64; 16];
    o.copy_from_slice(&t[..16]);
    car25519(&mut o);
    car25519(&mut o);
    o
}

fn fe_sq(a: Fe) -> Fe {
    fe_mul(a, a)
}

fn fe_inv(z: Fe) -> Fe {
    let mut c = z;
    for a in (0..=253).rev() {
        c = fe_sq(c);
        if a != 2 && a != 4 {
            c = fe_mul(c, z);
        }
    }
    c
}

fn fe_pow2523(z: Fe) -> Fe {
    let mut c = z;
    for a in (0..=250).rev() {
        c = fe_sq(c);
        if a != 1 {
            c = fe_mul(c, z);
        }
    }
    c
}

fn fe_pack(n: Fe) -> [u8; 32] {
    let mut t = n;
    car25519(&mut t);
    car25519(&mut t);
    car25519(&mut t);
    let mut m = [0i64; 16];
    for _ in 0..2 {
        m[0] = t[0] - 0xffed;
        for i in 1..15 {
            m[i] = t[i] - 0xffff - ((m[i - 1] >> 16) & 1);
            m[i - 1] &= 0xffff;
        }
        m[15] = t[15] - 0x7fff - ((m[14] >> 16) & 1);
        let b = (m[15] >> 16) & 1;
        m[14] &= 0xffff;
        let mask = -b;
        for i in 0..16 {
            t[i] = (t[i] & mask) | (m[i] & !mask);
        }
    }
    let mut o = [0u8; 32];
    for i in 0..16 {
        o[2 * i] = (t[i] & 0xff) as u8;
        o[2 * i + 1] = ((t[i] >> 8) & 0xff) as u8;
    }
    o
}

fn fe_unpack(s: &[u8; 32]) -> Fe {
    let mut o = [0i64; 16];
    for i in 0..16 {
        o[i] = (s[2 * i] as i64) + ((s[2 * i + 1] as i64) << 8);
    }
    o[15] &= 0x7fff;
    o
}

fn fe_eq(a: Fe, b: Fe) -> bool {
    fe_pack(a) == fe_pack(b)
}

fn fe_parity(a: Fe) -> u8 {
    fe_pack(a)[0] & 1
}

/// Strictly compares two 32-byte little-endian unsigned integers: returns true iff `a < b`.
fn le_lt(a: &[u8; 32], b: &[u8; 32]) -> bool {
    for i in (0..32).rev() {
        if a[i] != b[i] {
            return a[i] < b[i];
        }
    }
    false
}

fn unpack_point(bytes: &[u8; 32]) -> Option<Point> {
    // Reject non-canonical y >= p (with the sign bit masked off).
    let mut y_bytes = *bytes;
    let sign = y_bytes[31] >> 7;
    y_bytes[31] &= 0x7f;
    if !le_lt(&y_bytes, &P_LE) {
        return None;
    }
    let y = fe_unpack(&y_bytes);
    let y2 = fe_sq(y);
    let num = fe_sub(y2, GF1); // y^2 - 1
    let den = fe_add(fe_mul(y2, D), GF1); // d*y^2 + 1
    let den2 = fe_sq(den);
    let den4 = fe_sq(den2);
    let den7 = fe_mul(fe_mul(den4, den2), den);
    let mut x = fe_mul(fe_mul(num, fe_mul(den2, den)), fe_pow2523(fe_mul(num, den7)));
    let chk = fe_mul(fe_sq(x), den);
    if !fe_eq(chk, num) {
        x = fe_mul(x, I);
        if !fe_eq(fe_mul(fe_sq(x), den), num) {
            return None;
        }
    }
    // RFC 8032: if x == 0 and sign bit == 1, decoding MUST fail.
    if fe_eq(x, GF0) && sign == 1 {
        return None;
    }
    if fe_parity(x) != sign {
        x = fe_sub(GF0, x);
    }
    Some([x, y, GF1, fe_mul(x, y)])
}

fn pack_point(p: &Point) -> [u8; 32] {
    let zi = fe_inv(p[2]);
    let tx = fe_mul(p[0], zi);
    let ty = fe_mul(p[1], zi);
    let mut out = fe_pack(ty);
    out[31] ^= fe_parity(tx) << 7;
    out
}

fn point_add(p: &Point, q: &Point) -> Point {
    let a = fe_mul(fe_sub(p[1], p[0]), fe_sub(q[1], q[0]));
    let b = fe_mul(fe_add(p[1], p[0]), fe_add(q[1], q[0]));
    let c = fe_mul(fe_mul(p[3], q[3]), D2);
    let d = fe_mul(fe_mul(p[2], q[2]), [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let e = fe_sub(b, a);
    let f = fe_sub(d, c);
    let g = fe_add(d, c);
    let h = fe_add(b, a);
    [fe_mul(e, f), fe_mul(g, h), fe_mul(f, g), fe_mul(e, h)]
}

fn scalarmult(q: &Point, s: &[u8; 32]) -> Point {
    let mut acc: Point = [GF0, GF1, GF1, GF0];
    let mut base = *q;
    for byte in s {
        for bit in 0..8 {
            if (byte >> bit) & 1 == 1 {
                acc = point_add(&acc, &base);
            }
            base = point_add(&base, &base);
        }
    }
    acc
}

fn base_point() -> Point {
    [BX, BY, GF1, fe_mul(BX, BY)]
}

fn reduce_mod_l(hash: &[u8; 64]) -> [u8; 32] {
    let mut x = [0i64; 64];
    for i in 0..64 {
        x[i] = hash[i] as i64;
    }
    for i in (32..64).rev() {
        let mut carry = 0i64;
        for j in (i - 32)..(i - 12) {
            x[j] += carry - 16 * x[i] * (L[j - (i - 32)] as i64);
            carry = (x[j] + 128) >> 8;
            x[j] -= carry << 8;
        }
        x[i - 12] += carry;
        x[i] = 0;
    }
    let mut carry = 0i64;
    for j in 0..32 {
        x[j] += carry - (x[31] >> 4) * (L[j] as i64);
        carry = x[j] >> 8;
        x[j] &= 255;
    }
    for j in 0..32 {
        x[j] -= carry * (L[j] as i64);
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        if i < 31 {
            x[i + 1] += x[i] >> 8;
        }
        out[i] = (x[i] & 255) as u8;
    }
    out
}

/// Decodes a hex string into a fixed-size byte array.
pub fn decode_hex<const N: usize>(hex: &str) -> Option<[u8; N]> {
    let s = hex.trim();
    if s.len() != N * 2 {
        return None;
    }
    let mut out = [0u8; N];
    let bytes = s.as_bytes();
    for i in 0..N {
        let hi = (bytes[2 * i] as char).to_digit(16)?;
        let lo = (bytes[2 * i + 1] as char).to_digit(16)?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Some(out)
}

/// Verifies an RFC 8032 Ed25519 signature (`[R || S]`) over `message` against `public_key`.
pub fn verify(public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let r_bytes: [u8; 32] = signature[..32].try_into().unwrap();
    let s_bytes: [u8; 32] = signature[32..].try_into().unwrap();
    if !le_lt(&s_bytes, &L) {
        return false;
    }
    let Some(a_pt) = unpack_point(public_key) else {
        return false;
    };
    let Some(r_pt) = unpack_point(&r_bytes) else {
        return false;
    };
    let mut hasher = Sha512::new();
    hasher.update(r_bytes);
    hasher.update(public_key);
    hasher.update(message);
    let digest: [u8; 64] = hasher.finalize().into();
    let k = reduce_mod_l(&digest);
    let lhs = pack_point(&scalarmult(&base_point(), &s_bytes));
    let rhs = pack_point(&point_add(&r_pt, &scalarmult(&a_pt, &k)));
    lhs == rhs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc8032_section_7_1_test_vectors() {
        // Test 1: empty message
        let pk1 = decode_hex::<32>("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a").unwrap();
        let sig1 = decode_hex::<64>(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        )
        .unwrap();
        assert!(verify(&pk1, b"", &sig1));
        assert!(!verify(&pk1, b"x", &sig1));

        // Test 2: 1-byte message 0x72
        let pk2 = decode_hex::<32>("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c").unwrap();
        let sig2 = decode_hex::<64>(
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
             085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        )
        .unwrap();
        assert!(verify(&pk2, &[0x72], &sig2));

        // Test 3: 2-byte message 0xaf82
        let pk3 = decode_hex::<32>("fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025").unwrap();
        let sig3 = decode_hex::<64>(
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac\
             18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
        )
        .unwrap();
        assert!(verify(&pk3, &[0xaf, 0x82], &sig3));

        // Tampered signature byte rejected
        let mut bad_sig = sig3;
        bad_sig[0] ^= 1;
        assert!(!verify(&pk3, &[0xaf, 0x82], &bad_sig));

        // Wrong public key rejected
        assert!(!verify(&pk1, &[0xaf, 0x82], &sig3));

        // Non-canonical S >= L rejected
        let mut high_s = sig1;
        high_s[32..].copy_from_slice(&L);
        assert!(!verify(&pk1, b"", &high_s));
    }
}
