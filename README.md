# solofury-verify

**If your miner finds a block right now, who gets paid?** This program asks the pool for work, the way a miner does, and reads the answer out of the work itself. You run it on your own computer. You do not have to believe us.

It works with every coin on [SoloFury](https://solofury.com) (BTC, BCH, BC2, BCH2, XEC, DGB, LTC, DOGE), and with other pools that pay you directly in the coinbase (Dogecoin only where the pool shows the proof, see below).

```
$ solofury-verify btc bc1qYOURADDRESS
Connected to btc.solofury.com:6060 as bc1qYOURADDRESS.verify. No shares are sent.
Job 6954a0f1 builds on block 00000000000000000000...

Bitcoin block 981192: 3.19568632 BTC in total
            3.16372946 BTC   99.00%  bc1qYOURADDRESS  <- YOU
            0.03195686 BTC    1.00%  bc1q68egs68a3arhc8fj92pu920h062sqk9rvyd2ey  <- the pool's fee
            0.00000000 BTC    0.00%  script 6a24aa21a9ed...  <- no money, block data
  signed: SoloFury
  PAID: 99.00% goes to your address.
```

*(An example: the numbers change with every block.)*

## Get it

Download the program for your system from [Releases](https://github.com/solofurypool-code/solofury-verify/releases). GitHub builds it from the code in this repository, not us. Then open a terminal in the folder where you saved it. Do not double-click it: the window would close before you can read.

**Windows** (PowerShell: in the folder, right-click and choose "Open in Terminal")

```
.\solofury-verify-windows-x86_64.exe btc YOUR_ADDRESS
```

**Linux**

```
chmod +x solofury-verify-linux-x86_64
./solofury-verify-linux-x86_64 btc YOUR_ADDRESS
```

**macOS** (`arm64` for Apple chips, `x86_64` for Intel)

```
chmod +x solofury-verify-macos-arm64
xattr -d com.apple.quarantine solofury-verify-macos-arm64
./solofury-verify-macos-arm64 btc YOUR_ADDRESS
```

The programs are not signed with a paid certificate, so Windows and macOS may warn you the first time. If that bothers you, build it yourself. You need [Rust](https://rustup.rs):

```
cargo install --locked --git https://github.com/solofurypool-code/solofury-verify
```

**Is it the right file?** Compare its SHA-256 with the one in `SHA256SUMS`, next to the downloads: `Get-FileHash FILE` on Windows, `sha256sum FILE` on Linux, `shasum -a 256 FILE` on macOS. You can also ask GitHub for the signed record of the build, with its own tool (`gh auth login` first):

```
gh attestation verify FILE --repo solofurypool-code/solofury-verify
```

## Use it

```
solofury-verify btc YOUR_ADDRESS                         any coin: btc bch bc2 bch2 xec dgb ltc doge
solofury-verify bch YOUR_ADDRESS --server eu             the server your miner uses
solofury-verify ltc YOUR_LTC --doge YOUR_DOGE            Litecoin and Dogecoin, both blocks
solofury-verify btc YOUR_ADDRESS --watch                 stay connected, check every new job, stop at the first that does not pay you
solofury-verify btc YOUR_ADDRESS --raw                   print the raw coinbase, to decode it with your own node
solofury-verify decode btc RAW_COINBASE YOUR_ADDRESS     a block already found: take the raw coinbase from your node
solofury-verify btc YOUR_ADDRESS --host pool.example --port 3333 --fee 2      another pool
```

In these examples `solofury-verify` stands for the name of the file you downloaded.

`--fee` is everything that does not go to you. If you mine with a manager who takes a share, add it: 1% for the pool and about 5% for the manager is `--fee 6`.

The exit code is 0 if you are paid as promised, 1 if you are not, 2 if the check could not be done. When it cannot check, it says so. It never guesses.

## How it works

1. It opens a Stratum connection and logs in with your address. It sends three kinds of message: subscribe, authorize and, for Dogecoin, a request for the proof.
2. The pool sends a job. A job holds the two halves of the *coinbase*, the transaction that creates the reward and says where it goes. Your miner hashes exactly this: change one address in it, and the work is worth nothing.
3. The program puts the halves together, reads every output, and compares them with your address. It does this twice, with two different miner numbers: whoever gets paid must not change.

**Dogecoin** is mined inside Litecoin: a Litecoin job carries only the hash of the Dogecoin block. SoloFury also gives the pieces behind that hash (header, coinbase, merkle branch). The program redoes the arithmetic from the Dogecoin coinbase up to the hash inside your Litecoin job. If it matches, that is the block you are mining.

**eCash** reserves 42% of every block for the network itself, on every pool. The program shows those outputs and counts your share on the rest. The network decides who receives the staking part (10%), and that changes at every block: the program cannot check the name, only the amount.

## What it cannot tell you

- **It sees the work given to this program, not to your miner.** Both ask in the same way, with the same address. A pool could still try to tell them apart. Use `--agent` to present it with your miner's name, `--worker` to use your worker's name, and run it from the same network.
- **It sees this moment.** Use `--watch` to look at every job.
- **It cannot see the network.** A pool that works on an old block wastes your power even if the coinbase is right. The program prints the height and the previous block: compare them with any block explorer.
- **It says who a block would pay, not when you will find one.** Solo mining is luck.
- It reads plain Stratum V1. It does not check TLS or Stratum V2 ports.

## What it does not do

It sends no shares, asks for no keys or passwords, writes no files, and connects only to the pool you name. It uses two libraries, `serde_json` and `sha2`, plus the small ones they bring with them (`Cargo.lock` lists them all). The rest is about a thousand lines, in `src/`.

## License

MIT
