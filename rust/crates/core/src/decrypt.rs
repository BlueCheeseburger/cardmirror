//! Password-protected Word files: a port of `src/ooxml/decrypt-docx.ts`.
//!
//! An encrypted .docx is not a zip but an OLE compound file (magic
//! `D0 CF 11 E0`) holding `EncryptionInfo` and `EncryptedPackage`. With the
//! password, the package decrypts back to the ordinary .docx bytes.
//! Decrypt only: saving writes a normal, unencrypted file.
//!
//! Scope: Agile encryption (EncryptionInfo 4.4, what current Office
//! writes): SHA-512 key derivation with the spin count, AES-CBC, the
//! package in 4096-byte segments with IV = SHA512(keyDataSalt ‖ index).
//! Also Standard encryption (EncryptionInfo x.2, Office 2007): SHA-1,
//! 50,000 rounds, AES-ECB. Other schemes and legacy binary files are
//! recognized and refused.

use aes::cipher::{BlockDecrypt, KeyInit};
use base64::Engine;

pub const MSG_LEGACY_BINARY: &str =
    "This looks like an old binary Office file (.doc / .xls), which CardMirror can’t open. Open it in Word and re-save as .docx first.";
pub const MSG_STANDARD: &str = "This file uses an older Office password scheme that CardMirror can’t open. Re-save it in a current version of Word, or remove the password.";
pub const MSG_CORRUPT: &str = "This file looks like a damaged Office document — CardMirror couldn’t read its structure.";

#[derive(Debug, PartialEq, Eq)]
pub enum DecryptError {
    WrongPassword,
    Unsupported(String),
}

impl std::fmt::Display for DecryptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecryptError::WrongPassword => write!(f, "Incorrect password."),
            DecryptError::Unsupported(m) => write!(f, "{m}"),
        }
    }
}

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// `isEncryptedOfficeFile`: an OLE compound file.
pub fn is_compound_file(b: &[u8]) -> bool {
    b.len() >= 8 && b[..8] == CFB_MAGIC
}

/// What kind of compound file this is (`officeEncryption`): Ok(()) for
/// Agile and Standard (ask for the password), Err(message) for what we can't open.
/// None when it isn't a compound file at all.
pub fn classify(b: &[u8]) -> Option<Result<(), String>> {
    if !is_compound_file(b) {
        return None;
    }
    let Some(cfb) = Cfb::new(b) else { return Some(Err(MSG_CORRUPT.into())) };
    let (Some(info), Some(_)) = (cfb.stream("EncryptionInfo"), cfb.stream("EncryptedPackage")) else {
        return Some(Err(MSG_LEGACY_BINARY.into()));
    };
    if is_agile(&info) {
        return Some(Ok(()));
    }
    Some(match parse_standard(&info) {
        Ok(_) => Ok(()),
        Err(e) => Err(e.to_string()),
    })
}

fn is_agile(info: &[u8]) -> bool {
    info.len() >= 8 && u32le(info, 0) == 0x0004_0004
}

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

const END_OF_CHAIN: u32 = 0xFFFF_FFFE;
const FREE_SECT: u32 = 0xFFFF_FFFF;

/// Just enough of a compound-file reader to pull named streams from the
/// root storage (FAT and mini-FAT; the header's 109 DIFAT entries).
struct Cfb<'a> {
    data: &'a [u8],
    sector_size: usize,
    mini_sector_size: usize,
    mini_cutoff: u64,
    fat: Vec<u32>,
    mini_fat: Vec<u32>,
    mini_stream: Vec<u8>,
    streams: Vec<(String, u32, u64)>,
}

