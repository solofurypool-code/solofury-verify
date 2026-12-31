//! solofury-verify: who would this block pay?
//!
//! It connects to the pool like a miner, with your address, and takes a piece of work. Inside the work there is the coinbase,
//! the transaction that hands out the reward: your machine is hashing exactly that. The program reads it and tells you where
//! the money goes. It sends no shares, asks for no keys, writes no files, and talks only to the pool you name.
mod address;
mod check;
mod coinbase;
mod coins;
mod stratum;

use address::{clean, hex, to_script, unhex};
use check::{amount, check, Verdict};
use coinbase::{follow, height, parse, text, Coinbase};
use coins::{find, host, Coin, COINS, SERVERS};
use serde_json::{json, Value};
use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;
use stratum::{Job, Login, Merged, Session};

const HELP: &str = "solofury-verify - see who a block would pay, before it is found

  solofury-verify COIN ADDRESS [options]        ask the pool for work and read who it pays
  solofury-verify decode COIN HEX [ADDRESS]     read a raw coinbase you already have (from your node or an explorer)

  COIN      btc bch bc2 bch2 xec dgb ltc doge
  ADDRESS   the payout address your miner uses

Options
  --server NAME     us eu asia lat pnw tx mia uk jp cn au gulf (default: us)
  --doge ADDRESS    with ltc: your Dogecoin address, for the second coin
  --ltc ADDRESS     with doge: your Litecoin address
  --watch           stay connected, check every new job, stop at the first that does not pay you
  --raw             also print the raw coinbase, to decode it with your own node
  --json            print the result as JSON
  --worker NAME     worker name (default: verify)
  --agent NAME      the miner name shown to the pool (default: solofury-verify/VERSION)

Any other pool that pays you directly in the coinbase (the fee is everything that does not go to you)
  --host NAME --port NUMBER --fee PERCENT       for example: --host pool.example --port 3333 --fee 2

Exit code: 0 your address is paid as promised, 1 it is not, 2 the check could not be done.";

struct Options {
    words: Vec<String>,
    server: String,
    host: Option<String>,
    port: Option<u16>,
    fee: Option<f64>,
    doge: Option<String>,
    ltc: Option<String>,
    worker: String,
    agent: String,
    watch: bool,
    raw: bool,
    json: bool,
}

fn options() -> Result<Options, String> {
    let mut o = Options {
        words: vec![],
        server: "us".into(),
        host: None,
        port: None,
        fee: None,
        doge: None,
        ltc: None,
        worker: "verify".into(),
        agent: concat!("solofury-verify/", env!("CARGO_PKG_VERSION")).into(),
        watch: false,
        raw: false,
        json: false,
    };
    let words =
        std::env::args_os().skip(1).map(|a| a.into_string().map_err(|_| "one of the words typed cannot be read".to_string())).collect::<Result<Vec<_>, _>>()?;
    let mut a = words.into_iter();
    while let Some(x) = a.next() {
        let mut value = || a.next().ok_or(format!("{x} needs a value"));
        match x.as_str() {
            "--server" => o.server = value()?.to_ascii_lowercase(),
            "--host" => o.host = Some(value()?),
            "--port" => o.port = Some(value()?.parse().map_err(|_| "--port needs a number from 1 to 65535")?),
            "--fee" => {
                o.fee =
                    Some(value()?.trim_end_matches('%').parse().ok().filter(|f| (0.0..100.0).contains(f)).ok_or("--fee needs a percentage, for example 1.5")?)
            }
            "--doge" => o.doge = Some(value()?),
            "--ltc" => o.ltc = Some(value()?),
            "--worker" => o.worker = value()?,
            "--agent" => o.agent = value()?,
            "--watch" => o.watch = true,
            "--raw" => o.raw = true,
            "--json" => o.json = true,
            "--help" | "-h" | "--version" | "-V" => {
                o.words = if x == "--help" || x == "-h" { vec![] } else { vec!["version".into()] };
                break;
            }
            _ if x.starts_with("--") => return Err(format!("unknown option {}", clean(&x))),
            _ => o.words.push(x),
        }
    }
    Ok(o)
}

/// Prints. If nobody is reading any more (`| head`) the answer was not given, and the exit code says so.
fn say(s: &str) {
    if writeln!(std::io::stdout(), "{s}").is_err() {
        std::process::exit(2);
    }
}

/// Outputs printed on screen: a shared block can have more than a hundred.
const MANY: usize = 150;

/// One coin of one job, already judged.
struct Part {
    coin: &'static Coin,
    address: Option<String>,
    raw: Vec<u8>,
    coinbase: Coinbase,
    verdict: Verdict,
    /// This is the coin you asked about, or one you gave an address for: a bad verdict counts.
    counts: bool,
}

