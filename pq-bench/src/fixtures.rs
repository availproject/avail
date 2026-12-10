use codec::{Compact, Decode, Encode};
use serde_json::{json, Value};
use sp_core::bytes::from_hex;
use sp_core::hexdisplay::HexDisplay;
use sp_crypto_hashing::{blake2_256, twox_128};
use std::path::{Path, PathBuf};

pub const NETWORKS: [(&str, &str, &str); 2] = [
	("mainnet", "Avail mainnet", "https://mainnet-rpc.avail.so/rpc"),
	("infinity", "Avail Infinity testnet", "https://infinity-turing-rpc.avail.so/rpc"),
];

#[derive(Encode, Decode)]
pub struct Network {
	pub key: String,
	pub name: String,
	pub spec_version: u32,
	pub slot_duration_ms: u64,
	pub epoch_length: u64,
	pub blocks: Vec<Block>,
	pub finality: Finality,
	pub epoch: Epoch,
}

#[derive(Encode, Decode)]
pub struct Block {
	pub label: String,
	pub number: u32,
	pub hash: [u8; 32],
	pub header: Vec<u8>,
	pub extrinsics: Vec<Vec<u8>>,
}

#[derive(Encode, Decode)]
pub struct Finality {
	pub justification: Vec<u8>,
	pub set_id: u64,
	pub authorities: Vec<([u8; 32], u64)>,
}

#[derive(Encode, Decode)]
pub struct Epoch {
	pub index: u64,
	pub start_slot: u64,
	pub authorities: Vec<([u8; 32], u64)>,
	pub randomness: [u8; 32],
}

pub struct Precommit {
	pub target_hash: [u8; 32],
	pub target_number: u32,
	pub signature: [u8; 64],
	pub id: [u8; 32],
}

pub struct Justification {
	pub round: u64,
	pub target_hash: [u8; 32],
	pub target_number: u32,
	pub precommits: Vec<Precommit>,
}

impl Network {
	pub fn justification(&self) -> Justification {
		let input = &mut &self.finality.justification[..];
		let (round, target_hash, target_number) = <(u64, [u8; 32], u32)>::decode(input).expect("justification commit");
		let precommits = <Vec<([u8; 32], u32, [u8; 64], [u8; 32])>>::decode(input)
			.expect("justification precommits")
			.into_iter()
			.map(|(target_hash, target_number, signature, id)| Precommit { target_hash, target_number, signature, id })
			.collect();
		Justification { round, target_hash, target_number, precommits }
	}

	pub fn biggest(&self) -> &Block {
		self.blocks.iter().max_by_key(|b| b.extrinsics.iter().map(Vec::len).sum::<usize>()).expect("blocks")
	}
}

impl Justification {
	pub fn payload(&self, p: &Precommit, set_id: u64) -> Vec<u8> {
		(1u8, p.target_hash, p.target_number, self.round, set_id).encode()
	}

	pub fn commit_payload(&self, set_id: u64) -> Vec<u8> {
		(1u8, self.target_hash, self.target_number, self.round, set_id).encode()
	}
}

pub struct Header {
	pub prefix: Vec<u8>,
	pub digest: Vec<Vec<u8>>,
	pub extension: Vec<u8>,
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> &'a [u8] {
	let (head, tail) = input.split_at(n);
	*input = tail;
	head
}

impl Header {
	pub fn parse(bytes: &[u8]) -> Header {
		let input = &mut &bytes[..];
		take(input, 32);
		Compact::<u32>::decode(input).expect("header number");
		take(input, 64);
		let prefix = bytes[..bytes.len() - input.len()].to_vec();
		let count = Compact::<u32>::decode(input).expect("digest length").0;
		let digest = (0..count)
			.map(|_| {
				let start = *input;
				let tag = take(input, 1)[0];
				if matches!(tag, 4 | 5 | 6) {
					take(input, 4);
				}
				if tag != 8 {
					<Vec<u8>>::decode(input).expect("digest item");
				}
				start[..start.len() - input.len()].to_vec()
			})
			.collect();
		Header { prefix, digest, extension: input.to_vec() }
	}

	pub fn seal(&self) -> &[u8] {
		self.digest.last().filter(|item| item[0] == 5).expect("seal")
	}

	pub fn unsealed(&self) -> Vec<u8> {
		let items = &self.digest[..self.digest.len() - 1];
		[&self.prefix[..], &Compact(items.len() as u32).encode(), &items.concat(), &self.extension].concat()
	}