impl<'a> Cfb<'a> {
    fn new(data: &'a [u8]) -> Option<Cfb<'a>> {
        if data.len() < 512 {
            return None;
        }
        let ss = u16le(data, 30);
        let ms = u16le(data, 32);
        if !(7..=16).contains(&ss) || ms > 12 {
            return None;
        }
        let mut c = Cfb {
            data,
            sector_size: 1 << ss,
            mini_sector_size: 1 << ms,
            mini_cutoff: u32le(data, 56) as u64,
            fat: Vec::new(),
            mini_fat: Vec::new(),
            mini_stream: Vec::new(),
            streams: Vec::new(),
        };
        let dir_start = u32le(data, 48);
        let mini_fat_start = u32le(data, 60);
        let mut fat_bytes = Vec::new();
        for i in 0..109 {
            let s = u32le(data, 76 + i * 4);
            if s != FREE_SECT {
                fat_bytes.extend_from_slice(c.sector(s)?);
            }
        }
        c.fat = fat_bytes.chunks_exact(4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]])).collect();
        let dir = c.chain(dir_start, false)?;
        let mut root_start = 0;
        for e in dir.chunks_exact(128) {
            let name_len = u16le(e, 64) as usize;
            if name_len == 0 || name_len > 64 {
                continue;
            }
            let units: Vec<u16> = (0..(name_len - 2) / 2).map(|i| u16le(e, i * 2)).collect();
            let name = String::from_utf16_lossy(&units);
            let start = u32le(e, 116);
            let size = u64::from_le_bytes(e[120..128].try_into().ok()?);
            match e[66] {
                5 => root_start = start,
                2 => c.streams.push((name, start, size)),
                _ => {}
            }
        }
        let mf = c.chain(mini_fat_start, false)?;
        c.mini_fat = mf.chunks_exact(4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]])).collect();
        c.mini_stream = c.chain(root_start, false)?;
        Some(c)
    }

    fn sector(&self, i: u32) -> Option<&'a [u8]> {
        let off = 512usize.checked_add((i as usize).checked_mul(self.sector_size)?)?;
        self.data.get(off..off + self.sector_size)
    }

    fn chain(&self, start: u32, mini: bool) -> Option<Vec<u8>> {
        let table = if mini { &self.mini_fat } else { &self.fat };
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut s = start;
        while s != END_OF_CHAIN && s != FREE_SECT && (s as usize) < table.len() && seen.insert(s) {
            if mini {
                let off = s as usize * self.mini_sector_size;
                out.extend_from_slice(self.mini_stream.get(off..off + self.mini_sector_size)?);
            } else {
                out.extend_from_slice(self.sector(s)?);
            }
            s = table[s as usize];
        }
        Some(out)
    }

    fn stream(&self, name: &str) -> Option<Vec<u8>> {
        let (_, start, size) = self.streams.iter().find(|(n, _, _)| n == name)?;
        let mut raw = self.chain(*start, *size < self.mini_cutoff)?;
        raw.truncate(*size as usize);
        Some(raw)
    }
}

const BLOCK_VERIFIER_INPUT: [u8; 8] = [0xfe, 0xa7, 0xd2, 0x76, 0x3b, 0x4b, 0x9e, 0x79];
const BLOCK_VERIFIER_VALUE: [u8; 8] = [0xd7, 0xaa, 0x0f, 0x6d, 0x30, 0x61, 0x34, 0x4e];
const BLOCK_KEY_VALUE: [u8; 8] = [0x14, 0x6e, 0x0b, 0xe7, 0xab, 0xac, 0xd0, 0xd6];

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// H0 = SHA512(salt ‖ password UTF-16LE), `spin` rounds of
/// H = SHA512(i LE ‖ H), then SHA512(H ‖ block key) cut to `n` bytes.
fn derive_key(password: &str, salt: &[u8], spin: u32, block: &[u8], n: usize) -> Vec<u8> {
    let pw: Vec<u8> = password.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let mut h = sha512(&cat(&[salt, &pw]));
    for i in 0..spin {
        h = sha512(&cat(&[&i.to_le_bytes(), &h]));
    }
    let mut k = sha512(&cat(&[&h, block])).to_vec();
    k.truncate(n);
    k
}

