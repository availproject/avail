use crate::fixtures::{Header, Network};
use crate::report::{bytes, duration, grouped, ratio, text, time, Section, Table, Timing, Value, FAST, SLOW};
use crate::schemes::{Key, Stats};
use crate::signatures::{glance, keygen};
use avail_lean_xmss::{AuthoritySet, BabeAuthorityKeys, BabeEpoch, GrandpaJustification, GrandpaPrecommit, SigningKey, Vote};
use codec::{Compact, Decode, Encode};
use lean_xmss_leanvm_host::{avail_primary_threshold, JustificationShape, LeanVmBabeProver, LeanVmGrandpaProver};
use sha2::{Digest, Sha256};
use sp_core::crypto::{VrfPublic, VrfSecret};
use sp_core::sr25519::vrf::{VrfSignData, VrfSignature, VrfTranscript};
use sp_core::{ed25519, sr25519, Pair};
use sp_crypto_hashing::blake2_256;

pub const BLOCK_SECONDS: f64 = 6.0;
pub const MAX_AUTHORITIES: usize = 1200;
const LOG_INV_RATE: usize = 2;

fn seed(i: usize) -> [u8; 32] {
	let mut s = [0u8; 32];
	s[..8].copy_from_slice(&(i as u64).to_le_bytes());
	s
}

fn span(seconds: f64) -> String {
	match seconds / 86_400.0 {
		d if d < 1.0 => format!("{:.0} min", seconds / 60.0),
		d if d < 365.0 => format!("{d:.1} days"),
		d if d < 1e6 => format!("{} years", grouped((d / 365.25).round() as usize)),
		_ => "forever".into(),
	}
}

fn lasts(key: &Key, signatures_per_block: f64) -> Value {
	match key.log_lifetime {
		None => text("no state"),
		Some(l) => text(format!("2^{l} one-time keys, {}", span(2f64.powi(l as i32) / signatures_per_block * BLOCK_SECONDS))),
	}
}

fn supermajority(n: usize) -> usize {
	n * 2 / 3 + 1
}

fn justification_size(signers: usize, signature: usize, id: usize) -> usize {
	8 + 32 + 4 + Compact(signers as u32).encode().len() + signers * (36 + signature + id) + 1
}