	pub fn pre_hash(&self) -> [u8; 32] {
		blake2_256(&self.unsealed())
	}

	pub fn slot(&self) -> u64 {
		let item = self.digest.iter().find(|item| item[0] == 6 && &item[1..5] == b"BABE").expect("BABE pre-digest");
		let pre = <Vec<u8>>::decode(&mut &item[5..]).expect("pre-digest");
		u64::from_le_bytes(pre[5..13].try_into().unwrap())
	}
}

pub struct Signed {
	pub payload: Vec<u8>,
	pub size: usize,
}

pub fn signed_extrinsics(block: &Block) -> Vec<Signed> {
	block
		.extrinsics
		.iter()
		.filter_map(|xt| {
			let input = &mut &xt[..];
			Compact::<u32>::decode(input).ok()?;
			let version = take(input, 1)[0];
			if version != 0x84 || take(input, 1)[0] != 0 {
				return None;
			}
			take(input, 32);
			let scheme = take(input, 1)[0];
			take(input, if scheme == 2 { 65 } else { 64 });
			let payload = match input.len() > 256 {
				true => blake2_256(input).to_vec(),
				false => input.to_vec(),
			};
			Some(Signed { payload, size: xt.len() })
		})
		.collect()
}

pub fn submit_data(block: &Block) -> Vec<Vec<u8>> {
	block
		.extrinsics
		.iter()
		.filter_map(|xt| {
			let input = &mut &xt[..];
			Compact::<u32>::decode(input).ok()?;
			(take(input, 1)[0] == 0x84 && take(input, 1)[0] == 0).then_some(())?;
			take(input, 32);
			let scheme = take(input, 1)[0];
			take(input, if scheme == 2 { 65 } else { 64 });
			data_call(input)
		})
		.collect()
}

fn data_call(rest: &[u8]) -> Option<Vec<u8>> {
	(0..rest.len().min(48)).find_map(|start| {
		let input = &mut &rest[start..];
		let (pallet, call) = (take(input, 1).first().copied()?, input.first().copied()?);
		take(input, 1);
		let data = <Vec<u8>>::decode(input).ok()?;
		(pallet == 29 && call == 1 && input.is_empty() && data.len() > 0).then_some(data)
	})
}

pub fn dir() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

pub fn load() -> Vec<Network> {
	NETWORKS
		.iter()
		.map(|(key, ..)| {
			let path = dir().join(format!("{key}.scale"));
			let bytes = std::fs::read(&path).unwrap_or_else(|_| panic!("{} is missing, run `pq-bench fetch` first", path.display()));
			Network::decode(&mut &bytes[..]).expect("fixture")
		})
		.collect()
}

fn rpc(url: &str, method: &str, params: Value) -> Value {
	let body = json!({ "id": 1, "jsonrpc": "2.0", "method": method, "params": params });
	let mut response = ureq::post(url).header("User-Agent", "pq-bench").send_json(&body).expect("RPC request");
	let value: Value = response.body_mut().with_config().limit(1 << 28).read_json().expect("RPC response");
	if let Some(error) = value.get("error") {
		panic!("{method}: {error}");
	}
	value["result"].clone()
}

fn bytes(value: &Value) -> Vec<u8> {
	from_hex(value.as_str().expect("hex string")).expect("hex")
}

fn hex(bytes: &[u8]) -> String {
	format!("0x{}", HexDisplay::from(&bytes))
}

fn storage_key(pallet: &str, item: &str) -> String {
	hex(&[twox_128(pallet.as_bytes()), twox_128(item.as_bytes())].concat())
}

fn block(url: &str, label: &str, number: u32) -> Block {
	let hash = rpc(url, "chain_getBlockHash", json!([number]));
	let header = ["archive_v1_header", "archive_unstable_header"]
		.iter()
		.find_map(|method| {
			let body = json!({ "id": 1, "jsonrpc": "2.0", "method": method, "params": [hash] });
			let mut response = ureq::post(url).header("User-Agent", "pq-bench").send_json(&body).ok()?;
			let value: Value = response.body_mut().read_json().ok()?;
			value.get("result").filter(|r| r.is_string()).map(bytes)
		})
		.expect("raw header");
	let hash: [u8; 32] = bytes(&hash).try_into().unwrap();
	assert_eq!(blake2_256(&header), hash, "header of block {number} does not hash to its block hash");
	let block = rpc(url, "chain_getBlock", json!([hex(&hash)]));
	let extrinsics = block["block"]["extrinsics"].as_array().expect("extrinsics").iter().map(bytes).collect();
	Block { label: label.into(), number, hash, header, extrinsics }
}

