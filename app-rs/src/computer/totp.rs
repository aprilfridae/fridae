//! The six digits an authenticator app shows (RFC 6238), made from the setup key saved with a login.

/// SHA-1, which these codes are defined with. For nothing else: it is no longer safe for signatures.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 { msg.push(0); }
    msg.extend((data.len() as u64 * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (i, b) in chunk.chunks(4).enumerate() { w[i] = u32::from_be_bytes([b[0], b[1], b[2], b[3]]); }
        for i in 16..80 { w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1); }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i / 20 { 0 => ((b & c) | (!b & d), 0x5a827999), 1 => (b ^ c ^ d, 0x6ed9eba1), 2 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc), _ => (b ^ c ^ d, 0xca62c1d6u32) };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*w);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (h, v) in h.iter_mut().zip([a, b, c, d, e]) { *h = h.wrapping_add(v); }
    }
    let mut out = [0u8; 20];
    for (o, h) in out.chunks_mut(4).zip(h) { o.copy_from_slice(&h.to_be_bytes()); }
    out
}

fn hmac(key: &[u8], msg: &[u8]) -> [u8; 20] {
    let mut k = [0u8; 64];
    if key.len() > 64 { k[..20].copy_from_slice(&sha1(key)); } else { k[..key.len()].copy_from_slice(key); }
    let with = |pad: u8, rest: &[u8]| sha1(&[&k.map(|b| b ^ pad)[..], rest].concat());
    with(0x5c, &with(0x36, msg))
}

fn base32(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut held, mut bits) = (Vec::new(), 0u32, 0);
    for c in s.chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '=')) {
        let v = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".find(c.to_ascii_uppercase())? as u32;
        (held, bits) = (held << 5 | v, bits + 5);
        if bits >= 8 { bits -= 8; out.push((held >> bits) as u8); held &= (1 << bits) - 1; }
    }
    (!out.is_empty()).then_some(out)
}

/// The code at a moment. `key`: the setup key, or the whole `otpauth://` address a QR code holds.
pub(super) fn code(key: &str, now: u64) -> Option<String> {
    let key = key.trim();
    let secret = if key.starts_with("otpauth://") { crate::remote_common::query_param(key, "secret").map(|s| s.to_string())? } else { key.to_string() };
    let mac = hmac(&base32(&secret)?, &(now / 30).to_be_bytes());
    let at = (mac[19] & 0x0f) as usize;
    let n = u32::from_be_bytes([mac[at], mac[at + 1], mac[at + 2], mac[at + 3]]) & 0x7fff_ffff;
    Some(format!("{:06}", n % 1_000_000))
}

#[test]
fn codes_are_those_of_the_standard() {
    // RFC 6238, appendix B, its last six digits; the key is "12345678901234567890"
    let key = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
    for (at, is) in [(59, "287082"), (1111111109, "081804"), (1111111111, "050471"), (1234567890, "005924"), (2000000000, "279037"), (20000000000, "353130")] { assert_eq!(code(key, at).unwrap(), is); }
    assert_eq!(code("gezd gnbv-gy3t qojq gezd gnbv gy3t qojq", 59).unwrap(), "287082");
    assert_eq!(code(&format!("otpauth://totp/Test:me?secret={key}&issuer=Test"), 59).unwrap(), "287082");
    assert!(code("", 59).is_none() && code("not base32!", 59).is_none());
}
