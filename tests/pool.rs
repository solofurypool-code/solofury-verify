//! The whole program against a pretend pool: honest, dishonest, and broken in different ways.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::Command;

const BTC: &str = "bc1q68egs68a3arhc8fj92pu920h062sqk9rvyd2ey";
const BTC_SCRIPT: &str = "0014d1f28868fd8f477c1d322a83c2a9f77e950058a3";
const LTC: &str = "ltc1qmy7tcn8vg4u8ww05cktf8337jkz9z0p2a9xw7t";
const LTC_SCRIPT: &str = "0014d93cbc4cec45787739f4c59693c63e9584513c2a";
const DOGE_SCRIPT: &str = "76a9141c4d92d942806b3f9f6964c415f46ace3286452d88ac";
const DOGE: &str = "D7ikPYGEvyGkRnV6S69GYHveQvMMMze6MH";
const POOL_SCRIPT: &str = "76a914673f23b3b0e19c20dd5c70a4e247dd9207b186ae88ac";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}
fn sha256d(b: &[u8]) -> Vec<u8> {
    Sha256::digest(Sha256::digest(b)).to_vec()
}

/// The two halves of a coinbase, with room for 4 + 8 bytes in between.
fn halves(height: u32, mark: &[u8], outputs: &[(u64, &str)]) -> (Vec<u8>, Vec<u8>) {
    let mut a = vec![1, 0, 0, 0, 1];
    a.extend([0; 32]);
    a.extend([0xff; 4]);
    a.push((4 + mark.len() + 12 + 8) as u8);
    a.push(3);
    a.extend(&height.to_le_bytes()[..3]);
    a.extend(mark);
    let mut b = b"SoloFury".to_vec();
    b.extend([0xff; 4]);
    b.push(outputs.len() as u8);
    for (v, s) in outputs {
        let s = unhex(s);
        b.extend(v.to_le_bytes());
        b.push(s.len() as u8);
        b.extend(s);
    }
    b.extend([0; 4]);
    (a, b)
}

/// Serves one connection. `job`: the halves. `proof`: the answer about Dogecoin.
fn pool(job: (Vec<u8>, Vec<u8>), accept: bool, proof: Option<Value>) -> u16 {
    pool_with(vec![Say::Job(job)], false, accept, proof)
}

/// What the pool sends after the login, one after the other.
enum Say {
    Job((Vec<u8>, Vec<u8>)),
    Other(Value),
}

/// `first`: it sends the first job just before it confirms the login, as ckpool does.
fn pool_with(says: Vec<Say>, first: bool, accept: bool, proof: Option<Value>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut lines = BufReader::new(s.try_clone().unwrap()).lines();
        let previous: String = (0..8).map(|i| format!("{i:08x}")).collect();
        let notify = |id: &str, j: &(Vec<u8>, Vec<u8>)| json!({"id": null, "method": "mining.notify", "params": [id, previous, hex(&j.0), hex(&j.1), [], "20000000", "1700ffff", "6954a000", true]});
        while let Some(Ok(l)) = lines.next() {
            let m: Value = serde_json::from_str(&l).unwrap();
            let mut answer = |v: Value| writeln!(s, "{v}").unwrap();
            match m["method"].as_str().unwrap() {
                "mining.subscribe" => {
                    assert_eq!(m["params"][0], "cgminer/4.12.0");
                    answer(json!({"id": m["id"], "result": [[["mining.notify", "1"]], "0a0b0c0d", 8], "error": null}));
                    // a job sent before the login pays nobody in particular: it must be ignored
                    answer(notify("early", &halves(1, &[], &[(100, POOL_SCRIPT)])));
                }
                "mining.authorize" if !accept => answer(json!({"id": m["id"], "result": false, "error": [20, "bad\u{1b}[31m address", null]})),
                "mining.authorize" => {
                    let mut yes = Some(json!({"id": m["id"], "result": true, "error": null}));
                    if !first {
                        answer(yes.take().unwrap());
                    }
                    answer(json!({"id": null, "method": "mining.set_difficulty", "params": [1000]}));
                    for x in &says {
                        answer(match x {
                            Say::Job(j) => notify("7f", j),
                            Say::Other(v) => v.clone(),
                        });
                        yes.take().into_iter().for_each(&mut answer);
                    }
                }
                "sf.doge_proof" => {
                    answer(match &proof {
                        Some(_) if m["params"][0] == "early" => json!({"id": m["id"], "result": {"doge": false}, "error": null}),
                        Some(p) => json!({"id": m["id"], "result": p, "error": null}),
                        None => json!({"id": m["id"], "result": null, "error": [-3, "Method not found", null]}),
                    });
                }
                x => panic!("the program must never send {x}"),
            }
        }
    });
    port
}

fn run(port: u16, more: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_solofury-verify"))
        .args(more)
        .args(["--host", "127.0.0.1", "--port", &port.to_string(), "--fee", "1", "--agent", "cgminer/4.12.0"])
        .output()
        .unwrap();
    (o.status.code().unwrap(), String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned())
}

