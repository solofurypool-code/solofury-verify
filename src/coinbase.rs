//! The coinbase: the first transaction of a block, the one that creates the reward and says who gets it.
//! Also the proof that ties a Dogecoin block to the Litecoin job it is mined with.
use crate::address::sha256d;

#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub value: u64,
    pub script: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Coinbase {
    pub scriptsig: Vec<u8>,
    pub outputs: Vec<Output>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if n > self.0.len() {
            return Err("the transaction is cut short".into());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn number(&mut self, bytes: usize) -> Result<u64, String> {
        Ok(self.take(bytes)?.iter().rev().fold(0, |a, b| (a << 8) | u64::from(*b)))
    }
    fn varint(&mut self) -> Result<usize, String> {
        let n = match self.number(1)? {
            0xfd => self.number(2)?,
            0xfe => self.number(4)?,
            0xff => self.number(8)?,
            n => n,
        };
        usize::try_from(n).map_err(|_| "impossible length".into())
    }
}

/// Reads the coinbase of a job. Miners hash it without the SegWit part: with it, the block would be worth nothing.
pub fn parse_job(raw: &[u8]) -> Result<Coinbase, String> {
    if raw.get(4..6) == Some(&[0, 1]) {
        return Err("the job is malformed: a block found with it would be rejected".into());
    }
    parse(raw)
}

/// Reads a raw coinbase transaction, with or without the SegWit part.
pub fn parse(raw: &[u8]) -> Result<Coinbase, String> {
    let mut r = Reader(raw);
    r.take(4)?;
    let segwit = r.0.starts_with(&[0, 1]);
    if segwit {
        r.take(2)?;
    }
    if r.varint()? != 1 {
        return Err("a coinbase has exactly one input".into());
    }
    let input = r.take(36)?;
    if input[..32] != [0; 32] || input[32..] != [0xff; 4] {
        return Err("this transaction is not a coinbase".into());
    }
    let n = r.varint()?;
    if !(2..=100).contains(&n) {
        return Err("the coinbase breaks the network's rules: a block found with it would be rejected".into());
    }
    let scriptsig = r.take(n)?.to_vec();
    r.take(4)?;
    let count = r.varint()?;
    let mut outputs = Vec::new();
    for _ in 0..count {
        let value = r.number(8)?;
        let n = r.varint()?;
        outputs.push(Output { value, script: r.take(n)?.to_vec() });
    }
    if segwit {
        for _ in 0..r.varint()? {
            let n = r.varint()?;
            r.take(n)?;
        }
    }
    r.take(4)?;
    if !r.0.is_empty() {
        return Err("there are extra bytes after the transaction".into());
    }
    Ok(Coinbase { scriptsig, outputs })
}

/// The block height, written at the start of the coinbase (BIP34).
pub fn height(scriptsig: &[u8]) -> Option<u64> {
    let n = usize::from(*scriptsig.first()?);
    if !(1..=4).contains(&n) {
        return None;
    }
    Some(scriptsig.get(1..=n)?.iter().rev().fold(0, |a, b| (a << 8) | u64::from(*b)))
}

/// Text the pool left in the coinbase.
pub fn text(scriptsig: &[u8]) -> Vec<String> {
    scriptsig.split(|b| !(0x20..0x7f).contains(b)).filter(|w| w.len() >= 6).map(|w| String::from_utf8_lossy(w).trim().to_string()).collect()
}

/// The Dogecoin block hash carried by a Litecoin job: `fabe6d6d` and 32 bytes. `None` means the job carries no Dogecoin block.
pub fn merged_hash(scriptsig: &[u8]) -> Result<Option<[u8; 32]>, String> {
    let at: Vec<usize> = scriptsig.windows(4).enumerate().filter(|(_, w)| *w == [0xfa, 0xbe, 0x6d, 0x6d]).map(|(i, _)| i + 4).collect();
    let i = match at[..] {
        [] => return Ok(None),
        [i] => i,
        _ => return Err("the merged mining mark appears more than once: Dogecoin would reject the block".into()),
    };
    let tail = scriptsig.get(i..i + 40).ok_or("the merged mining mark is cut short")?;
    if tail[32..36] != [1, 0, 0, 0] {
        return Err("the job carries more than one other coin: this program cannot follow it".into());
    }
    let mut h = [0; 32];
    h.copy_from_slice(&tail[..32]);
    Ok(Some(h))
}

/// Dogecoin also accepts the hash without the mark, if it starts within the first 20 bytes and is followed by the size of a
/// tree (a power of two) and a number. A pool could use that to mine Dogecoin for itself and tell you there is none.
/// `a` and `b` are the same coinbase with two different miner numbers: a hash cannot change with them.
pub fn unmarked(a: &[u8], b: &[u8]) -> bool {
    (0..=20).any(|i| match (a.get(i..i + 40), b.get(i..i + 40)) {
        (Some(x), Some(y)) => x[..36] == y[..36] && u32::from_le_bytes([x[32], x[33], x[34], x[35]]).is_power_of_two(),
        _ => false,
    })
}

/// The pieces behind that hash, as the pool sends them.
pub struct MergedProof {
    pub header: Vec<u8>,
    pub coinbase: Vec<u8>,
    pub branch: Vec<Vec<u8>>,
}

/// Redoes the arithmetic from the Dogecoin coinbase up to the hash inside the Litecoin job. If it matches, that coinbase is
/// the one your work would confirm: the pool cannot show one and mine another.
pub fn follow(committed: &[u8; 32], p: &MergedProof) -> Result<Coinbase, String> {
    if p.header.len() != 80 || p.branch.len() > 32 || p.branch.iter().any(|b| b.len() != 32) {
        return Err("the Dogecoin proof is malformed".into());
    }
    let mut hash = sha256d(&p.header);
    hash.reverse();
    if hash != *committed {
        return Err("the Dogecoin block shown is not the one inside your Litecoin job".into());
    }
    // 64 bytes could be an inner node of the tree dressed up as a transaction
    let root = p.branch.iter().fold(sha256d(&p.coinbase), |a, b| sha256d(&[&a[..], b].concat()));
    if p.header[36..68] != root || p.coinbase.len() == 64 {
        return Err("the Dogecoin coinbase shown is not in that block".into());
    }
    let version = u32::from_le_bytes([p.header[0], p.header[1], p.header[2], p.header[3]]);
    if version >> 16 != 98 || version & 0x100 == 0 {
        return Err("the header shown is not a merged-mined Dogecoin block".into());
    }
    parse_job(&p.coinbase)
}
