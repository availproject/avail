//! Small SDK-backed BLS playground. Amounts are integer base units.
use anyhow::{anyhow, bail, ensure, Context, Result};
use clap::{Args, Parser, Subcommand};
use codec::{Decode, Encode};
use da_runtime::{
	AccountId, Runtime, RuntimeCall, RuntimeEvent, SignedExtra, SignedPayload, UncheckedExtrinsic,
};
use jsonrpsee::{
	core::client::{ClientT, SubscriptionClientT},
	rpc_params,
	ws_client::{WsClient, WsClientBuilder},
};
use serde_json::{json, Value};
use sp_core::{bls381, crypto::Ss58Codec, Pair, H256};
use sp_runtime::{
	generic::Era,
	traits::{IdentifyAccount, Verify},
	MultiSignature, MultiSigner,
};
use std::time::Duration;

#[derive(Parser)]
#[command(about = "Avail BLS demo: accounts, messages, and signed transfers")]
struct Cli {
	#[command(subcommand)]
	command: Command,
}

#[derive(Subcommand)]
enum Command {
	/// Generate a disposable account, or derive one from an existing 32-byte seed.
	Account {
		#[arg(long)]
		seed: Option<String>,
	},
	/// Sign UTF-8 text (or raw bytes with --hex).
	SignMessage {
		#[arg(long)]
		seed: String,
		#[arg(long)]
		message: String,
		#[arg(long)]
		hex: bool,
	},
	/// Verify a raw BLS signature and its binding to the supplied account.
	VerifyMessage {
		#[arg(long)]
		public: String,
		#[arg(long)]
		signature: String,
		#[arg(long)]
		account: String,
		#[arg(long)]
		message: String,
		#[arg(long)]
		hex: bool,
	},
	/// Fetch chain context and sign a transfer; print hex and a ready-to-send RPC request.
	SignTransfer(Transfer),
	/// Sign a transfer, submit it, and wait for finalized execution results.
	Transfer(Transfer),
	/// Submit a previously signed extrinsic and wait for finalized execution results.
	Submit {
		#[arg(long, default_value = "ws://127.0.0.1:9944")]
		rpc: String,
		#[arg(long)]
		extrinsic: String,
		#[arg(long, default_value_t = 120)]
		timeout: u64,
	},
}

#[derive(Args)]
struct Transfer {
	#[arg(long, default_value = "ws://127.0.0.1:9944")]
	rpc: String,
	#[arg(long)]
	seed: String,
	/// SS58 destination address or 0x-prefixed 32-byte account ID.
	#[arg(long)]
	to: String,
	/// Integer base units: 1000000000000000000 = 1 AVAIL.
	#[arg(long)]
	amount: u128,
	/// Override the pool-aware next nonce (normally fetched automatically).
	#[arg(long)]
	nonce: Option<u32>,
	#[arg(long, default_value_t = 120)]
	timeout: u64,
}

fn bytes(value: &str) -> Result<Vec<u8>> {
	hex::decode(value.strip_prefix("0x").unwrap_or(value)).context("invalid hex")
}

fn pair(seed: &str) -> Result<bls381::Pair> {
	let seed: [u8; 32] = bytes(seed)?
		.try_into()
		.map_err(|_| anyhow!("seed must be exactly 32 bytes"))?;
	Ok(bls381::Pair::from_seed(&seed))
}

fn account(pair: &bls381::Pair) -> AccountId {
	MultiSigner::from(pair.public()).into_account()
}

fn address(value: &str) -> Result<AccountId> {
	if value.starts_with("0x") {
		let raw: [u8; 32] = bytes(value)?
			.try_into()
			.map_err(|_| anyhow!("account ID must be 32 bytes"))?;
		Ok(raw.into())
	} else {
		AccountId::from_ss58check(value).map_err(|e| anyhow!("invalid SS58 address: {e:?}"))
	}
}

fn message(value: &str, is_hex: bool) -> Result<Vec<u8>> {
	if is_hex {
		bytes(value)
	} else {
		Ok(value.as_bytes().to_vec())
	}
}

fn hex_bytes(value: impl AsRef<[u8]>) -> String {
	format!("0x{}", hex::encode(value))
}

fn print(value: Value) -> Result<()> {
	println!("{}", serde_json::to_string_pretty(&value)?);
	Ok(())
}