pub fn grandpa_votes(networks: &[Network], keys: &[Key]) -> Section {
	let net = &networks[0];
	let j = net.justification();
	let set_id = net.finality.set_id;
	let messages: Vec<Vec<u8>> = j.precommits.iter().map(|p| j.payload(p, set_id)).collect();
	let real = time(&FAST, |i| {
		let p = &j.precommits[i % j.precommits.len()];
		ed25519::Pair::verify(&ed25519::Signature::from_raw(p.signature), j.payload(p, set_id), &ed25519::Public::from_raw(p.id))
	});
	eprintln!("  {} schemes over the {} real precommits of {} block {}", keys.len(), messages.len(), net.name, j.target_number);
	let stats: Vec<Stats> = keys.iter().map(|k| k.stats(&messages)).collect();

	let columns = ["Scheme", "Keygen", "Sign", "Verify", "Public key", "Signature", "Key lasts (2 votes per 6 s round)"];
	let mut today = Table::new("Today (not PQ)", &columns);
	let mut pq = Table::new("PQ candidates", &columns);
	for (k, s) in keys.iter().zip(&stats) {
		let row = vec![
			text(k.name),
			keygen(k),
			Value::Time(s.sign),
			Value::Time(s.verify),
			Value::Bytes(s.public_key),
			Value::Bytes(s.signature),
			lasts(k, 2.0),
		];
		match (k.pq, k.name) {
			(false, "ed25519") => {
				today.rows.push(row);
				today.rows.push(vec![
					text(format!("ed25519, the {} real signatures", messages.len())),
					text("-"),
					text("-"),
					Value::Time(real),
					Value::Bytes(32),
					Value::Bytes(64),
					text("no state"),
				]);
			},
			(true, _) => pq.rows.push(row),
			_ => {},
		}
	}
	let ed = &stats[keys.iter().position(|k| k.name == "ed25519").unwrap()];
	let by = |name: &str| &stats[keys.iter().position(|k| k.name == name).unwrap()];
	let (xmss, sig2) = (by("leanXMSS (Keccak)"), by("leanSig (Poseidon2)"));
	let lean_sig = keys.iter().find(|k| k.name == "leanSig (Poseidon2)").unwrap();
	Section {
		title: "GRANDPA votes".into(),
		intro: format!(
			"Each validator signs a prevote and a precommit every round. Measured on the {} real precommits of the {} justification of block {} (53 B each: target hash, number, round {}, set id {}). The real ed25519 signatures are verified as they are.",
			messages.len(),
			net.name,
			j.target_number,
			j.round,
			set_id
		),
		tables: vec![today, pq],
		notes: vec![
			"Stateful schemes (leanXMSS, leanSig) sign the Keccak-256 of the payload with a one-time key. A one-time key must never sign twice: the node keeps a counter that must survive restarts and must never run on two machines with the same key.".into(),
			format!("leanXMSS keygen is measured on a key pruned to 2^{} leaves; a full key covers 2^32 leaves. leanSig keygen covers 2^{} epochs and runs on all threads, measured once.", crate::schemes::LEAN_XMSS_LEAVES, lean_sig.log_lifetime.unwrap()),
			"leanSig samples sign the same epoch with different messages (fine for timing, never for real use). leanSig sign retries the encoding until it hits its target sum, so its time varies.".into(),
			"`Key lasts` assumes one round per 6 s block and two signatures per round. leanSig keys must be rotated before they run out, with a new key registered on chain.".into(),
		],
		findings: vec![format!(
			"**GRANDPA votes**: a leanXMSS (Keccak) vote is {} against 64 B for ed25519 ({}) and verifies in {} against {}. leanSig (Poseidon2) is {} but its 2^{} key lasts only {} at one round per 6 s.",
			bytes(xmss.signature),
			ratio(xmss.signature as f64, 64.0),
			duration(xmss.verify.median),
			duration(ed.verify.median),
			bytes(sig2.signature),
			lean_sig.log_lifetime.unwrap(),
			span(2f64.powi(lean_sig.log_lifetime.unwrap() as i32) / 2.0 * BLOCK_SECONDS)
		)],
		key: vec![glance(
			"GRANDPA vote",
			("ed25519", 64, ed.verify),
			keys.iter().zip(&stats).filter(|(k, _)| k.pq).map(|(k, s)| (k.name, s.signature, s.verify)),
		)],
	}
}

pub struct Aggregate {
	pub authorities: usize,
	pub signers: usize,
	pub prove: Timing,
	pub verify: Timing,
	pub proof: usize,
	pub cycles: usize,
}

fn aggregate(authorities: usize, commit: &GrandpaPrecommit) -> Aggregate {
	eprintln!("  leanVM justification proof for {authorities} authorities");
	let keys: Vec<SigningKey> = (0..authorities).map(|i| SigningKey::pruned(&seed(i), 0..=0).expect("leanXMSS key")).collect();
	let shape = JustificationShape::smallest(authorities).expect("shape");
	let set = AuthoritySet::new(keys.iter().map(SigningKey::public_key).collect());
	let message = commit.message();
	let votes: Vec<Vote> = keys
		.iter()
		.take(shape.signer_count())
		.enumerate()
		.map(|(i, k)| Vote::new(i as u32, commit.target_hash(), commit.target_number(), k.sign(&message, 0).expect("sign")))
		.collect();
	let justification = GrandpaJustification::with_ancestry(*commit, votes, Vec::new());
	let prover = LeanVmGrandpaProver::new(LOG_INV_RATE).expect("prover");
	let mut proof = None;
	let prove = time(&SLOW, |_| proof = Some(prover.prove(&set, &justification).expect("prove")));
	let proof = proof.unwrap();
	let digest = justification.statement_digest(&set);
	proof.verify_statement(digest).expect("leanVM proof does not verify");
	Aggregate {
		authorities,
		signers: shape.signer_count(),
		prove,
		verify: time(&FAST, |_| proof.verify_statement(digest).expect("verify")),
		proof: proof.proof_bytes().len(),
		cycles: proof.cycle_count(),
	}
}

