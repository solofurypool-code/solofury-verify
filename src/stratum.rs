//! A read-only miner: it logs in with your address, takes the work it is given and leaves. It never sends a share.
use crate::address::{clean, unhex};
use crate::coinbase::{merged_hash, parse_job, unmarked, Coinbase, MergedProof};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub struct Job {
    pub id: String,
    pub raw: Vec<u8>,
    pub coinbase: Coinbase,
    /// Another coin's block carried by this job, if any.
    pub merged: Option<[u8; 32]>,
    /// It arrived before the pool confirmed the login, so it may have been made for nobody in particular.
    pub early: bool,
    /// The block this work builds on, written the way explorers show it.
    pub previous: String,
}

/// What the pool answers when asked which Dogecoin block a job carries.
pub enum Merged {
    Proof(MergedProof),
    /// The pool says this job has no Dogecoin block.
    None,
    Unknown(String),
}

pub struct Login<'a> {
    pub user: &'a str,
    pub password: &'a str,
    /// The name the program presents itself with. A pool can read it, so you can choose it.
    pub agent: &'a str,
}

pub struct Session {
    stream: TcpStream,
    buffer: Vec<u8>,
    extranonce1: String,
    extranonce2: usize,
    next_id: i64,
    /// Jobs read while waiting for something else: none is skipped.
    waiting: VecDeque<Job>,
}