fn sign_transfer(
	pair: &bls381::Pair,
	to: AccountId,
	amount: u128,
	nonce: u32,
	genesis: H256,
	spec_version: u32,
	transaction_version: u32,
) -> Result<(UncheckedExtrinsic, Value)> {
	use da_runtime::extensions::check_batch_transactions::CheckBatchTransactions;
	let call = RuntimeCall::Balances(pallet_balances::Call::transfer_keep_alive {
		dest: to.into(),
		value: amount,
	});
	let extra: SignedExtra = (
		frame_system::AuthorizeCall::<Runtime>::new(),
		frame_system::CheckNonZeroSender::<Runtime>::new(),
		frame_system::CheckSpecVersion::<Runtime>::new(),
		frame_system::CheckTxVersion::<Runtime>::new(),
		frame_system::CheckGenesis::<Runtime>::new(),
		frame_system::CheckEra::<Runtime>::from(Era::Immortal),
		frame_system::CheckNonce::<Runtime>::from(nonce),
		frame_system::CheckWeight::<Runtime>::new(),
		pallet_transaction_payment::ChargeTransactionPayment::<Runtime>::from(0),
		CheckBatchTransactions::<Runtime>::new(),
	);
	// Immortal transactions use genesis as their mortality checkpoint.
	let payload = SignedPayload::from_raw(
		call,
		extra,
		(
			(),
			(),
			spec_version,
			transaction_version,
			genesis,
			genesis,
			(),
			(),
			(),
			(),
		),
	);
	let encoded_payload = payload.encode();
	let (signature, signing_bytes) = payload.using_encoded(|data| (pair.sign(data), data.to_vec()));
	let sender = account(pair);
	let multi = MultiSignature::Bls381 {
		signature,
		public: pair.public(),
	};
	ensure!(
		multi.verify(&signing_bytes[..], &sender),
		"local signature verification failed"
	);
	let (call, extra, _) = payload.deconstruct();
	let tx = UncheckedExtrinsic::new_signed(call, sender.clone().into(), multi, extra);
	let encoded = hex_bytes(tx.encode());
	let output = json!({
		"account": sender.to_ss58check(), "account_id": hex_bytes(sender),
		"public": hex_bytes(pair.public()), "signature": hex_bytes(signature),
		"nonce": nonce, "amount_base_units": amount.to_string(),
		"era": "immortal", "genesis_hash": genesis,
		"spec_version": spec_version, "transaction_version": transaction_version,
		"encoded_payload": hex_bytes(encoded_payload), "signing_bytes": hex_bytes(signing_bytes),
		"signed_extrinsic": encoded,
		"rpc_request": { "jsonrpc": "2.0", "id": 1, "method": "author_submitExtrinsic", "params": [encoded] }
	});
	Ok((tx, output))
}

async fn connect(endpoint: &str) -> Result<WsClient> {
	ensure!(
		endpoint.starts_with("ws://") || endpoint.starts_with("wss://"),
		"use a ws:// or wss:// RPC endpoint"
	);
	WsClientBuilder::default()
		.build(endpoint)
		.await
		.context("connecting to node")
}

async fn prepare(client: &WsClient, args: &Transfer) -> Result<(UncheckedExtrinsic, Value)> {
	ensure!(args.amount > 0, "amount must be greater than zero");
	let pair = pair(&args.seed)?;
	let finalized: H256 = client
		.request("chain_getFinalizedHead", rpc_params![])
		.await?;
	let version: Value = client
		.request("state_getRuntimeVersion", rpc_params![finalized])
		.await?;
	let spec = version["specVersion"]
		.as_u64()
		.context("missing specVersion")? as u32;
	let tx_version = version["transactionVersion"]
		.as_u64()
		.context("missing transactionVersion")? as u32;
	// Calls/extensions are compiled from this runtime. Refuse known version mismatches.
	ensure!(version["specName"] == da_runtime::VERSION.spec_name.as_ref() &&
        spec == da_runtime::VERSION.spec_version && tx_version == da_runtime::VERSION.transaction_version,
        "node runtime differs from this build; rebuild bls-demo against the target runtime (node: {version})");
	let genesis: H256 = client.request("chain_getBlockHash", rpc_params![0]).await?;
	let nonce = match args.nonce {
		Some(nonce) => nonce,
		None => {
			client
				.request(
					"system_accountNextIndex",
					rpc_params![account(&pair).to_ss58check()],
				)
				.await?
		},
	};
	sign_transfer(
		&pair,
		address(&args.to)?,
		args.amount,
		nonce,
		genesis,
		spec,
		tx_version,
	)
}

