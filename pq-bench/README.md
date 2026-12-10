# pq-bench

Benchmark of the post-quantum migration of Avail. For every component that uses cryptography, it measures today's scheme and every post-quantum candidate, on real blocks, transactions and justifications from Avail mainnet and the Infinity testnet. The result is one Markdown report.

It is a standalone crate with its own workspace. It does not build the node and is not part of the root `Cargo.toml`.

## Run

From the `avail` repo root:

```sh
cargo run --release --manifest-path pq-bench/Cargo.toml
```

The report goes to `pq-bench/output/pq-bench-<DATE>T<HH-MM>.md`. The path is printed at the end. `output/` is committed: the root `.gitignore` ignores every `output` folder, and `pq-bench/.gitignore` brings this one back. Keep only the latest report.

While it runs, the bench prints each part and each long step to the console.

A full run takes about 9 minutes and 3.8 GB of memory on a Ryzen 5 5600X with 12 threads. Most of it is the leanVM provers (GRANDPA at 1,200 authorities, BABE ranges), FRI up to 32 MiB and the two leanSig key generations.

## Real data

The fixtures in `fixtures/` are SCALE files, so the bench runs offline. To refresh them:

```sh
cargo run --release --manifest-path pq-bench/Cargo.toml -- fetch
```

`fetch` reads public RPC nodes (`mainnet-rpc.avail.so`, `infinity-turing-rpc.avail.so`) and saves, per network:

- the chosen blocks (mainnet 3406734, the biggest data block found, and 3835100; Infinity 417920, the most signed transactions found) and a recent block, with header and extrinsics;
- a recent GRANDPA justification, with the authority set and set id of the round that signed it;
- the BABE configuration and current epoch (authorities, randomness, start slot).

It then checks the data: each header hashes to its block hash and every precommit signature verifies against the authority set. A failed check stops the fetch. The BABE seals are verified during the run, against the epoch authorities.

## Options

| Option | Default | What it does |
|---|---|---|
| `--only` | all | Comma-separated parts: `accounts`, `grandpa`, `babe`, `hash`, `fri`, `bridges` |
| `--lean-lifetime` | 18 | log2 of the leanSig active epochs, at most 18 |
| `--threads` | all cores | Threads for the parts that run in parallel on a node: leanVM provers, FRI, leanSig key generation. Signatures, hashes and verifiers always run on one thread |

`bridges` reuses the GRANDPA aggregate proofs, so the Avail to Ethereum part needs `grandpa` in the same run.

```sh
cargo run --release --manifest-path pq-bench/Cargo.toml -- --only accounts,fri
cargo run --release --manifest-path pq-bench/Cargo.toml -- --only grandpa,bridges --threads 4
```

## What is measured

| Part | Today | Candidates | Real data |
|---|---|---|---|
| Accounts | sr25519, ed25519, ECDSA | Falcon-512, Falcon-1024, ML-DSA-44, SLH-DSA SHA2-128s, SHA2-128f, SHAKE-128s, leanSPHINCS | every signed transaction payload of the fetched blocks |
| GRANDPA votes | ed25519 | the account candidates, plus leanXMSS (Keccak), leanSig (Poseidon2), leanSig (Poseidon1) | the 53 B precommit payloads of the real justification |
| GRANDPA justifications | ed25519, all signatures | same, raw, and aggregated in one leanVM proof (leanXMSS) | the real mainnet commit, at 70 (mainnet), 4 (Infinity) and 1,200 authorities |
| BABE seal | sr25519 | same stateless and stateful candidates | real headers and seals |
| BABE slot election | sr25519 VRF | lean_vrf (hash-based VRF), hash-assigned slot with a hash-chain reveal | real epoch randomness and slots |
| BABE header ranges | native sr25519 seal and VRF checks | one leanVM proof for a range of headers | real headers, parents and extensions |
| Header hash | Blake2b-256 | Keccak-256, SHA-256 | real headers, from 323 B to 24,915 B |
| FRI | 128 queries | 309 queries (128 bits) | real data submissions of the biggest mainnet blocks, and the biggest block's data repeated to 4, 8, 16 and 32 MiB |
| Bridge Ethereum to Avail | Groth16 BN254 | SP1 STARK (not measured) | the real proof in `pallets/vector/test/proof.bin` |
| Bridge Avail to Ethereum | Groth16 BN254, BLS12-381 stopgap | leanVM GRANDPA proof (calldata only, no EVM verifier yet) | the GRANDPA aggregates above |

## Report

- **Key findings** and an **At a glance** table first: today against the smallest and the fastest post-quantum candidate per component. Each finding is a sentence written in its section's code (`findings` in `src/*.rs`), filled with the numbers of the run. The whole report is generated: nothing is edited by hand.
- One section per component, with today's schemes and the candidates in separate tables.
- Times show the median and the p99. Fast operations take up to 1,000 samples or 3 s, FRI up to 40 samples or 15 s, slow ones (leanVM provers, Groth16 fixture) up to 10 samples or 20 s, each after one warm-up run. FRI prove times vary from run to run, so the report compares verify time and proof size only.
- At the end: the real data used, the machine and the exact commits, and what is not benchmarked.

## Maintenance notes

- Keep `Cargo.lock`. leanSig Poseidon1 depends on Plonky3 from git without a pinned commit, and the lockfile pins it to `369449ef`, the commit leanSig's own lockfile uses. Newer Plonky3 commits break the build.
- leanSig Poseidon2 is `f477348`, the last leanSig commit before upstream moved back to Poseidon1. Poseidon1 is `c08a3ba`.
- leanXMSS, leanSPHINCS, lean_vrf and the leanVM provers come from `availproject/pqc-bench` at `a8cc043`, which pins leanVM at `7ae421f`.
- avail-core and polkadot-sdk come from the `ghali/pq` branches on GitHub, not the local checkouts.