pub fn grandpa_justifications(networks: &[Network], keys: &[Key]) -> (Section, Vec<Aggregate>) {
	let real: Vec<(&Network, usize, usize, usize, Timing)> = networks
		.iter()
		.map(|n| {
			let j = n.justification();
			let verify = time(&FAST, |_| {
				j.precommits.iter().all(|p| {
					ed25519::Pair::verify(&ed25519::Signature::from_raw(p.signature), j.payload(p, n.finality.set_id), &ed25519::Public::from_raw(p.id))
				})
			});
			(n, n.finality.authorities.len(), j.precommits.len(), n.finality.justification.len(), verify)
		})
		.collect();
	let (mainnet_n, mainnet_s) = (real[0].1, real[0].2);
	let max_s = supermajority(MAX_AUTHORITIES);
	let one = |k: &Key| k.stats(&[real[0].0.justification().commit_payload(real[0].0.finality.set_id)]);
	let stats: Vec<(&Key, Stats)> = keys.iter().filter(|k| k.pq || k.name == "ed25519").map(|k| (k, one(k))).collect();
	let ed = &stats.iter().find(|(k, _)| k.name == "ed25519").unwrap().1;

	let mut today = Table::new("Today: ed25519 (not PQ)", &["Justification", "Signatures", "Size", "Verify all signatures"]);
	for (n, authorities, signers, size, verify) in &real {
		today.rows.push(vec![text(format!("{} (real)", n.name)), text(format!("{signers} of {authorities}")), Value::Bytes(*size), Value::Time(*verify)]);
	}
	today.rows.push(vec![
		text(format!("Largest set allowed ({MAX_AUTHORITIES} validators)")),
		text(format!("{max_s} of {MAX_AUTHORITIES}")),
		Value::Bytes(justification_size(max_s, 64, 32)),
		Value::Time(ed.verify.times(max_s)),
	]);

	let mainnet_col = format!("Mainnet size ({mainnet_s} of {mainnet_n})");
	let max_col = format!("Size at {max_s} of {MAX_AUTHORITIES}");
	let mut raw = Table::new(
		"PQ candidates, signatures sent one by one",
		&["Scheme", &mainnet_col, "Verify all (mainnet)", &max_col, &format!("Verify all ({max_s})")],
	);
	for (k, s) in stats.iter().filter(|(k, _)| k.pq) {
		raw.rows.push(vec![
			text(k.name),
			Value::Bytes(justification_size(mainnet_s, s.signature, s.public_key)),
			Value::Time(s.verify.times(mainnet_s)),
			Value::Bytes(justification_size(max_s, s.signature, s.public_key)),
			Value::Time(s.verify.times(max_s)),
		]);
	}

	let j = networks[0].justification();
	let commit = GrandpaPrecommit::new(j.target_hash, j.target_number, j.round, networks[0].finality.set_id);
	let mut sizes: Vec<usize> = real.iter().map(|r| r.1).collect();
	sizes.push(MAX_AUTHORITIES);
	let aggregates: Vec<Aggregate> = sizes.iter().map(|&n| aggregate(n, &commit)).collect();
	let xmss = &stats.iter().find(|(k, _)| k.name == "leanXMSS (Keccak)").unwrap().1;
	let mut agg = Table::new(
		"PQ candidate, leanXMSS (Keccak) aggregated into one leanVM proof",
		&["Authorities", "Signers", "Prove (all threads)", "Verify", "Proof", "Same votes sent one by one", "leanVM cycles"],
	);
	for a in &aggregates {
		agg.rows.push(vec![
			text(a.authorities.to_string()),
			text(a.signers.to_string()),
			Value::Time(a.prove),
			Value::Time(a.verify),
			Value::Bytes(a.proof),
			Value::Bytes(justification_size(a.signers, xmss.signature, xmss.public_key)),
			text(grouped(a.cycles)),
		]);
	}

	let by = |name: &str| &stats.iter().find(|(k, _)| k.name == name).unwrap().1;
	let falcon = by("Falcon-512");
	let big = aggregates.last().unwrap();
	let main = &aggregates[0];
	let finding = format!(
		"**GRANDPA justifications**: one leanVM proof replaces all the votes. For the real mainnet set ({mainnet_s} of {mainnet_n}) it is {} and verifies in {}, against {} sent one by one with leanXMSS and {} with Falcon-512. At {MAX_AUTHORITIES} validators the proof is {} (proved in {} on this {}-thread machine) against {} of raw leanXMSS votes.",
		bytes(main.proof),
		duration(main.verify.median),
		bytes(justification_size(mainnet_s, xmss.signature, xmss.public_key)),
		bytes(justification_size(mainnet_s, falcon.signature, falcon.public_key)),
		bytes(big.proof),
		duration(big.prove.median),
		std::thread::available_parallelism().map_or(0, |n| n.get()),
		bytes(justification_size(big.signers, xmss.signature, xmss.public_key)),
	);
	let mut key = glance(
		&format!("GRANDPA justification ({mainnet_s} of {mainnet_n})"),
		("ed25519", real[0].3, real[0].4),
		stats.iter().filter(|(k, _)| k.pq).map(|(k, s)| (k.name, justification_size(mainnet_s, s.signature, s.public_key), s.verify.times(mainnet_s))),
	);
	key[2] = format!("leanVM proof: {}, verify {} ({})", bytes(main.proof), duration(main.verify.median), ratio(main.proof as f64, real[0].3 as f64));
	let section = Section {
		title: "GRANDPA justifications".into(),
		intro: "A justification proves a block final: it carries the precommits of more than 2/3 of the validators. Light clients, bridges and syncing nodes download and verify it. Raw sizes count, per vote, the 36 B target, the signature and the public key (today the authority id is the ed25519 public key).".into(),
		tables: vec![today, raw, agg],
		notes: vec![
			format!("Mainnet has {mainnet_n} GRANDPA authorities and Infinity {}; Avail allows up to {MAX_AUTHORITIES} (`MaxActiveValidators`).", real.get(1).map_or(0, |r| r.1)),
			"The leanVM proofs reuse the real mainnet commit (target, number, round, set id). The keys are generated: no validator has a leanXMSS key yet. Every signer votes for the target itself. Prover: leanVM at log inverse rate 2, through the `lean-xmss-leanvm-host` crate of `availproject/pqc-bench`.".into(),
			"The first proof of each shape also compiles its program; it is a warm-up and is not timed. Proving uses all threads; verifying uses one.".into(),
			"`Verify all` for the raw rows is the number of signatures times one measured verify, on one thread.".into(),
		],
		findings: vec![finding],
		key: vec![key],
	};
	(section, aggregates)
}