async fn finalized_result(client: &WsClient, block: H256, encoded: &str) -> Result<Value> {
	let body: Value = client.request("chain_getBlock", rpc_params![block]).await?;
	let extrinsics = body["block"]["extrinsics"]
		.as_array()
		.context("missing block extrinsics")?;
	let index = extrinsics
		.iter()
		.position(|x| x.as_str().is_some_and(|s| s.eq_ignore_ascii_case(encoded)))
		.context("submitted transaction missing from finalized block")? as u32;
	let mut key = sp_io::hashing::twox_128(b"System").to_vec();
	key.extend_from_slice(&sp_io::hashing::twox_128(b"Events"));
	let storage: Option<String> = client
		.request("state_getStorage", rpc_params![hex_bytes(key), block])
		.await?;
	let storage = bytes(&storage.context("no events in finalized block")?)?;
	let events = Vec::<frame_system::EventRecord<RuntimeEvent, H256>>::decode(&mut &storage[..])
		.context("decoding events; node metadata may differ from this build")?;
	let mut succeeded = false;
	let mut transfer = None;
	for event in events {
		if event.phase != frame_system::Phase::ApplyExtrinsic(index) {
			continue;
		}
		match event.event {
            RuntimeEvent::System(frame_system::Event::ExtrinsicFailed { dispatch_error, .. }) =>
                bail!("transaction finalized in {block:?} at index {index}, but execution failed: {dispatch_error:?}"),
            RuntimeEvent::System(frame_system::Event::ExtrinsicSuccess { .. }) => succeeded = true,
            RuntimeEvent::Balances(pallet_balances::Event::Transfer { from, to, amount }) => {
                transfer = Some(json!({"from": from.to_ss58check(), "to": to.to_ss58check(), "amount_base_units": amount.to_string()}));
            },
            _ => {},
        }
	}
	ensure!(
		succeeded,
		"no ExtrinsicSuccess event found for submitted transaction"
	);
	Ok(
		json!({"status": "finalized", "execution": "success", "block_hash": block, "extrinsic_index": index, "transfer": transfer}),
	)
}

async fn submit(client: &WsClient, encoded: String, timeout: u64) -> Result<()> {
	let raw = bytes(&encoded)?;
	let tx = UncheckedExtrinsic::decode(&mut &raw[..])
		.context("invalid signed extrinsic for this runtime")?;
	ensure!(
		tx.encode() == raw,
		"noncanonical encoding or trailing extrinsic bytes"
	);
	eprintln!(
		"Transaction hash: {}",
		hex_bytes(sp_io::hashing::blake2_256(&raw))
	);
	let watch = async {
		let mut subscription = client
			.subscribe::<Value, _>(
				"author_submitAndWatchExtrinsic",
				rpc_params![&encoded],
				"author_unwatchExtrinsic",
			)
			.await?;
		while let Some(status) = subscription.next().await {
			let status = status?;
			eprintln!("Transaction status: {status}");
			if let Some(block) = status.get("finalized") {
				return print(
					finalized_result(client, serde_json::from_value(block.clone())?, &encoded)
						.await?,
				);
			}
			if status
				.as_str()
				.is_some_and(|s| ["invalid", "dropped"].contains(&s))
				|| status.get("usurped").is_some()
				|| status.get("finalityTimeout").is_some()
			{
				bail!("transaction did not finalize successfully: {status}");
			}
		}
		bail!("transaction subscription ended before finalization")
	};
	tokio::time::timeout(Duration::from_secs(timeout), watch)
		.await
		.context(
			"timed out waiting for finalization; the transaction may still be pending or included",
		)?
}

#[tokio::main]
async fn main() -> Result<()> {
	match Cli::parse().command {
		Command::Account { seed } => {
			let (pair, seed) = match seed {
				Some(seed) => (pair(&seed)?, seed),
				None => {
					let (pair, seed) = bls381::Pair::generate();
					(pair, hex_bytes(seed))
				},
			};
			print(
				json!({"seed": seed, "public": hex_bytes(pair.public()), "account": account(&pair).to_ss58check(), "account_id": hex_bytes(account(&pair))}),
			)
		},
		Command::SignMessage {
			seed,
			message: input,
			hex,
		} => {
			let pair = pair(&seed)?;
			let data = message(&input, hex)?;
			print(
				json!({"public": hex_bytes(pair.public()), "account": account(&pair).to_ss58check(), "message_hex": hex_bytes(&data), "signature": hex_bytes(pair.sign(&data))}),
			)
		},
		Command::VerifyMessage {
			public,
			signature,
			account,
			message: input,
			hex,
		} => {
			let public = bls381::Public::try_from(bytes(&public)?.as_slice())
				.map_err(|_| anyhow!("invalid BLS public key length"))?;
			let signature = bls381::Signature::try_from(bytes(&signature)?.as_slice())
				.map_err(|_| anyhow!("invalid BLS signature length"))?;
			let valid = MultiSignature::Bls381 { signature, public }
				.verify(&message(&input, hex)?[..], &address(&account)?);
			print(json!({"valid": valid}))?;
			ensure!(valid, "signature or account binding is invalid");
			Ok(())
		},
		Command::SignTransfer(args) => {
			let client = connect(&args.rpc).await?;
			let (_, output) = prepare(&client, &args).await?;
			print(output)
		},
		Command::Transfer(args) => {
			let client = connect(&args.rpc).await?;
			let (tx, output) = prepare(&client, &args).await?;
			print(output)?;
			submit(&client, hex_bytes(tx.encode()), args.timeout).await
		},
		Command::Submit {
			rpc,
			extrinsic,
			timeout,
		} => {
			let client = connect(&rpc).await?;
			submit(&client, hex_bytes(bytes(&extrinsic)?), timeout).await
		},
	}
}
