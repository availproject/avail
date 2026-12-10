use crate::fixtures::{submit_data, Network};
use crate::report::{bytes, duration, ratio, text, time, Budget, Section, Table, Timing, Value};
use avail_core::FriParamsVersion;
use avail_fri::core::B128;
use avail_fri::e2e_helpers::commit_bytes;
use codec::Encode;

const BITS_PER_QUERY: f64 = 0.415_037_499_278_843_8;
pub const TODAY: usize = 128;
pub const SECURE: usize = 309;
const SCALED_MIB: [usize; 4] = [4, 8, 16, 32];
const BUDGET: Budget = Budget { max: 40, min: 15, seconds: 15.0 };

struct Run {
	commit: Timing,
	prove: Timing,
	verify: Timing,
	size: usize,
}

fn run(data: &[u8], queries: usize) -> Run {
	let mut cfg = FriParamsVersion::V0.to_config(0);
	cfg.num_test_queries = queries;
	let commit = time(&BUDGET, |_| commit_bytes(cfg.clone(), data).expect("FRI commit"));
	let (pcs, ctx, packed, commit_output, _) = commit_bytes(cfg, data).expect("FRI commit");
	let point = pcs.sample_evaluation_point(&mut rand::rng());
	let claim = pcs.calculate_evaluation_claim(&packed.packed_values, &point).expect("FRI claim");
	let prove = || {
		let (codeword, prover, proof) = pcs.prove_with_openings::<B128>(packed.packed_mle.clone(), &ctx, &commit_output, &point).expect("FRI prove");
		pcs.build_eval_proof_bundle(&proof, &codeword, &prover, 0).expect("FRI bundle")
	};
	let bundle = prove();
	pcs.verify_eval_proof_bundle(&bundle, claim, &point, &ctx).expect("FRI verify");
	Run {
		commit,
		prove: time(&BUDGET, |_| prove()),
		verify: time(&BUDGET, |_| pcs.verify_eval_proof_bundle(&bundle, claim, &point, &ctx)),
		size: bundle.encode().len(),
	}
}

pub fn fri(networks: &[Network]) -> Section {
	let net = &networks[0];
	let big = net.biggest();
	let submissions = submit_data(big);
	let largest = submissions.iter().max_by_key(|d| d.len()).unwrap().clone();
	let recent = net.blocks.iter().filter(|b| b.number != big.number).map(|b| (b.number, submit_data(b).concat())).max_by_key(|b| b.1.len()).unwrap();
	let block = submissions.concat();
	let mut sets = vec![
		(format!("Largest real submission (block {})", big.number), largest),
		(format!("All {} submissions of block {}", submissions.len(), big.number), block.clone()),
		(format!("All submissions of block {}", recent.0), recent.1),
	];
	for mib in SCALED_MIB {
		sets.push((format!("Block {} data repeated to {mib} MiB", big.number), block.iter().cycle().take(mib << 20).copied().collect()));
	}
	let columns = ["Data", "Size", "Security", "Commit", "Prove", "Verify", "Proof"];
	let mut today = Table::new(format!("Today: {TODAY} queries"), &columns);
	let mut pq = Table::new(format!("Candidate: {SECURE} queries"), &[&columns[..], &["Verify vs today", "Proof vs today"]].concat());
	let bits = |q: usize| text(format!("{:.0} bits", q as f64 * BITS_PER_QUERY));
	let mut runs = Vec::new();
	for (name, data) in &sets {
		eprintln!("  FRI on {name}, {}", bytes(data.len()));
		let now = run(data, TODAY);
		let after = run(data, SECURE);
		let row = |r: &Run, q: usize| vec![text(name.clone()), Value::Bytes(data.len()), bits(q), Value::Time(r.commit), Value::Time(r.prove), Value::Time(r.verify), Value::Bytes(r.size)];
		today.rows.push(row(&now, TODAY));
		let mut next = row(&after, SECURE);
		next.push(text(ratio(after.verify.median.as_secs_f64(), now.verify.median.as_secs_f64())));
		next.push(text(ratio(after.size as f64, now.size as f64)));
		pq.rows.push(next);
		runs.push((now, after, data.len()));
	}
	let (_, largest_after, largest_size) = &runs[runs.len() - 1];
	let finding_largest = format!(
		" At {} the 128-bit proof is {} and verifies in {}.",
		bytes(*largest_size),
		bytes(largest_after.size),
		duration(largest_after.verify.median)
	);
	let (now, after, size) = runs.swap_remove(1);
	Section {
		title: "FRI data availability proofs".into(),
		intro: format!(
			"Data availability proofs on real submitted data (avail-fri, Binius FRI, rate 1/2). FRI uses only hashes, so it is already PQ: the only change is the number of queries, which sets the security level. Measured on the data of real mainnet block {}, the biggest found ({} of data), and on that same data repeated to {} MiB to show how cost grows with block size.",
			big.number,
			bytes(block.len()),
			SCALED_MIB.map(|m| m.to_string()).join(", ")
		),
		tables: vec![today, pq],
		notes: vec![
			format!("Each query gives -log2(0.75) = {BITS_PER_QUERY:.3} bits (rate 1/2, unique decoding): {TODAY} queries give about 53 bits, {SECURE} give 128 bits."),
			format!(
				"Data is packed into 16-byte field elements and padded to the next power of two, so the {} of block {} costs about the same as {}.",
				bytes(block.len()),
				big.number,
				bytes(block.len().div_ceil(16).next_power_of_two() * 16)
			),
			"Commit does not depend on the number of queries. Commit and prove use all threads, verify uses one.".into(),
			"Prove times vary from run to run (p99 up to about twice the median) and show no consistent change with the number of queries, so only verify and proof size are compared.".into(),
			"Infinity blobs are tiny (the biggest block found holds 9 blobs, 222 B in all), so FRI uses mainnet data.".into(),
		],
		findings: vec![format!(
			"**FRI**: going from {TODAY} queries (53 bits) to {SECURE} (128 bits) on the {} of block {} grows the proof from {} to {} and verify from {} to {}. Proving stays around {}: the queries are cheap next to the encoding.{finding_largest}",
			bytes(size),
			big.number,
			bytes(now.size),
			bytes(after.size),
			duration(now.verify.median),
			duration(after.verify.median),
			duration(now.prove.median)
		)],
		key: vec![[
			"FRI proof (block data)".into(),
			format!("{TODAY} queries (53 bits, already PQ): {}, verify {}", bytes(now.size), duration(now.verify.median)),
			format!("{SECURE} queries (128 bits): {}, verify {} ({})", bytes(after.size), duration(after.verify.median), ratio(after.size as f64, now.size as f64)),
			"same".into(),
		]],
	}
}