fn pre_digest(header: &Header) -> Vec<u8> {
	let item = header.digest.iter().find(|item| item[0] == 6 && &item[1..5] == b"BABE").expect("BABE pre-digest");
	Vec::<u8>::decode(&mut &item[5..]).expect("pre-digest")
}

fn real_seals(networks: &[Network]) -> Vec<([u8; 32], sr25519::Public, sr25519::Signature)> {
	networks
		.iter()
		.flat_map(|n| {
			n.blocks.iter().filter_map(|b| {
				let header = Header::parse(&b.header);
				let pre = pre_digest(&header);
				let author = u32::from_le_bytes(pre[1..5].try_into().unwrap()) as usize;
				let public = sr25519::Public::from_raw(n.epoch.authorities.get(author)?.0);
				let seal = Vec::<u8>::decode(&mut &header.seal()[5..]).ok()?;
				let signature = sr25519::Signature::from_raw(seal.try_into().ok()?);
				let message = header.pre_hash();
				sr25519::Pair::verify(&signature, message, &public).then_some((message, public, signature))
			})
		})
		.collect()
}

pub fn babe_seal(networks: &[Network], keys: &[Key]) -> (Section, Timing) {
	let headers: Vec<(&Network, Header, usize)> =
		networks.iter().flat_map(|n| n.blocks.iter().map(move |b| (n, Header::parse(&b.header), b.header.len()))).collect();
	let messages: Vec<Vec<u8>> = headers.iter().map(|(_, h, _)| h.pre_hash().to_vec()).collect();
	let seals = real_seals(networks);
	eprintln!("  {} schemes over {} real header hashes, {} real seals verify", keys.len(), messages.len(), seals.len());
	let stats: Vec<Stats> = keys.iter().map(|k| k.stats(&messages)).collect();
	let seal_item = |sig: usize| 1 + 4 + Compact(sig as u32).encode().len() + sig;
	let today_seal = seal_item(64);
	let recent = |key: &str| headers.iter().rev().find(|(n, ..)| n.key == key).map(|(_, _, size)| *size).unwrap();
	let (mainnet, infinity) = (recent("mainnet"), recent("infinity"));
	let blocks_per_day = 86_400.0 / BLOCK_SECONDS;

	let main_col = format!("Recent mainnet header ({})", bytes(mainnet));
	let inf_col = format!("Recent Infinity header ({})", bytes(infinity));
	let columns = ["Scheme", "Sign", "Verify", "Signature", "Seal digest item", &main_col, &inf_col];
	let mut today = Table::new("Today (not PQ)", &columns);
	let mut pq = Table::new("PQ candidates", &[&columns[..], &["Extra chain growth per day (6 s blocks)", "Key lasts (1 seal per authored block)"]].concat());
	for (k, s) in keys.iter().zip(&stats) {
		let item = seal_item(s.signature);
		let grown = |h: usize| text(format!("{} (+{:.0} %)", bytes(h + item - today_seal), (item - today_seal.min(item)) as f64 / h as f64 * 100.0));
		let mut row = vec![text(k.name), Value::Time(s.sign), Value::Time(s.verify), Value::Bytes(s.signature), Value::Bytes(item), grown(mainnet), grown(infinity)];
		match (k.pq, k.name) {
			(false, "sr25519") => {
				today.rows.push(row);
				if !seals.is_empty() {
					let real = time(&FAST, |i| {
						let (m, p, s) = &seals[i % seals.len()];
						sr25519::Pair::verify(s, m, p)
					});
					today.rows.push(vec![
						text(format!("sr25519, the {} real seals", seals.len())),
						text("-"),
						Value::Time(real),
						Value::Bytes(64),
						Value::Bytes(today_seal),
						text("-"),
						text("-"),
					]);
				}
			},
			(true, _) => {
				row.push(Value::Bytes(((item - today_seal) as f64 * blocks_per_day) as usize));
				row.push(lasts(k, 1.0));
				pq.rows.push(row);
			},
			_ => {},
		}
	}
	let sr = &stats[0];
	let by = |name: &str| &stats[keys.iter().position(|k| k.name == name).unwrap()];
	let (falcon, xmss) = (by("Falcon-512"), by("leanXMSS (Keccak)"));
	let section = Section {
		title: "BABE seal".into(),
		intro: format!(
			"The block author signs the header hash and puts the signature in a `Seal` digest item of every header. Measured on the hashes of the {} real headers fetched. The real sr25519 seals are checked against the real BABE authorities.",
			messages.len()
		),
		tables: vec![today, pq],
		notes: vec![
			format!("Headers are hashed without their seal, as BABE does. Header growth is on the most recent real header of each network; the biggest header fetched (mainnet, many data rows) is {}.", bytes(headers.iter().map(|h| h.2).max().unwrap())),
			"Extra chain growth counts the seal alone, one header every 6 s. Every node stores and every light client downloads it.".into(),
			"Stateful keys: a leanXMSS key spends one leaf per authored block. The leanSig row assumes one epoch per slot authored, as a lower bound; with epoch = slot number the key would last 2^18 slots, about 18 days at 6 s.".into(),
		],
		findings: vec![format!(
			"**BABE seal**: with Falcon-512 the seal grows from {} to {} per header ({} more per day at 6 s blocks); with leanXMSS to {} ({} more per day).",
			bytes(today_seal),
			bytes(seal_item(falcon.signature)),
			bytes(((seal_item(falcon.signature) - today_seal) as f64 * blocks_per_day) as usize),
			bytes(seal_item(xmss.signature)),
			bytes(((seal_item(xmss.signature) - today_seal) as f64 * blocks_per_day) as usize),
		)],
		key: vec![glance(
			"BABE seal",
			("sr25519", today_seal, sr.verify),
			keys.iter().zip(&stats).filter(|(k, _)| k.pq).map(|(k, s)| (k.name, seal_item(s.signature), s.verify)),
		)],
	};
	(section, sr.verify)
}

