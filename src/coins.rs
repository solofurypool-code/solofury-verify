//! What differs from coin to coin: ports, address formats, and the outputs the network itself requires.

pub struct Coin {
    pub id: &'static str,
    pub name: &'static str,
    /// Plain Stratum V1 port on SoloFury.
    pub port: u16,
    /// Bech32 prefix, if the coin has SegWit addresses.
    pub bech32: Option<&'static str>,
    /// CashAddr prefix, if the coin uses it.
    pub cashaddr: Option<&'static str>,
    /// Base58 version bytes for "pay to key" and "pay to script". The first one is used to write addresses.
    pub p2pkh: &'static [u8],
    pub p2sh: &'static [u8],
    /// The new coins of a block at height 0 and how often they halve. (0, 0): not checked here.
    pub subsidy: (u64, u64),
    /// Outputs every pool must include or the network rejects the block: name, share of the whole reward, script if fixed.
    pub protocol: &'static [(&'static str, f64, Option<&'static str>)],
}

/// Bitcoin Cash is written with a tenth of its subsidy: from May 2027 its blocks are due every minute and carry a tenth each.
pub const COINS: &[Coin] = &[
    Coin {
        id: "btc",
        name: "Bitcoin",
        port: 6060,
        bech32: Some("bc"),
        cashaddr: None,
        p2pkh: &[0x00],
        p2sh: &[0x05],
        subsidy: (5_000_000_000, 210_000),
        protocol: &[],
    },
    Coin {
        id: "bch",
        name: "Bitcoin Cash",
        port: 7070,
        bech32: None,
        cashaddr: Some("bitcoincash"),
        p2pkh: &[0x00],
        p2sh: &[0x05],
        subsidy: (500_000_000, 210_000),
        protocol: &[],
    },
    Coin {
        id: "bc2",
        name: "Bitcoin II",
        port: 8080,
        bech32: Some("bc"),
        cashaddr: None,
        p2pkh: &[0x00],
        p2sh: &[0x05],
        subsidy: (5_000_000_000, 210_000),
        protocol: &[],
    },
    Coin {
        id: "bch2",
        name: "Bitcoin Cash II",
        port: 8585,
        bech32: None,
        cashaddr: Some("bitcoincashii"),
        p2pkh: &[0x00],
        p2sh: &[0x05],
        subsidy: (5_000_000_000, 210_000),
        protocol: &[],
    },
    Coin {
        id: "xec",
        name: "eCash",
        port: 9090,
        bech32: None,
        cashaddr: Some("ecash"),
        p2pkh: &[0x00],
        p2sh: &[0x05],
        // the staking winner changes at every block, so its script cannot be written here
        subsidy: (5_000_000_000, 210_000),
        protocol: &[
            ("eCash miner fund (network rule)", 32.0, Some("a914d37c4c809fe9840e7bfa77b86bd47163f6fb6c6087")),
            ("eCash staking reward (network rule, who receives it is not checked here)", 10.0, None),
        ],
    },
    Coin { id: "dgb", name: "DigiByte", port: 5050, bech32: Some("dgb"), cashaddr: None, p2pkh: &[0x1e], p2sh: &[0x3f, 0x05], subsidy: (0, 0), protocol: &[] },
    Coin {
        id: "ltc",
        name: "Litecoin",
        port: 6070,
        bech32: Some("ltc"),
        cashaddr: None,
        p2pkh: &[0x30],
        p2sh: &[0x32, 0x05],
        subsidy: (5_000_000_000, 840_000),
        protocol: &[],
    },
    Coin {
        id: "doge",
        name: "Dogecoin",
        port: 6070,
        bech32: None,
        cashaddr: None,
        p2pkh: &[0x1e],
        p2sh: &[0x16],
        subsidy: (1_000_000_000_000, 0),
        protocol: &[],
    },
];

impl Coin {
    /// The least a block at this height can be worth: its new coins, without the fees.
    pub fn least(&self, height: u64) -> u64 {
        match self.subsidy {
            (s, 0) => s,
            (s, every) => s.checked_shr(u32::try_from(height / every).unwrap_or(64)).unwrap_or(0),
        }
    }
}

pub fn find(id: &str) -> Option<&'static Coin> {
    COINS.iter().find(|c| c.id == id.to_ascii_lowercase())
}

/// SoloFury locations. The United States server has no prefix.
pub const SERVERS: &[(&str, &str)] = &[
    ("us", "United States"),
    ("eu", "Germany"),
    ("asia", "Singapore"),
    ("lat", "Brazil"),
    ("pnw", "Seattle"),
    ("tx", "Dallas"),
    ("mia", "Miami"),
    ("uk", "London"),
    ("jp", "Tokyo"),
    ("cn", "Hong Kong"),
    ("au", "Sydney"),
    ("gulf", "Fujairah"),
];

pub fn host(server: &str, coin: &Coin) -> String {
    // Dogecoin is mined together with Litecoin, on the same port
    let coin = if coin.id == "doge" { "ltc" } else { coin.id };
    if server == "us" {
        format!("{coin}.solofury.com")
    } else {
        format!("{server}-{coin}.solofury.com")
    }
}