impl Session {
    pub fn open(host: &str, port: u16, login: &Login) -> Result<Session, String> {
        let mut last = "name not found".to_string();
        let mut stream = None;
        for a in (host, port).to_socket_addrs().map_err(|_| format!("{host}: name not found"))? {
            match TcpStream::connect_timeout(&a, Duration::from_secs(8)) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(e) => last = e.to_string(),
            }
        }
        let stream = stream.ok_or_else(|| format!("cannot connect to {host}:{port}: {last}"))?;
        stream.set_read_timeout(Some(Duration::from_millis(500))).map_err(|e| e.to_string())?;
        stream.set_write_timeout(Some(Duration::from_secs(8))).map_err(|e| e.to_string())?;
        let mut s = Session { stream, buffer: Vec::new(), extranonce1: String::new(), extranonce2: 0, next_id: 10, waiting: VecDeque::new() };
        s.send(&json!({"id": 1, "method": "mining.subscribe", "params": [login.agent]}))?;
        let r = s.answer(1, Duration::from_secs(10))?.ok_or("the pool did not answer in time")?;
        s.extranonce(&r["result"][1], &r["result"][2]).map_err(|_| "the pool did not answer as a Stratum V1 pool does")?;
        s.send(&json!({"id": 2, "method": "mining.authorize", "params": [login.user, login.password]}))?;
        let r = s.answer(2, Duration::from_secs(15))?.ok_or("the pool did not answer in time")?;
        if r["result"].as_bool() != Some(true) {
            let why = r["error"][1].as_str().or(r["error"]["message"].as_str()).map(clean).unwrap_or_default();
            return Err(format!("the pool refused this address{}{why}", if why.is_empty() { "" } else { ": " }));
        }
        // some pools send your first job just before they confirm the login: keep only the last one, marked
        s.waiting.drain(..s.waiting.len().saturating_sub(1));
        s.waiting.iter_mut().for_each(|j| j.early = true);
        Ok(s)
    }

    /// The pool's part of the coinbase and the length of the miner's part.
    fn extranonce(&mut self, e1: &Value, n2: &Value) -> Result<(), String> {
        let wrong = "the pool sent an invalid extranonce";
        let (e1, n2) = (e1.as_str().ok_or(wrong)?, n2.as_u64().filter(|n| *n <= 32).ok_or(wrong)?);
        unhex(e1)?;
        (self.extranonce1, self.extranonce2) = (e1.to_string(), n2 as usize);
        Ok(())
    }

    fn send(&mut self, v: &Value) -> Result<(), String> {
        self.stream.write_all(format!("{v}\n").as_bytes()).map_err(|e| format!("the connection was lost: {e}"))
    }

    /// The next answer to one of our requests, or `None` when `until` comes first. What the pool sends on its own is dealt
    /// with here, in the order it comes, as a miner would.
    fn message(&mut self, until: Instant) -> Result<Option<Value>, String> {
        while let Some(m) = self.line(until)? {
            match m["method"].as_str() {
                // before the login the job cannot be yours
                Some("mining.notify") if self.extranonce1.is_empty() && self.extranonce2 == 0 => {}
                Some("mining.notify") => {
                    let j = self.read_job(&m["params"])?;
                    self.waiting.push_back(j);
                    if self.waiting.len() > 100 {
                        return Err("the pool sends jobs faster than they can be read".into());
                    }
                    return Ok(Some(Value::Null));
                }
                Some("mining.set_extranonce") => self.extranonce(&m["params"][0], &m["params"][1])?,
                Some("client.reconnect") => return Err("the pool is sending miners to another server: check that one".into()),
                Some(_) => {}
                None => return Ok(Some(m)),
            }
        }
        Ok(None)
    }

    fn line(&mut self, until: Instant) -> Result<Option<Value>, String> {
        loop {
            while let Some(p) = self.buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=p).collect();
                if let Ok(v) = serde_json::from_slice(&line) {
                    return Ok(Some(v));
                }
            }
            if self.buffer.len() > 4_000_000 {
                return Err("the pool sent an endless line".into());
            }
            if Instant::now() > until {
                return Ok(None);
            }
            let mut b = [0; 16_384];
            match self.stream.read(&mut b) {
                Ok(0) => return Err("the pool closed the connection".into()),
                Ok(n) => self.buffer.extend_from_slice(&b[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
                Err(e) => return Err(format!("the connection was lost: {e}")),
            }
        }
    }

    fn answer(&mut self, id: i64, wait: Duration) -> Result<Option<Value>, String> {
        let until = Instant::now() + wait;
        while let Some(m) = self.message(until)? {
            if m["id"].as_i64() == Some(id) {
                return Ok(Some(m));
            }
        }
        Ok(None)
    }

    fn read_job(&self, p: &Value) -> Result<Job, String> {
        let (Some(id), Some(prev), Some(c1), Some(c2)) = (p[0].as_str(), p[1].as_str(), p[2].as_str(), p[3].as_str()) else {
            return Err("the pool sent a job that cannot be read".into());
        };
        // exactly what a miner does: the two halves, with the pool's number and the miner's own number in the middle
        let build = |number: &str| unhex(&format!("{c1}{}{}{c2}", self.extranonce1, number.repeat(self.extranonce2)));
        let raw = build("00")?;
        let (coinbase, other) = (parse_job(&raw)?, build("ff").and_then(|r| parse_job(&r)));
        // your miner tries millions of numbers: whoever gets paid must be the same with all of them
        let merged = merged_hash(&coinbase.scriptsig)?;
        let same = other.is_ok_and(|o| {
            let hidden = merged.is_none() && unmarked(&coinbase.scriptsig, &o.scriptsig);
            o.outputs == coinbase.outputs && merged_hash(&o.scriptsig) == Ok(merged) && !hidden
        });
        if !same {
            return Err("this job is built to deceive: who gets paid changes, or another coin's block is hidden in it".into());
        }
        // Stratum sends this hash in eight pieces, last piece first
        let previous = if prev.len() == 64 && prev.is_ascii() { (0..8).rev().map(|i| &prev[i * 8..i * 8 + 8]).collect() } else { String::new() };
        Ok(Job { id: clean(id), raw, coinbase, merged, early: false, previous: clean(&previous) })
    }

    pub fn job(&mut self, wait: Duration) -> Result<Job, String> {
        let until = Instant::now() + wait;
        loop {
            if let Some(j) = self.waiting.pop_front() {
                return Ok(j);
            }
            if self.message(until)?.is_none() {
                return Err(format!("no work arrived in {} seconds", wait.as_secs()));
            }
        }
    }

    /// Asks for the Dogecoin block inside a job.
    pub fn merged(&mut self, job: &Job) -> Result<Merged, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"id": id, "method": "sf.doge_proof", "params": [job.id]}))?;
        let Some(m) = self.answer(id, Duration::from_secs(10))? else {
            return Ok(Merged::Unknown("the pool did not answer about Dogecoin".into()));
        };
        let r = &m["result"];
        if r["doge"].as_bool() == Some(false) {
            return Ok(Merged::None);
        }
        let get = |v: &Value| v.as_str().and_then(|s| unhex(s).ok());
        let branch = r["merkle_branch"].as_array().and_then(|a| a.iter().map(get).collect::<Option<Vec<_>>>());
        Ok(match (get(&r["header"]), get(&r["coinbase"]), branch) {
            (Some(header), Some(coinbase), Some(branch)) => Merged::Proof(MergedProof { header, coinbase, branch }),
            _ => {
                let why = m["error"][1].as_str().or(m["error"]["message"].as_str()).map(clean).unwrap_or_default();
                Merged::Unknown(format!("the pool does not show which Dogecoin block this work carries{}{why}", if why.is_empty() { "" } else { ": " }))
            }
        })
    }

    /// A newer job has already replaced the one just asked about.
    pub fn replaced(&self) -> bool {
        !self.waiting.is_empty()
    }
}