pub fn babe_slot(networks: &[Network]) -> (Section, Timing) {
	let net = &networks[0];
	let block = net.blocks.last().unwrap();
	let header = Header::parse(&block.header);
	let slot = header.slot();
	let epoch = &net.epoch;
	let randomness = epoch.randomness;
	let epoch_slots = epoch.start_slot..epoch.start_slot + net.epoch_length;
	let sign_data = |slot: u64| {
		VrfSignData::new(VrfTranscript::new(
			b"BABE",
			&[(b"slot number", &slot.to_le_bytes()), (b"current epoch", &epoch.index.to_le_bytes()), (b"chain randomness", &randomness)],
		))
	};
	let pre = pre_digest(&header);
	let author = u32::from_le_bytes(pre[1..5].try_into().unwrap()) as usize;
	let real = match (pre[0], epoch_slots.contains(&slot), epoch.authorities.get(author)) {
		(1 | 3, true, Some((id, _))) => {
			let public = sr25519::Public::from_raw(*id);
			VrfSignature::decode(&mut &pre[13..]).ok().filter(|sig| public.vrf_verify(&sign_data(slot), sig)).map(|sig| (public, sig))
		},
		_ => None,
	};

	let pair = sr25519::Pair::generate().0;
	let public = pair.public();
	let vrf = pair.vrf_sign(&sign_data(slot));
	let vrf_size = vrf.encode().len();
	let vrf_claim = time(&FAST, |i| pair.vrf_sign(&sign_data(slot + i as u64)));
	let vrf_verify = time(&FAST, |_| public.vrf_verify(&sign_data(slot), &vrf));

	let range = epoch_slots.start as u32..epoch_slots.end as u32;
	let mut vrf_key = None;
	let lean_setup = time(&SLOW, |i| vrf_key = Some(lean_vrf::VrfKey::pruned([i as u8; 32], range.clone()).expect("lean_vrf key")));
	let vrf_key = vrf_key.unwrap();
	let root = vrf_key.root();
	let in_epoch = |i: usize| epoch_slots.start + (i as u64 % net.epoch_length);
	let lean_claim = time(&FAST, |i| {
		let s = in_epoch(i);
		let proof = vrf_key.proof(s as u32).expect("slot in key");
		avail_lean_xmss::primary_score(&proof[0], &randomness, s, epoch.index)
	});
	let proofs: Vec<(u64, lean_vrf::VrfProof)> = (0..64).map(|i| (in_epoch(i), vrf_key.proof(in_epoch(i) as u32).unwrap())).collect();
	assert!(proofs.iter().all(|(s, p)| lean_vrf::verify_vrf_proof(&root, *s, p)), "lean_vrf rejected its own proof");
	let lean_verify = time(&FAST, |i| {
		let (s, p) = &proofs[i % proofs.len()];
		lean_vrf::verify_vrf_proof(&root, *s, p) && avail_lean_xmss::primary_score(&p[0], &randomness, *s, epoch.index) > 0
	});
	let lean_size = std::mem::size_of::<lean_vrf::VrfProof>();

	let length = net.epoch_length as usize;
	let mut chain = vec![[0u8; 32]; length + 1];
	let chain_setup = time(&FAST, |i| {
		chain[length] = [i as u8; 32];
		for s in (0..length).rev() {
			chain[s] = blake2_256(&chain[s + 1]);
		}
	});
	let n = epoch.authorities.len() as u64;
	let owner = |s: u64| u64::from_le_bytes(blake2_256(&(randomness, s).encode())[..8].try_into().unwrap()) % n;
	let step = (slot - epoch.start_slot) as usize + 1;
	let chain_claim = time(&FAST, |i| (owner(slot + i as u64), chain[step]));
	let chain_verify = time(&FAST, |_| owner(slot) < n && blake2_256(&chain[step]) == chain[step - 1]);

	let pre_size = |proof: usize| 1 + 4 + 8 + proof;
	let columns = ["Scheme", "Setup per epoch", "Claim a slot", "Verify a claim", "Proof", "Pre-digest"];
	let mut today = Table::new("Today (not PQ)", &columns);
	today.rows.push(vec![text("sr25519 VRF"), text("none"), Value::Time(vrf_claim), Value::Time(vrf_verify), Value::Bytes(vrf_size), Value::Bytes(pre_size(vrf_size))]);
	if let Some((public, sig)) = &real {
		today.rows.push(vec![
			text(format!("sr25519 VRF, real claim of block {}", block.number)),
			text("-"),
			text("-"),
			Value::Time(time(&FAST, |_| public.vrf_verify(&sign_data(slot), sig))),
			Value::Bytes(vrf_size),
			Value::Bytes(pre_size(vrf_size)),
		]);
	}
	let mut pq = Table::new("PQ candidates", &columns);
	pq.rows.push(vec![text("lean_vrf (Keccak Merkle tree)"), Value::Time(lean_setup), Value::Time(lean_claim), Value::Time(lean_verify), Value::Bytes(lean_size), Value::Bytes(pre_size(lean_size))]);
	pq.rows.push(vec![text("Hash slot + hash-chain reveal"), Value::Time(chain_setup), Value::Time(chain_claim), Value::Time(chain_verify), Value::Bytes(32), Value::Bytes(pre_size(32))]);

	let section = Section {
		title: "BABE slot election".into(),
		intro: format!(
			"Who may author a slot. Today a validator wins a primary slot with an sr25519 VRF. Measured with the real epoch {} of {} ({} slots, {} authorities, real randomness) at the slot of block {}{}.",
			epoch.index,
			net.name,
			net.epoch_length,
			epoch.authorities.len(),
			block.number,
			if real.is_some() { ", whose real VRF claim verifies" } else { "" }
		),
		tables: vec![today, pq],
		notes: vec![
			"lean_vrf: each validator commits to a Merkle tree of per-slot secrets for the epoch (the root is registered on chain). A claim reveals the slot's secret with its Merkle path; the secret scores the slot against the threshold, as `primary_score` in `pqc-bench`. The output is unpredictable to others until revealed, but the validator knows all its future scores.".into(),
			"Hash slot + reveal: the author of a slot is `blake2_256(randomness, slot) mod n`, known to everyone in advance. The author proves it is itself by revealing the next preimage of a hash chain whose head is registered on chain. Simple, but the schedule is public: it helps a targeted attack on the next authors.".into(),
			"Setup builds the tree or chain over one real epoch. Claim and verify run on one thread.".into(),
		],
		findings: vec![format!(
			"**BABE slot election**: the lean_vrf claim is {} in each header against {} today; verifying it ({}) is {} than the sr25519 VRF ({}).",
			bytes(lean_size),
			bytes(vrf_size),
			duration(lean_verify.median),
			if lean_verify.median < vrf_verify.median { "faster" } else { "slower" },
			duration(vrf_verify.median)
		)],
		key: vec![glance(
			"BABE slot claim",
			("sr25519 VRF", vrf_size, vrf_verify),
			[("lean_vrf", lean_size, lean_verify), ("Hash slot + reveal", 32, chain_verify)].into_iter(),
		)],
	};
	(section, vrf_verify)
}

