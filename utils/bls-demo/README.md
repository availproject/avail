# BLS demo

SDK-backed BLS account generation, message signing/verification, and Avail transfers.
Uses the same BLS implementation, account derivation, calls, and transaction extensions
as this checkout's runtime. It does not need explorer changes or a BLS browser wallet.

## Build

From the Avail repository root:

```sh
SKIP_WASM_BUILD=1 cargo build --locked -p bls-demo
```

The binary is `./target/debug/bls-demo`. Skipping the Wasm build is appropriate for
this native CLI; build the node/runtime normally when deploying BLS support.

## Demo walkthrough

Use disposable demo keys. `account` prints the seed; commands accept it directly as
an argument. This utility is not a production wallet or encrypted key store.

```sh
# Generates a random 32-byte seed, public key, SS58 address, and account ID.
./target/debug/bls-demo account

# Paste the generated seed here. The tool accepts an optional 0x prefix.
export BLS_DEMO_SEED=0xYOUR_64_HEX_DIGIT_SEED
export BLS_DEMO_RPC=ws://127.0.0.1:9944
export BLS_DEMO_TO=RECIPIENT_SS58_ADDRESS

# Reproduce the same account whenever needed.
./target/debug/bls-demo account --seed "$BLS_DEMO_SEED"

./target/debug/bls-demo sign-message --seed "$BLS_DEMO_SEED" --message 'Hello Avail'
```

Copy `public`, `signature`, and `account` from the output:

```sh
./target/debug/bls-demo verify-message \
  --public 0xPUBLIC_KEY --signature 0xSIGNATURE --account BLS_SS58_ADDRESS \
  --message 'Hello Avail'
```

Verification prints `{"valid": true}`. Change the message, account, or signature to
demonstrate rejection (nonzero exit status). Use `--hex` on both message commands
to sign/verify decoded hexadecimal bytes instead of UTF-8 text. No message wrapping
is added. Public keys/signatures use the SDK's BLS format, not generic Ethereum BLS.

In the explorer, fund the generated **BLS SS58 address** from Alice or another
funded account. Leave enough for transaction fees and the keep-alive requirement.
The connected chain must already have the BLS-enabled runtime deployed.

### Sign only, then submit manually

Amounts are integer base units; **1000000000000000000 = 1 AVAIL**.

```sh
./target/debug/bls-demo sign-transfer \
  --rpc "$BLS_DEMO_RPC" --seed "$BLS_DEMO_SEED" --to "$BLS_DEMO_TO" \
  --amount 1000000000000000000 > /tmp/bls-transfer.json
```

This only reads chain state and signs locally. Output includes:

- `encoded_payload`: full SCALE signing payload, including additional context.
- `signing_bytes`: exact bytes given to BLS signing (hashed if the payload exceeds 256 bytes).
- `signature`, `public`, `account`, and `nonce`.
- `signed_extrinsic`: complete transaction, including length prefix, ready for RPC.
- `rpc_request`: ready-to-send `author_submitExtrinsic` JSON request.

Paste `rpc_request` into a raw WebSocket RPC client connected to the same node.
For an HTTP-enabled RPC endpoint, with `jq` and `curl` installed:

```sh
jq '.rpc_request' /tmp/bls-transfer.json | curl \
  -H 'Content-Type: application/json' --data-binary @- http://127.0.0.1:9944
```

An RPC transaction hash acknowledges submission, not successful execution. Check
the finalized block's `System.ExtrinsicSuccess` and `Balances.Transfer` events.
An explorer whose decoder does not recognize BLS may need a type override to show
the extrinsic, while account balances and event storage can still be queried.

Alternatively, submit the signed hex using this tool and wait for execution results:

```sh
./target/debug/bls-demo submit --rpc "$BLS_DEMO_RPC" \
  --extrinsic "$(jq -r '.signed_extrinsic' /tmp/bls-transfer.json)"
```

### Sign and submit in one step

```sh
./target/debug/bls-demo transfer \
  --rpc "$BLS_DEMO_RPC" --seed "$BLS_DEMO_SEED" --to "$BLS_DEMO_TO" \
  --amount 1000000000000000000
```

Prints signing details, streams status updates to stderr, and reports finalized
execution success plus the transfer event. Dispatch failure exits with an error.
The default wait is 120 seconds; change it with `--timeout SECONDS`. After a timeout,
check chain state before resubmitting: the transaction may still execute.

## Scope

- Supports `ws://` and `wss://` node endpoints; only BLS transfers are constructed.
- Uses pool-aware `system_accountNextIndex`, with optional `--nonce` override.
- Uses immortal transactions for a simple demo. A signed transaction remains usable
  while its nonce and runtime context remain valid; signing again does not cancel it.
- Checks spec name/version and transaction version against the compiled runtime.
  Rebuild against the target runtime if they differ. These checks cannot detect
  different runtime code deployed under identical version numbers.
- Uses the SDK's default SS58 prefix for printed addresses; the printed raw
  account ID identifies the same account regardless of display prefix.
- No funding, deployment, or runtime upgrades are performed automatically.

## Tests

```sh
SKIP_WASM_BUILD=1 cargo test --locked -p bls-demo
```
