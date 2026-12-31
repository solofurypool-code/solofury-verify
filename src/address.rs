//! Addresses to output scripts and back: Base58Check, Bech32/Bech32m (BIP173, BIP350), CashAddr.
//! Every checksum is verified, so a mistyped address is refused instead of being silently "not paid".
use crate::coins::Coin;
use sha2::{Digest, Sha256};

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Text from outside, before it reaches the screen: printable characters only, and not too much of it.
pub fn clean(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(160).collect()
}

pub fn unhex(s: &str) -> Result<Vec<u8>, String> {
    let s = s.trim();
    if s.len() % 2 != 0 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("not valid hexadecimal".into());
    }
    Ok((0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0)).collect())
}

pub fn sha256d(b: &[u8]) -> [u8; 32] {
    Sha256::digest(Sha256::digest(b)).into()
}

// ---------- Base58Check

const B58: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

fn base58_decode(s: &str) -> Result<Vec<u8>, String> {
    if s.len() > 120 {
        return Err("too long".into());
    }
    let mut n: Vec<u8> = Vec::new(); // little endian
    for c in s.bytes() {
        let mut carry = B58.iter().position(|x| *x == c).ok_or("a character does not belong in an address")? as u32;
        for b in &mut n {
            carry += u32::from(*b) * 58;
            *b = carry as u8;
            carry >>= 8;
        }
        while carry > 0 {
            n.push(carry as u8);
            carry >>= 8;
        }
    }
    let mut out = vec![0; s.bytes().take_while(|c| *c == b'1').count()];
    out.extend(n.iter().rev());
    if out.len() < 5 {
        return Err("too short".into());
    }
    let sum = out.split_off(out.len() - 4);
    if sha256d(&out)[..4] != sum[..] {
        return Err("wrong checksum: a character is mistyped".into());
    }
    Ok(out)
}