#[test]
fn an_honest_pool_and_two_that_are_not() {
    let (c, t) = run(pool(halves(981_192, &[], &[(316_372_946, BTC_SCRIPT), (3_195_686, POOL_SCRIPT)]), true, None), &["btc", BTC]);
    assert_eq!(c, 0, "{t}");
    for x in ["block 981192", "3.16372946 BTC", "99.00%", BTC, "<- YOU", "signed: SoloFury", "PAID: 99.00%", "builds on block 0000000700000006"] {
        assert!(t.contains(x), "{x} is missing:\n{t}");
    }
    let (c, t) = run(pool(halves(981_192, &[], &[(316_372_946, POOL_SCRIPT), (3_195_686, POOL_SCRIPT)]), true, None), &["btc", BTC]);
    assert!(c == 1 && t.contains("NOT PAID"), "{t}");
    let (c, t) = run(pool(halves(981_192, &[], &[(90, BTC_SCRIPT), (10, POOL_SCRIPT)]), true, None), &["btc", BTC, "--json"]);
    let v: Value = serde_json::from_str(&t).unwrap();
    assert!(c == 1 && v["ok"] == false && v["blocks"][0]["yours"] == 90, "{t}");
}

#[test]
fn when_it_cannot_check_it_says_so() {
    let (c, t) = run(pool(halves(1, &[], &[]), false, None), &["btc", BTC]);
    assert!(c == 2 && t.contains("refused this address: bad[31m address") && !t.contains('\u{1b}'), "{t:?}");
    let (c, t) = run(pool((vec![1, 2, 3], vec![4]), true, None), &["btc", BTC]);
    assert!(c == 2 && t.contains("Could not check"), "{t}");
    let (c, t) = run(1, &["btc", BTC]);
    assert!(c == 2 && t.contains("cannot connect"), "{t}");
    let (c, t) = run(1, &["btc", LTC]);
    assert!(c == 2 && t.contains("not a valid Bitcoin address"), "{t}");
}

/// A Dogecoin block with its proof, and the mark to put in the Litecoin job.
fn dogecoin(outputs: &[(u64, &str)]) -> (Vec<u8>, Value) {
    let (a, b) = halves(6_500_000, &[], outputs);
    let coinbase = [&a[..], &[0; 12], &b].concat();
    let other = [7u8; 32];
    let root = sha256d(&[&sha256d(&coinbase)[..], &other].concat());
    let header = [&0x0062_0104u32.to_le_bytes()[..], &[3; 32], &root, &[0; 12]].concat();
    let mut hash = sha256d(&header);
    hash.reverse();
    let mark = [&[0xfa, 0xbe, 0x6d, 0x6d][..], &hash, &[1, 0, 0, 0, 0, 0, 0, 0]].concat();
    (mark, json!({"job_id": "7f", "doge": true, "height": 6_500_000, "header": hex(&header), "coinbase": hex(&coinbase), "merkle_branch": [hex(&other)]}))
}

#[test]
fn litecoin_and_dogecoin_together() {
    let ltc = [(619_740_000, LTC_SCRIPT), (6_260_000, POOL_SCRIPT)];
    let job = |mark: &[u8]| halves(3_020_000, mark, &ltc);
    let (mark, proof) = dogecoin(&[(990_000_000_000, DOGE_SCRIPT), (10_000_000_000, POOL_SCRIPT)]);
    let ask = ["ltc", LTC, "--doge", DOGE];
    let (c, t) = run(pool(job(&mark), true, Some(proof.clone())), &ask);
    assert!(c == 0 && t.contains("Dogecoin block 6500000: 10000.00000000 DOGE") && t.contains(DOGE) && t.matches("PAID: 99.00%").count() == 2, "{t}");
    // the same asked from the Dogecoin side, and without the other address
    let (c, t) = run(pool(job(&mark), true, Some(proof.clone())), &["doge", DOGE, "--ltc", LTC]);
    assert!(c == 0 && t.matches("PAID: 99.00%").count() == 2, "{t}");
    let (c, t) = run(pool(job(&mark), true, Some(proof.clone())), &["doge", DOGE]);
    assert!(c == 0 && t.contains("the Litecoin block goes to the pool"), "{t}");

    // a block that pays you, shown next to a job that carries another one
    let (thief, stolen) = dogecoin(&[(1_000_000_000_000, POOL_SCRIPT)]);
    let (c, t) = run(pool(job(&thief), true, Some(proof.clone())), &ask);
    assert!(c == 2 && t.contains("is not the one inside your Litecoin job"), "{t}");
    // the true one, which does not pay you
    let (c, t) = run(pool(job(&thief), true, Some(stolen)), &ask);
    assert!(c == 1 && t.contains("NOT PAID"), "{t}");
    // your coinbase pasted over the true header
    let mut pasted = dogecoin(&[(1_000_000_000_000, POOL_SCRIPT)]).1;
    pasted["coinbase"] = proof["coinbase"].clone();
    let (c, t) = run(pool(job(&thief), true, Some(pasted)), &ask);
    assert!(c == 2 && t.contains("is not in that block"), "{t}");
    // "no Dogecoin now": believed only if the job agrees
    let none = json!({"job_id": "7f", "doge": false});
    let (c, t) = run(pool(job(&[]), true, Some(none.clone())), &ask);
    assert!(c == 0 && t.contains("carries no Dogecoin block right now"), "{t}");
    let (c, t) = run(pool(job(&mark), true, Some(none)), &ask);
    assert!(c == 2 && t.contains("but the pool says it does not"), "{t}");
    // a pool that cannot show it: no guess
    let (c, t) = run(pool(job(&mark), true, None), &ask);
    assert!(c == 2 && t.contains("does not show which Dogecoin block"), "{t}");
}

