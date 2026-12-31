//! The verdict: how much of the block goes to your address, and is it what was promised?
use crate::address::{from_script, hex, unhex};
use crate::coinbase::{height, Coinbase};
use crate::coins::Coin;

pub struct Line {
    pub value: u64,
    pub percent: f64,
    pub to: String,
    pub role: String,
}

pub struct Verdict {
    /// Your share is all there.
    pub paid: bool,
    pub text: String,
    /// Things that are wrong whoever gets the money.
    pub warnings: Vec<String>,
    pub total: u64,
    pub yours: u64,
    pub lines: Vec<Line>,
}

/// No coin here will ever have more than this many units in one block (21 million times 100 million).
const MOST: u64 = 2_100_000_000_000_000;

fn percent(a: u64, b: u64) -> f64 {
    if b == 0 {
        0.0
    } else {
        a as f64 * 100.0 / b as f64
    }
}

/// 1 BTC = 100,000,000 units; 1 XEC = 100.
pub fn amount(coin: &Coin, v: u64) -> String {
    let (unit, digits) = if coin.id == "xec" { (100, 2) } else { (100_000_000, 8) };
    format!("{}.{:0digits$} {}", v / unit, v % unit, coin.id.to_ascii_uppercase())
}

/// `mine`: the script of your address. `fee`: what the pool says it keeps, in percent.
pub fn check(coin: &Coin, cb: &Coinbase, mine: Option<&[u8]>, fee: f64) -> Verdict {
    let mut warnings = Vec::new();
    let sum = cb.outputs.iter().try_fold(0u64, |a, o| a.checked_add(o.value)).filter(|t| *t <= MOST);
    let total = sum.unwrap_or(0);
    if sum.is_none() {
        warnings.push("the amounts are impossible: the network would reject this block".into());
    } else if total < height(&cb.scriptsig).map_or(0, |h| coin.least(h)) {
        warnings.push(format!(
            "the block hands out less than its {} of new coins: the rest would be lost",
            amount(coin, height(&cb.scriptsig).map_or(0, |h| coin.least(h)))
        ));
    }
    let mut roles: Vec<Option<String>> = vec![None; cb.outputs.len()];
    for (o, r) in cb.outputs.iter().zip(&mut roles) {
        if o.value == 0 {
            *r = Some("no money, block data".into());
        } else if mine == Some(&o.script[..]) {
            *r = Some("YOU".into());
        }
    }
    // what the network takes before anyone: it is not the pool's choice
    let mut network = 0;
    for (name, share, script) in coin.protocol {
        let expected = (total as f64 * share / 100.0) as u64;
        let script = script.and_then(|s| unhex(s).ok());
        let found = (0..cb.outputs.len()).find(|i| {
            let o = &cb.outputs[*i];
            roles[*i].is_none() && script.as_ref().map_or(true, |s| *s == o.script) && o.value.abs_diff(expected) <= total / 10_000 + 2
        });
        match found {
            Some(i) => {
                if script.is_none() && cb.outputs.iter().filter(|o| o.script == cb.outputs[i].script).count() > 1 {
                    warnings.push(format!("the {name} goes to an address that is paid twice: the pool may be keeping it"));
                }
                network += cb.outputs[i].value;
                roles[i] = Some((*name).into());
            }
            None => warnings.push(format!("no output for the {name}: the network would reject this block")),
        }
    }
    let shared = total.saturating_sub(network);
    let yours = cb.outputs.iter().zip(&roles).filter(|(_, r)| r.as_deref() == Some("YOU")).fold(0u64, |a, (o, _)| a.saturating_add(o.value)).min(shared);
    let others = shared - yours;
    // rounding can move a few of the smallest units, never more
    let allowed = (shared as f64 * fee / 100.0).ceil() as u64 + 2;
    let paid = yours > 0 && others <= allowed;
    let after = if network > 0 { " of what is left after the network's own outputs" } else { "" };
    let text = match (mine, yours) {
        (None, _) => "No address given: this only shows who gets paid.".into(),
        (_, 0) => "NOT PAID: your address gets nothing from this block.".into(),
        _ if paid && !warnings.is_empty() => {
            format!("{:.2}%{after} would go to your address, but this block has a problem: see the warning.", percent(yours, shared))
        }
        _ if paid => format!("PAID: {:.2}%{after} goes to your address.", percent(yours, shared)),
        _ => format!(
            "LESS THAN PROMISED: your address gets {:.2}%{after}, others get {:.2}% instead of {fee}%.",
            percent(yours, shared),
            percent(others, shared)
        ),
    };
    let lines = cb
        .outputs
        .iter()
        .zip(roles)
        .map(|(o, r)| Line {
            value: o.value,
            percent: percent(o.value, total),
            to: from_script(coin, &o.script).unwrap_or_else(|| {
                let h = hex(&o.script);
                if h.len() > 80 {
                    format!("script {}...", &h[..80])
                } else {
                    format!("script {h}")
                }
            }),
            role: r.unwrap_or_else(|| {
                if mine.is_none() {
                    String::new()
                } else if paid {
                    "the pool's fee".into()
                } else {
                    "NOT you".into()
                }
            }),
        })
        .collect();
    Verdict { paid, text, warnings, total, yours, lines }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coinbase::Output;
    use crate::coins::find;

    const BTC: &str = "0014d1f28868fd8f477c1d322a83c2a9f77e950058a3";
    const POOL: &str = "76a914673f23b3b0e19c20dd5c70a4e247dd9207b186ae88ac";
    const DATA: &str = "6a24aa21a9ed00a5ac75ac781ad25418ba160583a98759b325df82502752ce280ac6a6e46842";
    const XEC: &str = "76a9141efeae5e1c936f1e22073c1f75fdb28734d488b188ac";
    const FUND: &str = "a914d37c4c809fe9840e7bfa77b86bd47163f6fb6c6087";
    const STAKING: &str = "76a9140ba841d40bf2961521665124b8376a57e66f2fd588ac";

    fn run(coin: &str, outputs: &[(u64, &str)], mine: &str, fee: f64) -> Verdict {
        let cb = Coinbase { scriptsig: vec![], outputs: outputs.iter().map(|(v, s)| Output { value: *v, script: unhex(s).unwrap() }).collect() };
        check(find(coin).unwrap(), &cb, Some(&unhex(mine).unwrap()), fee)
    }

    #[test]
    fn real_amounts() {
        // a Bitcoin job of 10 December 2026
        let v = run("btc", &[(316_372_946, BTC), (3_195_686, POOL), (0, DATA)], BTC, 1.0);
        assert!(v.paid && v.warnings.is_empty(), "{}", v.text);
        assert_eq!(v.text, "PAID: 99.00% goes to your address.");
        assert_eq!((v.lines[0].role.as_str(), v.lines[1].role.as_str(), v.lines[2].role.as_str()), ("YOU", "the pool's fee", "no money, block data"));
        // eCash: the network takes 42% first, whoever finds the block
        let xec = [(179_444_575, XEC), (1_812_571, POOL), (100_003_942, FUND), (31_251_231, STAKING)];
        let v = run("xec", &xec, XEC, 1.0);
        assert!(v.paid && v.warnings.is_empty(), "{} {:?}", v.text, v.warnings);
        assert_eq!(amount(find("xec").unwrap(), v.yours), "1794445.75 XEC");
        assert!(!run("xec", &xec[..3], XEC, 1.0).warnings.is_empty());
    }

    #[test]
    fn money_that_goes_elsewhere() {
        // nothing for you
        let v = run("btc", &[(316_372_946, POOL), (3_195_686, POOL)], BTC, 1.0);
        assert!(!v.paid && v.text.starts_with("NOT PAID"));
        // shares the wrong way round: 2% to the miner, 98% to the pool
        let v = run("bch", &[(6_256_035, BTC), (306_545_740, POOL)], BTC, 1.0);
        assert!(!v.paid && v.text.starts_with("LESS THAN PROMISED: your address gets 2.00%"), "{}", v.text);
        // twice the fee, and a small third output
        assert!(!run("btc", &[(98, BTC), (2, POOL)].map(|(v, s)| (v * 1_000_000, s)), BTC, 1.0).paid);
        assert!(!run("btc", &[(990_000, BTC), (10_000, POOL), (50, DATA)], BTC, 1.0).paid);
        // the fee you were told is the one that counts
        assert!(run("btc", &[(98_000_000, BTC), (2_000_000, POOL)], BTC, 2.0).paid);
        // an empty block pays nobody
        assert!(!run("btc", &[(0, DATA)], BTC, 1.0).paid);
    }
}
