use crate::fixtures::{signed_extrinsics, Network};
use crate::report::{bytes, duration, ratio, text, Section, Table, Timing, Value};
use crate::schemes::{Key, Stats};

pub const ACCOUNT_ID: usize = 32;

pub fn keygen(key: &Key) -> Value {
	match key.keygen_note {
		"" => Value::Time(key.keygen),
		note => text(format!("{} <sub>{note}</sub>", duration(key.keygen.median))),
	}
}

fn summary(name: &str, size: usize, verify: Timing) -> String {
	format!("{name}: {}, verify {}", bytes(size), duration(verify.median))
}

pub fn glance<'a>(
	component: &str,
	today: (&str, usize, Timing),
	candidates: impl Iterator<Item = (&'a str, usize, Timing)> + Clone,
) -> [String; 4] {
	let smallest = candidates.clone().min_by_key(|c| c.1).unwrap();
	let fastest = candidates.min_by_key(|c| c.2.median).unwrap();
	let cell = |(name, size, verify): (&str, usize, Timing)| format!("{} ({})", summary(name, size, verify), ratio(size as f64, today.1 as f64));
	[component.into(), summary(today.0, today.1, today.2), cell(smallest), cell(fastest)]
}

pub fn accounts(networks: &[Network], keys: &[Key]) -> Section {
	let blocks: Vec<(&str, u32, Vec<_>)> =
		networks.iter().flat_map(|n| n.blocks.iter().map(move |b| (n.name.as_str(), b.number, signed_extrinsics(b)))).collect();
	let messages: Vec<Vec<u8>> = blocks.iter().flat_map(|(.., s)| s.iter().map(|x| x.payload.clone())).collect();
	let mut sizes: Vec<usize> = blocks.iter().flat_map(|(.., s)| s.iter().map(|x| x.size)).collect();
	sizes.sort();
	let median_tx = sizes[sizes.len() / 2];
	let (net, number, busiest) = blocks.iter().max_by_key(|(.., s)| s.len()).unwrap();
	let busy = busiest.len();

	let keys: Vec<&Key> = keys.iter().filter(|k| !k.stateful()).collect();
	eprintln!("  {} schemes over {} real transaction payloads", keys.len(), messages.len());
	let stats: Vec<Stats> = keys.iter().map(|k| k.stats(&messages)).collect();
	let per_tx = |pq: bool, s: &Stats| ACCOUNT_ID + s.signature + if pq { s.public_key } else { 0 };
	let base = per_tx(false, &stats[0]);

	let columns = ["Scheme", "Keygen", "Sign", "Verify", "Public key", "Signature", "Address + key + signature per tx"];
	let mut today = Table::new("Today (not PQ)", &columns);
	let tx_col = format!("Median real tx ({}) becomes", bytes(median_tx));
	let block_col = format!("Verify the {busy} signed txs of {net} block {number}");
	let mut pq = Table::new("PQ candidates", &[&columns[..], &[&tx_col, &block_col]].concat());
	for (k, s) in keys.iter().zip(&stats) {
		let mut row = vec![
			text(k.name),
			keygen(k),
			Value::Time(s.sign),
			Value::Time(s.verify),
			Value::Bytes(s.public_key),
			Value::Bytes(s.signature),
			Value::Bytes(per_tx(k.pq, s)),
		];
		match k.pq {
			false => today.rows.push(row),
			true => {
				let grown = median_tx + per_tx(true, s) - base;
				row.push(text(format!("{} (+{:.0} %)", bytes(grown), (grown - median_tx) as f64 / median_tx as f64 * 100.0)));
				row.push(Value::Time(s.verify.times(busy)));
				pq.rows.push(row);
			},
		}
	}

	let pqs = || keys.iter().zip(&stats).filter(|(k, _)| k.pq);
	let by = |name: &str| pqs().find(|(k, _)| k.name == name).unwrap().1;
	let (falcon, mldsa, slh, slh_f) = (by("Falcon-512"), by("ML-DSA-44"), by("SLH-DSA-SHA2-128s"), by("SLH-DSA-SHA2-128f"));
	Section {
		title: "Accounts (transaction signatures)".into(),
		intro: format!(
			"Every signed transaction carries an address and a signature. Measured on the {} real signed transaction payloads of the fetched blocks: the bytes a signer signs, hashed with blake2 when over 256 B as Substrate does. Only stateless schemes fit accounts: a stateful key breaks as soon as the user signs twice with the same state, for example from two wallets.",
			messages.len()
		),
		tables: vec![today, pq],
		notes: vec![
			"Today the address is the sr25519 public key itself: a transaction carries a 32 B address and a 64 B signature. A PQ public key is too big to be the address, so the address becomes a 32 B hash of the key and the key travels with each transaction. A chain could store the key on first use and send it only once.".into(),
			format!("The median real signed transaction of the fetched blocks is {} ({} signed transactions in {} blocks, mainnet data submissions included).", bytes(median_tx), sizes.len(), blocks.len()),
			"Sign and verify run on one thread. leanSPHINCS signs a 32 B message: payloads are hashed with Keccak-256 first, inside the timing.".into(),
		],
		findings: vec![format!(
			"**Accounts**: Falcon-512 is the smallest PQ account signature: {} per transaction instead of {}, verify in {}. ML-DSA-44 verifies in {} but needs {}. SLH-DSA-SHA2-128s needs {} and {} to sign; the fast variant SHA2-128f signs in {} but needs {}.",
			bytes(per_tx(true, falcon)),
			bytes(base),
			duration(falcon.verify.median),
			duration(mldsa.verify.median),
			bytes(per_tx(true, mldsa)),
			bytes(per_tx(true, slh)),
			duration(slh.sign.median),
			duration(slh_f.sign.median),
			bytes(per_tx(true, slh_f)),
		)],
		key: vec![glance("Accounts", (keys[0].name, base, stats[0].verify), pqs().map(|(k, s)| (k.name, per_tx(true, s), s.verify)))],
	}
}