pub fn babe_range(networks: &[Network], seal_verify: Timing, vrf_verify: Timing) -> Section {
	let net = &networks[0];
	let recent = net.blocks.last().unwrap();
	let big = net.biggest();
	let epoch = &net.epoch;
	let start = epoch.start_slot as u32;
	let real_n = epoch.authorities.len();
	let cases = [(real_n, 1, recent), (real_n, 16, recent), (real_n, 1, big), (MAX_AUTHORITIES, 16, recent)];
	let prover = LeanVmBabeProver::new(LOG_INV_RATE).expect("prover");
	let mut keys: Vec<BabeAuthorityKeys> = Vec::new();

	let columns = ["Authorities", "Headers", "Header extension"];
	let mut today = Table::new("Today: check each header natively (not PQ)", &[&columns[..], &["Verify (seal + VRF per header)", "Headers to download"]].concat());
	let mut pq = Table::new(
		"PQ candidate, leanXMSS seals + lean_vrf claims proven in one leanVM proof",
		&[&columns[..], &["Prove (all threads)", "Verify", "Proof", "leanVM cycles"]].concat(),
	);
	let mut results = Vec::new();
	for (n, count, block) in cases {
		eprintln!("  leanVM BABE range: {n} authorities, {count} headers, block {}", block.number);
		while keys.len() < n {
			keys.push(BabeAuthorityKeys::generate(&seed(keys.len()), 0..=63, start..start + 720).expect("BABE keys"));
		}
		let threshold = avail_primary_threshold(n).expect("threshold");
		let babe = BabeEpoch::new(epoch.index, epoch.start_slot, epoch.randomness, keys[..n].iter().map(BabeAuthorityKeys::authority).collect(), threshold);
		let header = Header::parse(&block.header);
		let parent: [u8; 32] = block.header[..32].try_into().unwrap();
		let slots: Vec<u64> = (1..=count as u64).map(|o| epoch.start_slot + o).collect();
		let range = avail_lean_xmss::build_range(&babe, &keys[..n], parent, block.number, &slots, &[], &header.extension).expect("BABE range");
		let mut proof = None;
		let prove = time(&SLOW, |_| proof = Some(prover.prove(&babe, &range).expect("prove")));
		let proof = proof.unwrap();
		let digest = range.statement_digest(&babe);
		proof.verify_statement(digest).expect("leanVM BABE proof does not verify");
		let verify = time(&FAST, |_| proof.verify_statement(digest).expect("verify"));
		let ext = text(format!("{} (block {})", bytes(header.extension.len()), block.number));
		today.rows.push(vec![
			text(n.to_string()),
			text(count.to_string()),
			ext.clone(),
			Value::Time(Timing { median: (seal_verify.median + vrf_verify.median) * count as u32, p99: (seal_verify.p99 + vrf_verify.p99) * count as u32, samples: seal_verify.samples }),
			Value::Bytes(block.header.len() * count),
		]);
		pq.rows.push(vec![text(n.to_string()), text(count.to_string()), ext, Value::Time(prove), Value::Time(verify), Value::Bytes(proof.proof_bytes().len()), text(grouped(proof.cycle_count()))]);
		results.push((n, count, prove, verify, proof.proof_bytes().len(), block.header.len() * count));
	}
	let r16 = &results[1];
	Section {
		title: "BABE header ranges (leanVM)".into(),
		intro: format!(
			"A light client or bridge that follows BABE checks every header's seal and slot claim. With PQ seals and lean_vrf claims, one leanVM proof can cover a range of headers. Built on the real mainnet epoch {} ({} authorities, real randomness), the real parent hash and number, and the real header extensions (data commitments) of blocks {} and {}.",
			epoch.index,
			real_n,
			recent.number,
			big.number
		),
		tables: vec![today, pq],
		notes: vec![
			"The keys are generated (64 seals per authority, VRF over 720 slots); the slots follow the epoch start. Prover: `lean-xmss-leanvm-host` of `availproject/pqc-bench`, log inverse rate 2. The first proof of each shape compiles its program and is not timed.".into(),
			"Today's row is sr25519 seal verify plus sr25519 VRF verify per header, from the two sections above. It needs the full headers; the proof replaces their signatures and claims but the client still needs the header hashes it cares about.".into(),
		],
		findings: vec![format!(
			"**BABE header ranges**: one leanVM proof covers {} headers with {} authorities in {} and verifies in {}; it was proven in {}, against a 6 s block time.",
			r16.1,
			r16.0,
			bytes(r16.4),
			duration(r16.3.median),
			duration(r16.2.median)
		)],
		key: vec![],
	}
}