/// `iv` None is ECB: every block on its own.
fn aes_decrypt(key: &[u8], iv: Option<&[u8]>, data: &[u8]) -> Result<Vec<u8>, DecryptError> {
    enum C {
        A128(aes::Aes128),
        A192(aes::Aes192),
        A256(aes::Aes256),
    }
    let bad = || DecryptError::Unsupported("This file uses an encryption key size CardMirror can’t open.".into());
    let c = match key.len() {
        16 => C::A128(aes::Aes128::new_from_slice(key).map_err(|_| bad())?),
        24 => C::A192(aes::Aes192::new_from_slice(key).map_err(|_| bad())?),
        32 => C::A256(aes::Aes256::new_from_slice(key).map_err(|_| bad())?),
        _ => return Err(bad()),
    };
    let mut prev = [0u8; 16];
    if let Some(iv) = iv {
        prev.copy_from_slice(iv.get(..16).ok_or_else(bad)?);
    }
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(16) {
        if chunk.len() < 16 {
            break; // a trailing partial block isn't part of the stream
        }
        let mut b = aes::Block::clone_from_slice(chunk);
        match &c {
            C::A128(x) => x.decrypt_block(&mut b),
            C::A192(x) => x.decrypt_block(&mut b),
            C::A256(x) => x.decrypt_block(&mut b),
        }
        for (o, p) in b.iter_mut().zip(prev.iter()) {
            *o ^= p;
        }
        out.extend_from_slice(&b);
        if iv.is_some() {
            prev.copy_from_slice(chunk);
        }
    }
    Ok(out)
}

fn aes_cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, DecryptError> {
    aes_decrypt(key, Some(iv), data)
}

/// Standard encryption's EncryptionInfo (MS-OFFCRYPTO 2.3.4.5): a binary
/// header and verifier.
struct Standard {
    key_len: usize,
    salt: Vec<u8>,
    enc_verifier: Vec<u8>,
    enc_verifier_hash: Vec<u8>,
}

fn parse_standard(info: &[u8]) -> Result<Standard, DecryptError> {
    let other = || DecryptError::Unsupported(MSG_STANDARD.into());
    let corrupt = || DecryptError::Unsupported(MSG_CORRUPT.into());
    if info.len() < 12 {
        return Err(corrupt());
    }
    if u16le(info, 2) != 2 || !(2..=4).contains(&u16le(info, 0)) {
        return Err(other());
    }
    let header_len = u32le(info, 8) as usize;
    let header = info.get(12..12usize.saturating_add(header_len)).filter(|h| h.len() >= 32).ok_or_else(corrupt)?;
    // The cipher: AES by id (0 leaves it to the flags, where 0x20 is AES).
    let (flags, alg) = (u32le(header, 0), u32le(header, 8));
    let key_len = match alg {
        0x660E => 16,
        0x660F => 24,
        0x6610 => 32,
        0 if flags & 0x20 != 0 => u32le(header, 16) as usize / 8,
        _ => return Err(other()), // RC4, or an outside provider
    };
    if !matches!(key_len, 16 | 24 | 32) || !matches!(u32le(header, 12), 0 | 0x8004) {
        return Err(other());
    }
    let v = &info[12 + header_len..];
    if v.len() < 4 + 16 + 16 + 4 + 32 || u32le(v, 0) != 16 {
        return Err(corrupt());
    }
    Ok(Standard { key_len, salt: v[4..20].to_vec(), enc_verifier: v[20..36].to_vec(), enc_verifier_hash: v[40..72].to_vec() })
}