pub fn fetch(key: &str, blocks: &[(String, u32)]) {
	let (_, name, url) = NETWORKS.iter().find(|(k, ..)| *k == key).expect("network");
	eprintln!("{name}: {url}");
	let head = rpc(url, "chain_getFinalizedHead", json!([]));
	let head_number = u32::from_str_radix(rpc(url, "chain_getHeader", json!([head]))["number"].as_str().unwrap().trim_start_matches("0x"), 16).unwrap();
	let spec_version = rpc(url, "state_getRuntimeVersion", json!([head]))["specVersion"].as_u64().unwrap() as u32;
	let config = bytes(&rpc(url, "state_call", json!(["BabeApi_configuration", "0x", head])));
	let (slot_duration_ms, epoch_length) = <(u64, u64)>::decode(&mut &config[..]).unwrap();
	let epoch = bytes(&rpc(url, "state_call", json!(["BabeApi_current_epoch", "0x", head])));
	let (index, start_slot, _, authorities, randomness) =
		<(u64, u64, u64, Vec<([u8; 32], u64)>, [u8; 32])>::decode(&mut &epoch[..]).expect("BABE epoch");

	let proof = bytes(&rpc(url, "grandpa_proveFinality", json!([head_number - 1000])));
	let (_, justification) = <([u8; 32], Vec<u8>)>::decode(&mut &proof[..]).expect("finality proof");
	let (_, target, _) = <(u64, [u8; 32], u32)>::decode(&mut &justification[..]).unwrap();
	let at = rpc(url, "chain_getHeader", json!([hex(&target)]))["parentHash"].clone();
	let set_id = u64::decode(&mut &bytes(&rpc(url, "state_getStorage", json!([storage_key("Grandpa", "CurrentSetId"), at])))[..]).unwrap();
	let grandpa = bytes(&rpc(url, "state_call", json!(["GrandpaApi_grandpa_authorities", "0x", at])));
	let grandpa_authorities = <Vec<([u8; 32], u64)>>::decode(&mut &grandpa[..]).expect("GRANDPA authorities");

	let mut all: Vec<(String, u32)> = blocks.to_vec();
	all.push(("recent".into(), head_number - 10));
	let blocks = all
		.iter()
		.map(|(label, number)| {
			eprintln!("  block {number} ({label})");
			block(url, label, *number)
		})
		.collect();
	let network = Network {
		key: key.into(),
		name: name.to_string(),
		spec_version,
		slot_duration_ms,
		epoch_length,
		blocks,
		finality: Finality { justification, set_id, authorities: grandpa_authorities },
		epoch: Epoch { index, start_slot, authorities, randomness },
	};
	check(&network);
	std::fs::create_dir_all(dir()).unwrap();
	let path = dir().join(format!("{key}.scale"));
	std::fs::write(&path, network.encode()).unwrap();
	eprintln!("  saved {}", path.display());
}

fn check(network: &Network) {
	use sp_core::ed25519;
	use sp_core::Pair;
	let j = network.justification();
	let valid = j
		.precommits
		.iter()
		.filter(|p| {
			let signature = ed25519::Signature::from_raw(p.signature);
			ed25519::Pair::verify(&signature, j.payload(p, network.finality.set_id), &ed25519::Public::from_raw(p.id))
		})
		.count();
	assert_eq!(valid, j.precommits.len(), "real GRANDPA signatures do not verify, the set id is wrong");
	eprintln!(
		"  justification of block {}: {} of {} authorities signed, all {} ed25519 signatures verify",
		j.target_number,
		j.precommits.len(),
		network.finality.authorities.len(),
		valid
	);
	for block in &network.blocks {
		let header = Header::parse(&block.header);
		assert_eq!(header.seal()[1..5], *b"BABE");
		eprintln!(
			"  block {}: {} extrinsics, {} signed, {} data submissions, header {} B, slot {}",
			block.number,
			block.extrinsics.len(),
			signed_extrinsics(block).len(),
			submit_data(block).len(),
			block.header.len(),
			header.slot()
		);
	}
}