pub fn header_hash(networks: &[Network]) -> Section {
	let mut headers: Vec<(String, &[u8])> = networks
		.iter()
		.flat_map(|n| n.blocks.iter().map(move |b| (format!("{} {}", n.name, b.number), &b.header[..])))
		.collect();
	headers.sort_by_key(|h| std::cmp::Reverse(h.1.len()));
	headers.dedup_by_key(|h| h.1.len());
	let headers: Vec<_> = [headers.first(), headers.get(headers.len() / 2), headers.last()].into_iter().flatten().collect();
	let columns: Vec<String> = std::iter::once("Hash".into()).chain(headers.iter().map(|(name, h)| format!("{name} ({})", bytes(h.len())))).collect();
	let columns: Vec<&str> = columns.iter().map(String::as_str).collect();
	let row = |name: &str, f: &dyn Fn(&[u8]) -> [u8; 32]| -> Vec<Value> {
		std::iter::once(text(name)).chain(headers.iter().map(|(_, h)| Value::Time(time(&FAST, |_| f(h))))).collect()
	};
	let mut today = Table::new("Today (already PQ)", &columns);
	today.rows.push(row("Blake2b-256", &|h| blake2_256(h)));
	let mut pq = Table::new("Candidates", &columns);
	pq.rows.push(row("Keccak-256", &|h| keccak256::hash(h)));
	pq.rows.push(row("SHA-256", &|h| Sha256::digest(h).into()));
	let biggest = |table: &Table| match table.rows[0][1] {
		Value::Time(t) => t,
		_ => unreachable!(),
	};
	let (b, k) = (biggest(&today), biggest(&pq));
	Section {
		title: "Header hash".into(),
		intro: "256-bit hashes already resist quantum computers (Grover only halves their security to 128 bits). The question is which hash the PQ proofs can prove cheaply: leanVM proves Keccak-256, so headers hashed with Keccak are cheaper to prove. Measured on real headers.".into(),
		tables: vec![today, pq],
		notes: vec!["One thread. Keccak-256 is the leanVM `keccak256` crate, SHA-256 is `sha2`.".into()],
		findings: vec![format!(
			"**Header hash**: switching headers from Blake2b to Keccak-256 costs {} instead of {} on the biggest real header ({}): negligible next to the 6 s block time.",
			duration(k.median),
			duration(b.median),
			bytes(headers[0].1.len())
		)],
		key: vec![],
	}
}