impl Part {
    fn new(coin: &'static Coin, raw: Vec<u8>, coinbase: Coinbase, mine: &Option<(String, Vec<u8>)>, fee: f64) -> Part {
        let verdict = check(coin, &coinbase, mine.as_ref().map(|m| &m.1[..]), fee);
        Part { coin, address: mine.as_ref().map(|m| m.0.clone()), raw, coinbase, verdict, counts: mine.is_some() }
    }
    fn good(&self) -> bool {
        !self.counts || self.verdict.paid && self.verdict.warnings.is_empty()
    }
    fn print(&self, raw: bool) {
        let (c, v) = (self.coin, &self.verdict);
        say(&format!("\n{} block {}: {} in total", c.name, height(&self.coinbase.scriptsig).map_or("?".into(), |h| h.to_string()), amount(c, v.total)));
        for l in v.lines.iter().take(MANY) {
            say(&format!(
                "  {:>24}  {:>6.2}%  {}{}",
                amount(c, l.value),
                l.percent,
                l.to,
                if l.role.is_empty() { String::new() } else { format!("  <- {}", l.role) }
            ));
        }
        if v.lines.len() > MANY {
            say(&format!("  ... and {} more outputs, all counted (see them with --json)", v.lines.len() - MANY));
        }
        let t = text(&self.coinbase.scriptsig);
        if !t.is_empty() {
            say(&format!("  signed: {}", t.join(" ")));
        }
        for w in &v.warnings {
            say(&format!("  WARNING: {w}"));
        }
        say(&format!("  {}", v.text));
        if raw {
            say(&format!("  raw coinbase: {}", hex(&self.raw)));
        }
    }
    fn json(&self) -> Value {
        let v = &self.verdict;
        json!({"coin": self.coin.id, "height": height(&self.coinbase.scriptsig), "address": self.address, "ok": self.good(), "paid": self.counts.then_some(v.paid), "total": v.total, "yours": v.yours,
            "outputs": v.lines.iter().map(|l| json!({"value": l.value, "percent": l.percent, "to": l.to, "role": l.role})).collect::<Vec<_>>(), "warnings": v.warnings, "verdict": v.text, "coinbase": hex(&self.raw)})
    }
}

fn decode(o: &Options) -> Result<bool, String> {
    let [_, coin, raw, rest @ ..] = &o.words[..] else { return Err("decode needs a coin and the raw coinbase".into()) };
    let coin = find(coin).ok_or_else(|| format!("unknown coin {}", clean(coin)))?;
    let raw = unhex(raw)?;
    let mine = rest.first().map(|a| Ok::<_, String>((a.clone(), to_script(coin, a)?))).transpose()?;
    let p = Part::new(coin, raw.clone(), parse(&raw)?, &mine, o.fee.unwrap_or(1.0));
    if o.json {
        say(&p.json().to_string())
    } else {
        p.print(false)
    }
    Ok(p.good())
}