fn sha1(parts: &[&[u8]]) -> [u8; 20] {
    use sha1::Digest;
    let mut h = sha1::Sha1::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

/// MS-OFFCRYPTO 2.3.4.7: SHA-1 of salt and password, 50,000 more rounds,
/// then stretched to the key's length with the 0x36 / 0x5C pads.
fn standard_key(password: &str, salt: &[u8], n: usize) -> Vec<u8> {
    let pw: Vec<u8> = password.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let mut h = sha1(&[salt, &pw]);
    for i in 0..50_000u32 {
        h = sha1(&[&i.to_le_bytes(), &h]);
    }
    let h = sha1(&[&h, &0u32.to_le_bytes()]);
    let mut key = Vec::with_capacity(40);
    for fill in [0x36u8, 0x5C] {
        let mut pad = [fill; 64];
        for (p, x) in pad.iter_mut().zip(h) {
            *p ^= x;
        }
        key.extend(sha1(&[&pad]));
    }
    key.truncate(n);
    key
}

fn decrypt_standard(info: &[u8], pkg: &[u8], password: &str) -> Result<Vec<u8>, DecryptError> {
    let d = parse_standard(info)?;
    let key = standard_key(password, &d.salt, d.key_len);
    let verifier = aes_decrypt(&key, None, &d.enc_verifier)?;
    let hash = aes_decrypt(&key, None, &d.enc_verifier_hash)?;
    if sha1(&[&verifier])[..] != hash[..20] {
        return Err(DecryptError::WrongPassword);
    }
    let (size, cipher) = pkg.split_first_chunk::<8>().ok_or_else(|| DecryptError::Unsupported(MSG_CORRUPT.into()))?;
    let mut out = aes_decrypt(&key, None, cipher)?;
    out.truncate(u64::from_le_bytes(*size).min(out.len() as u64) as usize);
    Ok(out)
}

struct Agile {
    key_data_salt: Vec<u8>,
    key_bits: usize,
    pw_salt: Vec<u8>,
    spin: u32,
    pw_key_bits: usize,
    enc_key_value: Vec<u8>,
    enc_verifier_input: Vec<u8>,
    enc_verifier_value: Vec<u8>,
}

fn parse_agile(xml: &str) -> Result<Agile, DecryptError> {
    let unsupported = |m: &str| DecryptError::Unsupported(m.to_string());
    let doc = roxmltree::Document::parse(xml.trim_start_matches('\u{FEFF}')).map_err(|_| unsupported(MSG_CORRUPT))?;
    let key_data = doc.descendants().find(|n| n.tag_name().name() == "keyData");
    let enc = doc.descendants().find(|n| n.tag_name().name() == "encryptedKey" && n.attribute("encryptedKeyValue").is_some());
    let (Some(kd), Some(enc)) = (key_data, enc) else {
        return Err(unsupported("This file uses an Office encryption scheme CardMirror can’t open (no password key found)."));
    };
    let alg = kd.attribute("cipherAlgorithm").unwrap_or("");
    let chain = kd.attribute("cipherChaining").unwrap_or("");
    let hash = kd.attribute("hashAlgorithm").unwrap_or("");
    if alg != "AES" || chain != "ChainingModeCBC" {
        let msg = format!("This file uses {} {} encryption, which CardMirror can’t open", if alg.is_empty() { "an unknown" } else { alg }, chain);
        return Err(DecryptError::Unsupported(format!("{}.", msg.split_whitespace().collect::<Vec<_>>().join(" "))));
    }
    if !matches!(hash.to_ascii_uppercase().as_str(), "SHA512" | "SHA-512") {
        return Err(DecryptError::Unsupported(format!(
            "This file uses {} password hashing, which CardMirror can’t open.",
            if hash.is_empty() { "an unsupported" } else { hash }
        )));
    }
    let b64 = |n: roxmltree::Node, a: &str| -> Result<Vec<u8>, DecryptError> {
        base64::engine::general_purpose::STANDARD.decode(n.attribute(a).unwrap_or("").trim()).map_err(|_| unsupported(MSG_CORRUPT))
    };
    let num = |n: roxmltree::Node, a: &str| -> Result<usize, DecryptError> { n.attribute(a).and_then(|v| v.trim().parse().ok()).ok_or_else(|| unsupported(MSG_CORRUPT)) };
    Ok(Agile {
        key_data_salt: b64(kd, "saltValue")?,
        key_bits: num(kd, "keyBits")?,
        pw_salt: b64(enc, "saltValue")?,
        spin: num(enc, "spinCount")? as u32,
        pw_key_bits: num(enc, "keyBits")?,
        enc_key_value: b64(enc, "encryptedKeyValue")?,
        enc_verifier_input: b64(enc, "encryptedVerifierHashInput")?,
        enc_verifier_value: b64(enc, "encryptedVerifierHashValue")?,
    })
}

/// `decryptOfficeDocument`: the inner package (a normal .docx zip).
pub fn decrypt(bytes: &[u8], password: &str) -> Result<Vec<u8>, DecryptError> {
    let cfb = Cfb::new(bytes).ok_or_else(|| DecryptError::Unsupported(MSG_CORRUPT.into()))?;
    let (Some(info), Some(pkg)) = (cfb.stream("EncryptionInfo"), cfb.stream("EncryptedPackage")) else {
        return Err(DecryptError::Unsupported(MSG_LEGACY_BINARY.into()));
    };
    if !is_agile(&info) {
        return decrypt_standard(&info, &pkg, password);
    }
    let xml = String::from_utf8_lossy(&info[8..]);
    let d = parse_agile(&xml)?;
    let key_len = d.pw_key_bits / 8;
    let iv0 = d.pw_salt.get(..16).ok_or_else(|| DecryptError::Unsupported(MSG_CORRUPT.into()))?;
    let input_key = derive_key(password, &d.pw_salt, d.spin, &BLOCK_VERIFIER_INPUT, key_len);
    let value_key = derive_key(password, &d.pw_salt, d.spin, &BLOCK_VERIFIER_VALUE, key_len);
    let vin = aes_cbc_decrypt(&input_key, iv0, &d.enc_verifier_input)?;
    let vval = aes_cbc_decrypt(&value_key, iv0, &d.enc_verifier_value)?;
    let expected = sha512(&vin);
    if vval.len() < 64 || expected[..] != vval[..64] {
        return Err(DecryptError::WrongPassword);
    }
    let kv_key = derive_key(password, &d.pw_salt, d.spin, &BLOCK_KEY_VALUE, key_len);
    let mut secret = aes_cbc_decrypt(&kv_key, iv0, &d.enc_key_value)?;
    secret.truncate(d.key_bits / 8);
    if pkg.len() < 8 {
        return Err(DecryptError::Unsupported(MSG_CORRUPT.into()));
    }
    let total = u64::from_le_bytes(pkg[..8].try_into().unwrap()) as usize;
    let cipher = &pkg[8..];
    let mut out = Vec::with_capacity(cipher.len());
    for (i, seg) in cipher.chunks(4096).enumerate() {
        let iv = sha512(&cat(&[&d.key_data_salt, &(i as u32).to_le_bytes()]));
        out.extend(aes_cbc_decrypt(&secret, &iv[..16], seg)?);
    }
    out.truncate(total.min(out.len()));
    Ok(out)
}

/// SHA-512 (FIPS 180-4).
pub fn sha512(data: &[u8]) -> [u8; 64] {
    const K: [u64; 80] = [
        0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc, 0x3956c25bf348b538, 0x59f111f1b605d019,
        0x923f82a4af194f9b, 0xab1c5ed5da6d8118, 0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
        0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694, 0xe49b69c19ef14ad2, 0xefbe4786384f25e3,
        0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65, 0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
        0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4, 0xc6e00bf33da88fc2, 0xd5a79147930aa725,
        0x06ca6351e003826f, 0x142929670a0e6e70, 0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
        0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b, 0xa2bfe8a14cf10364, 0xa81a664bbc423001,
        0xc24b8b70d0f89791, 0xc76c51a30654be30, 0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
        0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8, 0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb,
        0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3, 0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
        0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b, 0xca273eceea26619c, 0xd186b8c721c0c207,
        0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178, 0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
        0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c, 0x4cc5d4becb3e42b6, 0x597f299cfc657e2a,
        0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
    ];
    let mut h: [u64; 8] = [
        0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1, 0x510e527fade682d1, 0x9b05688c2b3e6c1f,
        0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
    ];
    let mut msg = data.to_vec();
    let bits = (data.len() as u128).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 128 != 112 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(128) {
        let mut w = [0u64; 80];
        for i in 0..16 {
            w[i] = u64::from_be_bytes(chunk[8 * i..8 * i + 8].try_into().unwrap());
        }
        for i in 16..80 {
            let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
            let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..80 {
            let s1 = v[4].rotate_right(14) ^ v[4].rotate_right(18) ^ v[4].rotate_right(41);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(28) ^ v[0].rotate_right(34) ^ v[0].rotate_right(39);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    let mut out = [0u8; 64];
    for (i, x) in h.iter().enumerate() {
        out[8 * i..8 * i + 8].copy_from_slice(&x.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    const FIXTURE: &[u8] = include_bytes!("../../../../tests/ooxml/fixtures/agile-encrypted.docx");

    #[test]
    fn sha512_known_vectors() {
        assert_eq!(hex(&sha512(b"abc")), "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f");
        assert_eq!(&hex(&sha512(b""))[..16], "cf83e1357eefb8bd");
        assert_eq!(&hex(&sha512(&[b'a'; 200]))[..16], "4b11459c33f52a22");
    }

    #[test]
    fn decrypts_the_agile_fixture() {
        assert!(is_compound_file(FIXTURE));
        assert_eq!(classify(FIXTURE), Some(Ok(())));
        let pkg = decrypt(FIXTURE, "password").unwrap();
        assert_eq!(&pkg[..2], b"PK");
        let (doc, _) = crate::import_docx(&pkg).unwrap();
        assert!(doc.plain_text().contains("lol"));
    }

    /// Made with this repository's own .docx inside, and read back by
    /// msoffcrypto-tool, which shares no code with this.
    const STANDARD_128: &[u8] = include_bytes!("../tests/fixtures/standard-128.docx");
    const STANDARD_256: &[u8] = include_bytes!("../tests/fixtures/standard-256.docx");

    #[test]
    fn decrypts_office_2007_standard_encryption() {
        // msoffcrypto-tool's documented example for the key.
        let salt = b"\xe8\x82fI\x0c[\xd1\xee\xbd+C\x94\xe3\xf80\xef";
        assert_eq!(standard_key("Password1234_", salt, 16), b"@\xb1:q\xf9\x0b\x96n7T\x08\xf2\xd1\x81\xa1\xaa");
        for f in [STANDARD_128, STANDARD_256] {
            assert_eq!(classify(f), Some(Ok(())));
            let pkg = decrypt(f, "password").unwrap();
            assert!(crate::import_docx(&pkg).unwrap().0.plain_text().contains("lol"));
            assert_eq!(decrypt(f, "Password"), Err(DecryptError::WrongPassword));
        }
    }

    #[test]
    fn other_old_schemes_are_refused_not_misread() {
        let mut info = vec![0u8; 12 + 32 + 72];
        info[0] = 4;
        info[2] = 2;
        info[8] = 32;
        info[20..24].copy_from_slice(&0x6801u32.to_le_bytes()); // RC4
        assert!(matches!(parse_standard(&info), Err(DecryptError::Unsupported(m)) if m == MSG_STANDARD));
        info[2] = 3; // extensible
        assert!(matches!(parse_standard(&info), Err(DecryptError::Unsupported(m)) if m == MSG_STANDARD));
        info[2] = 2;
        info[8..12].copy_from_slice(&u32::MAX.to_le_bytes()); // a header longer than the file
        assert!(matches!(parse_standard(&info), Err(DecryptError::Unsupported(m)) if m == MSG_CORRUPT));
    }

    #[test]
    fn wrong_password_and_non_cfb() {
        assert_eq!(decrypt(FIXTURE, "not-it"), Err(DecryptError::WrongPassword));
        assert_eq!(classify(b"PK\x03\x04 not cfb"), None);
        // A compound file with no encryption streams reads as a legacy binary file.
        let mut fake = FIXTURE.to_vec();
        fake.truncate(600);
        assert!(matches!(classify(&fake), Some(Err(_))));
    }
}