/// Ways a pool could try to look honest. None of them may end with "PAID" and exit code 0.
#[test]
fn tricks() {
    let honest = [(316_372_946, BTC_SCRIPT), (3_195_686, POOL_SCRIPT)];
    let never = |says: Vec<Say>, args: &[&str], code: i32, why: &str| {
        let (c, t) = run(pool_with(says, false, true, None), args);
        assert!(c == code && t.contains(why) && !t.contains("  PAID: "), "{why}\n{t}");
    };
    let btc = ["btc", BTC];
    // the pool's number, changed after the login, already holds other outputs
    let (a, _) = halves(981_192, &[], &honest);
    let (_, theirs) = halves(981_192, &[], &[(319_568_632, POOL_SCRIPT), (0, "6a")]);
    let mut e1 = vec![0; 4 + 8];
    e1.extend(&theirs);
    never(
        vec![Say::Other(json!({"id": null, "method": "mining.set_extranonce", "params": [hex(&e1), 8]})), Say::Job((a, halves(1, &[], &honest).1))],
        &btc,
        2,
        "Could not check",
    );
    // the miner's number falls inside the amount of an output: with zeros it looks fine
    let (mut a, b) = halves(981_192, &[], &honest);
    a.extend([0; 12]);
    let at = b.len() - 4 - 25 - 1 - 8;
    a.extend(&b[..at - 4]);
    never(vec![Say::Job((a, b[at + 8..].to_vec()))], &btc, 2, "Could not check");
    // miners sent elsewhere, impossible amounts, a block worth almost nothing, a coinbase no network would take
    never(vec![Say::Other(json!({"id": null, "method": "client.reconnect", "params": ["other.example", 1, 0]}))], &btc, 2, "another server");
    never(vec![Say::Job(halves(981_192, &[], &[(u64::MAX, BTC_SCRIPT), (3_195_686, POOL_SCRIPT)]))], &btc, 1, "impossible");
    never(vec![Say::Job(halves(981_192, &[], &[(99, BTC_SCRIPT), (1, POOL_SCRIPT)]))], &btc, 1, "less than its 3.12500000 BTC");
    never(vec![Say::Job(halves(981_192, &[7; 80], &honest))], &btc, 2, "breaks the network's rules");
    let (a, mut b) = halves(981_192, &[], &honest);
    b.truncate(b.len() - 4);
    b.extend([0; 5]);
    never(vec![Say::Job(([&a[..4], &[0, 1], &a[4..]].concat(), b))], &btc, 2, "malformed");
    // Dogecoin mined for the pool, without the usual mark
    let mark = [&[9u8; 32][..], &[1, 0, 0, 0, 5, 0, 0, 0]].concat();
    never(vec![Say::Job(halves(3_020_000, &mark, &[(619_740_000, LTC_SCRIPT), (6_260_000, POOL_SCRIPT)]))], &["ltc", LTC], 2, "hidden");
    // marked, on a pool that does not show it: the Litecoin part is judged, and the rest is said
    let (mark, _) = dogecoin(&[(1_000_000_000_000, POOL_SCRIPT)]);
    let (c, t) = run(pool(halves(3_020_000, &mark, &[(619_740_000, LTC_SCRIPT), (6_260_000, POOL_SCRIPT)]), true, None), &["ltc", LTC]);
    assert!(c == 0 && t.contains("cannot see who gets that one"), "{t}");
}

#[test]
fn the_first_job_and_watching() {
    let good = || Say::Job(halves(981_192, &[], &[(316_372_946, BTC_SCRIPT), (3_195_686, POOL_SCRIPT)]));
    let bad = || Say::Job(halves(981_193, &[], &[(316_372_946, POOL_SCRIPT), (3_195_686, POOL_SCRIPT)]));
    // sent before the login is confirmed: used if it is yours, otherwise the next one counts
    let (c, t) = run(pool_with(vec![good()], true, true, None), &["btc", BTC]);
    assert!(c == 0 && t.contains("block 981192"), "{t}");
    let (c, t) = run(pool_with(vec![bad(), good()], true, true, None), &["btc", BTC]);
    assert!(c == 0 && t.contains("block 981192") && !t.contains("NOT PAID"), "{t}");
    // watching: no job is skipped, and the first bad one ends it
    let (c, t) = run(pool_with(vec![good(), good(), bad(), good()], false, true, None), &["btc", BTC, "--watch"]);
    assert!(c == 1 && t.contains("PAID: 99.00%") && t.contains("NOT PAID"), "{t}");
}