fn ask(o: &Options) -> Result<bool, String> {
    let [coin, address] = &o.words[..] else { return Err("give a coin and an address, or --help".into()) };
    let coin = find(coin).ok_or_else(|| format!("unknown coin {}: choose among {}", clean(coin), COINS.iter().map(|c| c.id).collect::<Vec<_>>().join(" ")))?;
    let other_pool = o.host.is_some();
    if other_pool && (o.port.is_none() || o.fee.is_none()) {
        return Err("with --host you also need --port and --fee (what that pool says it keeps)".into());
    }
    if !other_pool && !SERVERS.iter().any(|s| s.0 == o.server) {
        return Err(format!(
            "unknown server {}: choose among {}",
            o.server,
            SERVERS.iter().map(|s| format!("{} ({})", s.0, s.1)).collect::<Vec<_>>().join(", ")
        ));
    }
    if !other_pool && o.server == "lat" && coin.id == "dgb" {
        return Err("DigiByte is not mined on the Brazil server: choose another one".into());
    }
    let own = |c: &'static Coin, a: &str| Ok::<_, String>((a.to_string(), to_script(c, a)?));
    let (ltc, doge) = (find("ltc").ok_or("ltc")?, find("doge").ok_or("doge")?);
    // Litecoin and Dogecoin are mined together: one job, two blocks, two addresses
    let pair = coin.id == "doge" || coin.id == "ltc" && (!other_pool || o.doge.is_some());
    let (first, second) = match coin.id {
        "ltc" => (Some(own(ltc, address)?), o.doge.as_deref().map(|a| own(doge, a)).transpose()?),
        "doge" => (o.ltc.as_deref().map(|a| own(ltc, a)).transpose()?, Some(own(doge, address)?)),
        _ => (Some(own(coin, address)?), None),
    };
    let parent = if pair { ltc } else { coin };
    let user = format!("{}.{}", first.as_ref().or(second.as_ref()).map_or("", |m| &m.0), o.worker);
    let password = match (&first, &second) {
        (Some(_), Some(d)) => format!("doge={}", d.0),
        _ => "x".into(),
    };
    let (name, port, fee) = (o.host.clone().unwrap_or_else(|| host(&o.server, coin)), o.port.unwrap_or(coin.port), o.fee.unwrap_or(1.0));
    let login = Login { user: &user, password: &password, agent: &o.agent };
    let mut s = Session::open(&name, port, &login)?;
    if !o.json {
        say(&format!("Connected to {name}:{port} as {}. No shares are sent.", clean(&user)));
    }
    let mut seen: Option<String> = None;
    loop {
        let (job, merged) = match next(&mut s, pair) {
            // a pool restarts now and then: whoever watches wants to go on watching
            Err(e) if o.watch && seen.is_some() => {
                eprintln!("{e}. Trying again in 15 seconds.");
                std::thread::sleep(Duration::from_secs(15));
                match Session::open(&name, port, &login) {
                    Ok(new) => s = new,
                    Err(e) => eprintln!("{e}"),
                }
                continue;
            }
            x => x?,
        };
        let mut parts = vec![Part::new(parent, job.raw.clone(), job.coinbase.clone(), &first, fee)];
        let mut notes = Vec::new();
        match (job.merged, merged) {
            (Some(h), Some(Merged::Proof(p))) => {
                let cb = follow(&h, &p)?;
                parts.push(Part::new(doge, p.coinbase, cb, &second, fee));
            }
            (None, Some(Merged::None)) => notes.push("This job carries no Dogecoin block right now, and the pool says so.".to_string()),
            (Some(_), Some(Merged::None)) => return Err("the job carries a Dogecoin block but the pool says it does not".into()),
            (None, Some(Merged::Proof(_))) => return Err("the pool shows a Dogecoin block that is not in the job".into()),
            // while watching, a job can be replaced before the pool is asked about it: the next one will tell
            (_, Some(Merged::Unknown(_))) if o.watch && s.replaced() => {
                notes.push("The Dogecoin block of this job was not checked: a newer job took its place.".into())
            }
            (_, Some(Merged::Unknown(e))) => return Err(e),
            (Some(_), None) => notes.push("This work also carries another coin's block. This program cannot see who gets that one here.".into()),
            (None, None) => {}
        }
        let good = parts.iter().all(Part::good);
        // a job made before the login was confirmed counts only if it is already yours
        if job.early && (!good || second.is_some() && parts.len() == 1) {
            continue;
        }
        if pair {
            if first.is_none() && parts.len() == 1 {
                if o.watch {
                    continue;
                }
                return Err("this job carries no Dogecoin block right now: try again in a minute".into());
            }
            if first.is_none() {
                notes.push("You gave no Litecoin address, so the Litecoin block goes to the pool. Add one with --ltc.".into());
            } else if second.is_none() {
                notes.push("You gave no Dogecoin address, so the Dogecoin block goes to the pool. Add one with --doge.".into());
            }
        }
        if o.json {
            say(&json!({"host": name, "port": port, "user": user, "job": job.id, "previous_block": job.previous, "ok": good, "blocks": parts.iter().map(Part::json).collect::<Vec<_>>(), "notes": notes}).to_string());
        } else if seen.is_none() || !good {
            say(&format!("Job {} builds on block {}", job.id, job.previous));
            parts.iter().for_each(|p| p.print(o.raw));
            notes.iter().for_each(|n| say(&format!("\n{n}")));
        } else if seen.as_ref() != Some(&job.previous) {
            let each = parts.iter().filter(|p| p.counts).map(|p| format!("{} {}", p.coin.id.to_ascii_uppercase(), p.verdict.text)).collect::<Vec<_>>();
            say(&format!("Block {}: {}", height(&job.coinbase.scriptsig).unwrap_or(0), each.join("  ")));
        }
        seen = Some(job.previous);
        // watching stops at the first job that does not pay you: the exit code can start an alarm
        if !o.watch || !good {
            return Ok(good);
        }
    }
}

/// The next job, with what the pool says about Dogecoin if it was asked for.
fn next(s: &mut Session, pair: bool) -> Result<(Job, Option<Merged>), String> {
    let job = s.job(Duration::from_secs(90))?;
    let merged = if pair { Some(s.merged(&job)?) } else { None };
    Ok((job, merged))
}

fn main() -> ExitCode {
    let done = options().and_then(|o| match o.words.first().map(String::as_str) {
        None | Some("help") => {
            say(&HELP.replace("VERSION", env!("CARGO_PKG_VERSION")));
            Ok(true)
        }
        Some("version") => {
            say(concat!("solofury-verify ", env!("CARGO_PKG_VERSION")));
            Ok(true)
        }
        Some("decode") => decode(&o),
        _ => ask(&o),
    });
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("Could not check: {e}");
            ExitCode::from(2)
        }
    }
}