fn base58_encode(payload: &[u8]) -> String {
    let mut data = payload.to_vec();
    data.extend(&sha256d(payload)[..4]);
    let mut digits: Vec<u8> = Vec::new();
    for b in &data {
        let mut carry = u32::from(*b);
        for d in &mut digits {
            carry += u32::from(*d) << 8;
            *d = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let zeros = data.iter().take_while(|b| **b == 0).count();
    std::iter::repeat('1').take(zeros).chain(digits.iter().rev().map(|d| B58[usize::from(*d)] as char)).collect()
}

// ---------- the 32-letter alphabet shared by Bech32 and CashAddr

const B32: &[u8; 32] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";

fn letters(s: &str) -> Result<Vec<u8>, String> {
    s.bytes().map(|c| B32.iter().position(|x| *x == c).map(|p| p as u8).ok_or_else(|| "a character does not belong in an address".to_string())).collect()
}

fn regroup(data: &[u8], from: u32, to: u32, pad: bool) -> Option<Vec<u8>> {
    let (mut acc, mut bits, mut out) = (0u32, 0u32, Vec::new());
    let max = (1u32 << to) - 1;
    for v in data {
        acc = (acc << from) | u32::from(*v);
        bits += from;
        while bits >= to {
            bits -= to;
            out.push(((acc >> bits) & max) as u8);
        }
        acc &= (1 << bits) - 1;
    }
    if pad {
        if bits > 0 {
            out.push(((acc << (to - bits)) & max) as u8);
        }
    } else if bits >= from || acc != 0 {
        return None;
    }
    Some(out)
}

fn one_case(s: &str) -> Result<String, String> {
    if s.bytes().any(|c| c.is_ascii_uppercase()) && s.bytes().any(|c| c.is_ascii_lowercase()) {
        return Err("upper and lower case are mixed".into());
    }
    Ok(s.to_ascii_lowercase())
}

// ---------- Bech32 / Bech32m

fn bech32_sum(hrp: &str, data: &[u8]) -> u32 {
    let mut chk = 1u32;
    let head = hrp.bytes().map(|c| c >> 5).chain([0]).chain(hrp.bytes().map(|c| c & 31));
    for v in head.chain(data.iter().copied()) {
        let top = chk >> 25;
        chk = ((chk & 0x01ff_ffff) << 5) ^ u32::from(v);
        for (i, g) in [0x3b6a_57b2, 0x2650_8e6d, 0x1ea1_19fa, 0x3d42_33dd, 0x2a14_62b3].iter().enumerate() {
            if (top >> i) & 1 == 1 {
                chk ^= g;
            }
        }
    }
    chk
}

const fn bech32_constant(version: u8) -> u32 {
    if version == 0 {
        1
    } else {
        0x2bc8_30a3
    }
}

fn segwit_decode(hrp: &str, addr: &str) -> Result<Vec<u8>, String> {
    let a = one_case(addr)?;
    let data = letters(a.strip_prefix(hrp).and_then(|r| r.strip_prefix('1')).ok_or("wrong prefix")?)?;
    if a.len() > 90 || data.len() < 8 {
        return Err("wrong length".into());
    }
    let version = data[0];
    if version > 16 || bech32_sum(hrp, &data) != bech32_constant(version) {
        return Err("wrong checksum: a character is mistyped".into());
    }
    let program = regroup(&data[1..data.len() - 6], 5, 8, false).ok_or("wrong length")?;
    if !(2..=40).contains(&program.len()) || version == 0 && ![20, 32].contains(&program.len()) {
        return Err("wrong length".into());
    }
    let op = if version == 0 { 0 } else { 0x50 + version };
    Ok([&[op, program.len() as u8][..], &program].concat())
}

fn segwit_encode(hrp: &str, version: u8, program: &[u8]) -> Option<String> {
    let mut data = vec![version];
    data.extend(regroup(program, 8, 5, true)?);
    let sum = bech32_sum(hrp, &[&data[..], &[0; 6]].concat()) ^ bech32_constant(version);
    data.extend((0..6).map(|i| ((sum >> (5 * (5 - i))) & 31) as u8));
    Some(format!("{hrp}1{}", data.iter().map(|d| B32[usize::from(*d)] as char).collect::<String>()))
}

// ---------- CashAddr

fn cash_sum(prefix: &str, data: &[u8]) -> u64 {
    let mut c = 1u64;
    for v in prefix.bytes().map(|c| c & 31).chain([0]).chain(data.iter().copied()) {
        let top = c >> 35;
        c = ((c & 0x07_ffff_ffff) << 5) ^ u64::from(v);
        for (i, g) in [0x98_f2bc_8e61, 0x79_b76d_99e2, 0xf3_3e5f_b3c4, 0xae_2eab_e2a8, 0x1e_4f43_e470].iter().enumerate() {
            if (top >> i) & 1 == 1 {
                c ^= g;
            }
        }
    }
    c ^ 1
}

fn cash_decode(prefix: &str, addr: &str) -> Result<Vec<u8>, String> {
    let a = one_case(addr)?;
    let body = match a.split_once(':') {
        Some((p, b)) if p == prefix => b,
        Some((p, _)) => return Err(format!("the prefix is {}, not {prefix}", clean(p))),
        None => &a,
    };
    let data = letters(body)?;
    if data.len() < 9 || cash_sum(prefix, &data) != 0 {
        return Err("wrong checksum: a character is mistyped".into());
    }
    let p = regroup(&data[..data.len() - 8], 5, 8, false).ok_or("wrong length")?;
    match (p[0], &p[1..]) {
        // 2 and 3 are the "token aware" forms of 0 and 1: same script
        (0x00 | 0x10, h) if h.len() == 20 => Ok(p2pkh(h)),
        (0x08 | 0x18, h) if h.len() == 20 => Ok(p2sh(h)),
        (0x0b | 0x1b, h) if h.len() == 32 => Ok([&[0xaa, 0x20][..], h, &[0x87]].concat()),
        _ => Err("unknown address type".into()),
    }
}

fn cash_encode(prefix: &str, kind: u8, hash: &[u8]) -> Option<String> {
    let mut data = regroup(&[&[kind][..], hash].concat(), 8, 5, true)?;
    let sum = cash_sum(prefix, &[&data[..], &[0; 8]].concat());
    data.extend((0..8).map(|i| ((sum >> (5 * (7 - i))) & 31) as u8));
    Some(format!("{prefix}:{}", data.iter().map(|d| B32[usize::from(*d)] as char).collect::<String>()))
}

// ---------- scripts

fn p2pkh(h: &[u8]) -> Vec<u8> {
    [&[0x76, 0xa9, 0x14][..], h, &[0x88, 0xac]].concat()
}
fn p2sh(h: &[u8]) -> Vec<u8> {
    [&[0xa9, 0x14][..], h, &[0x87]].concat()
}

/// The output script that pays this address.
pub fn to_script(coin: &Coin, address: &str) -> Result<Vec<u8>, String> {
    let a = address.trim();
    let low = a.to_ascii_lowercase();
    let wrong = |e: String| format!("{} is not a valid {} address: {e}", clean(a), coin.name);
    if let Some(h) = coin.bech32.filter(|h| low.starts_with(&format!("{h}1"))) {
        return segwit_decode(h, a).map_err(wrong);
    }
    if let Some(p) = coin.cashaddr {
        // CashAddr without the prefix is 42 letters or more; Base58 is never longer than 35
        if a.contains(':') || a.len() > 40 {
            return cash_decode(p, a).map_err(wrong);
        }
    }
    let d = base58_decode(a).map_err(wrong)?;
    match (d[0], &d[1..]) {
        (v, h) if h.len() == 20 && coin.p2pkh.contains(&v) => Ok(p2pkh(h)),
        (v, h) if h.len() == 20 && coin.p2sh.contains(&v) => Ok(p2sh(h)),
        _ => Err(wrong("it belongs to another coin".into())),
    }
}

/// The address an output script pays, if it is one of the usual kinds.
pub fn from_script(coin: &Coin, s: &[u8]) -> Option<String> {
    let (key, h) = match s {
        [0x76, 0xa9, 0x14, h @ .., 0x88, 0xac] if h.len() == 20 => (true, h),
        [0xa9, 0x14, h @ .., 0x87] if h.len() == 20 => (false, h),
        [0xaa, 0x20, h @ .., 0x87] if h.len() == 32 => return cash_encode(coin.cashaddr?, 0x0b, h),
        [0x00, n, p @ ..] if usize::from(*n) == p.len() && [20, 32].contains(&p.len()) => return segwit_encode(coin.bech32?, 0, p),
        [v @ 0x51..=0x60, n, p @ ..] if usize::from(*n) == p.len() && (2..=40).contains(&p.len()) => return segwit_encode(coin.bech32?, v - 0x50, p),
        _ => return None,
    };
    if let Some(p) = coin.cashaddr {
        return cash_encode(p, if key { 0 } else { 8 }, h);
    }
    let version = if key { coin.p2pkh[0] } else { coin.p2sh[0] };
    Some(base58_encode(&[&[version][..], h].concat()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coins::find;

    /// Addresses and scripts seen in real blocks, plus the examples of BIP173, BIP350 and the CashAddr specification.
    #[test]
    fn both_ways() {
        for (coin, a, script) in [
            ("btc", "bc1q68egs68a3arhc8fj92pu920h062sqk9rvyd2ey", "0014d1f28868fd8f477c1d322a83c2a9f77e950058a3"),
            ("btc", "bc1p0xlxvlhemja6c4dqv22uapctqupfhlxm9h8z3k2e72q4k9hcz7vqzk5jj0", "512079be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798"),
            ("btc", "1A1zP1eP5QGefi2DMPTfTL5SLmv7DivfNa", "76a91462e907b15cbf27d5425399ebf6f0fb50ebb88f1888ac"),
            ("bch", "bitcoincash:qpm2qsznhks23z7629mms6s4cwef74vcwvy22gdx6a", "76a91476a04053bda0a88bda5177b86a15c3b29f55987388ac"),
            ("bch", "bitcoincash:ppm2qsznhks23z7629mms6s4cwef74vcwvn0h829pq", "a91476a04053bda0a88bda5177b86a15c3b29f55987387"),
            ("bch2", "bitcoincashii:qrkr7hpwa02newgkmszpur26kumz827vfv4lk0vdk5", "76a914ec3f5c2eebd53cb916dc041e0d5ab73623abcc4b88ac"),
            ("xec", "ecash:qq00atj7rjfk783zqu7p7a0ak2rnf4ygky58ctvv3d", "76a9141efeae5e1c936f1e22073c1f75fdb28734d488b188ac"),
            ("xec", "ecash:prfhcnyqnl5cgrnmlfmms675w93ld7mvvqd0y8lz07", "a914d37c4c809fe9840e7bfa77b86bd47163f6fb6c6087"),
            ("dgb", "dgb1qvayz6xjf6l9suwz8pldya3s8jjj4ayqkjxl0gh", "001467482d1a49d7cb0e38470fda4ec60794a55e9016"),
        ] {
            let c = find(coin).unwrap();
            assert_eq!(hex(&to_script(c, a).unwrap()), script, "{a}");
            if c.cashaddr.is_none() || a.contains(':') {
                assert_eq!(from_script(c, &unhex(script).unwrap()).unwrap(), a);
            }
        }
        // every coin, every kind of script it knows, there and back
        for c in crate::coins::COINS {
            for s in [
                p2pkh(&[7; 20]),
                p2sh(&[9; 20]),
                [&[0xaa, 0x20][..], &[3; 32], &[0x87]].concat(),
                [&[0, 20][..], &[5; 20]].concat(),
                [&[0, 32][..], &[5; 32]].concat(),
                [&[0x51, 32][..], &[6; 32]].concat(),
            ] {
                if let Some(a) = from_script(c, &s) {
                    assert_eq!(to_script(c, &a).unwrap(), s, "{} {a}", c.id);
                }
            }
        }
        // CashAddr without its prefix, in capitals, and "token aware"
        let bch = find("bch").unwrap();
        for a in [
            "qpm2qsznhks23z7629mms6s4cwef74vcwvy22gdx6a",
            "BITCOINCASH:QPM2QSZNHKS23Z7629MMS6S4CWEF74VCWVY22GDX6A",
            "1BpEi6DfDAUFd7GtittLSdBeYJvcoaVggu",
            "bitcoincash:zpm2qsznhks23z7629mms6s4cwef74vcwvrqekrq9w",
        ] {
            assert_eq!(hex(&to_script(bch, a).unwrap()), "76a91476a04053bda0a88bda5177b86a15c3b29f55987388ac", "{a}");
        }
    }

    #[test]
    fn mistakes_are_refused() {
        for (coin, a) in [
            ("btc", "bc1q68egs68a3arhc8fj92pu920h062sqk9rvyd2ez"),
            ("btc", "bc1q68egs68a3arhc8fj92pu920h062sqk9rvyD2ey"),
            ("btc", "1A1zP1eP5QGefi2DMPTfTL5SLmv7DivfNb"),
            ("btc", "ecash:qq00atj7rjfk783zqu7p7a0ak2rnf4ygky58ctvv3d"),
            ("bch", "ecash:qq00atj7rjfk783zqu7p7a0ak2rnf4ygky58ctvv3d"),
            ("bch2", "bitcoincash:qpm2qsznhks23z7629mms6s4cwef74vcwvy22gdx6a"),
            ("ltc", "D7ikPYGEvyGkRnV6S69GYHveQvMMMze6MH"),
            ("doge", "ltc1qmy7tcn8vg4u8ww05cktf8337jkz9z0p2a9xw7t"),
            ("btc", ""),
            ("btc", "bc1"),
            ("btc", "è"),
            // BIP350: the right letters with the checksum of the other version
            ("btc", "bc1p0xlxvlhemja6c4dqv22uapctqupfhlxm9h8z3k2e72q4k9hcz7vqh2y7hd"),
        ] {
            assert!(to_script(find(coin).unwrap(), a).is_err(), "{coin} {a}");
        }
    }
}
