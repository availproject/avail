use crate::consensus::Aggregate;
use crate::report::{bytes, duration, text, time, Section, Table, Value, FAST, SLOW};
use ark_ec::pairing::Pairing;
use ark_ff::PrimeField;
use ark_groth16::Groth16;
use ark_relations::lc;
use ark_relations::r1cs::{ConstraintSynthesizer, ConstraintSystemRef, SynthesisError};
use ark_serialize::CanonicalSerialize;
use ark_snark::SNARK;
use ark_std::rand::rngs::StdRng;
use ark_std::rand::SeedableRng;
use ark_std::UniformRand;
use sp1_verifier::{Groth16Verifier, GROTH16_VK_BYTES};

const FIXTURE: &[u8] = include_bytes!("../../pallets/vector/test/proof.bin");
const PROGRAM_VK: &str = "0x00e18a60339ccc23cb2f6ce86aade5cf22f5e9a352053a9cf5cf47c784fcd050";
const PUBLIC_INPUTS: usize = 5;
const PAIRS: usize = 4;
const CALLDATA_GAS_PER_BYTE: usize = 16;

fn take<'a>(input: &mut &'a [u8], n: usize) -> &'a [u8] {
	let (head, tail) = input.split_at(n);
	*input = tail;
	head
}

fn field<'a>(input: &mut &'a [u8]) -> &'a [u8] {
	let len = u64::from_le_bytes(take(input, 8).try_into().unwrap());
	take(input, len as usize)
}

fn fixture() -> (Vec<u8>, Vec<u8>) {
	let mut rest = FIXTURE;
	let input = &mut rest;
	assert_eq!(take(input, 4), [3, 0, 0, 0], "fixture is not a Groth16 proof");
	for _ in 0..5 {
		field(input);
	}
	let encoded = std::str::from_utf8(field(input)).unwrap();
	field(input);
	let vkey_hash = take(input, 32);
	let public_values = field(input).to_vec();
	let decoded: Vec<u8> = (0..encoded.len()).step_by(2).map(|i| u8::from_str_radix(&encoded[i..i + 2], 16).unwrap()).collect();
	([&vkey_hash[..4], &decoded].concat(), public_values)
}

pub fn eth_to_avail() -> Section {
	let (proof, public_values) = fixture();
	let verify = || Groth16Verifier::verify(&proof, &public_values, PROGRAM_VK, &GROTH16_VK_BYTES);
	verify().expect("Groth16 fixture does not verify");
	let groth = time(&SLOW, |_| verify());
	let mut today = Table::new("Today (not PQ)", &["Proof", "Verify", "Proof size", "Public values"]);
	today.rows.push(vec![text("SP1 Groth16 on BN254 (real fixture)"), Value::Time(groth), Value::Bytes(proof.len()), Value::Bytes(public_values.len())]);
	let mut pq = Table::new("PQ candidate", &["Proof", "Verify", "Proof size", "Public values"]);
	pq.rows.push(vec![text("SP1 compressed STARK"), text("not measured"), text("not measured"), Value::Bytes(public_values.len())]);
	Section {
		title: "Bridge Ethereum to Avail".into(),
		intro: "The vector pallet verifies an SP1 proof of Ethereum light client updates. Today the proof is wrapped in Groth16 on BN254, which a quantum computer breaks. The PQ path is to verify SP1's STARK directly in the pallet.".into(),
		tables: vec![today, pq],
		notes: vec![
			"Groth16 is measured on the real fixture `pallets/vector/test/proof.bin` with the same call as the pallet, natively on one thread (the runtime runs it in Wasm, slower). `sp1-verifier` does its BN254 math with `substrate-bn-succinct` in plain Rust, which explains most of the time: arkworks verifies a BN254 Groth16 proof in about 1 ms (see the Avail to Ethereum section).".into(),
			"No SP1 STARK fixture: SP1's CPU prover could not build one on this machine, so there is nothing real to verify.".into(),
		],
		findings: vec![],
		key: vec![[
			"Bridge ETH to Avail".into(),
			format!("SP1 Groth16 BN254: {}, verify {}", bytes(proof.len()), duration(groth.median)),
			"SP1 STARK: not measured".into(),
			"-".into(),
		]],
	}
}

#[derive(Clone)]
struct Products<F> {
	a: F,
	b: [F; PUBLIC_INPUTS],
}

impl<F: PrimeField> ConstraintSynthesizer<F> for Products<F> {
	fn generate_constraints(self, cs: ConstraintSystemRef<F>) -> Result<(), SynthesisError> {
		let a = cs.new_witness_variable(|| Ok(self.a))?;
		for b in self.b {
			let b_var = cs.new_witness_variable(|| Ok(b))?;
			let c = cs.new_input_variable(|| Ok(self.a * b))?;
			cs.enforce_constraint(lc!() + a, lc!() + b_var, lc!() + c)?;
		}
		Ok(())
	}
}

fn groth16<E: Pairing>() -> (crate::report::Timing, usize) {
	let rng = &mut StdRng::seed_from_u64(0);
	let circuit = Products { a: E::ScalarField::rand(rng), b: std::array::from_fn(|_| E::ScalarField::rand(rng)) };
	let inputs: Vec<E::ScalarField> = circuit.b.iter().map(|b| circuit.a * b).collect();
	let (pk, vk) = Groth16::<E>::circuit_specific_setup(circuit.clone(), rng).expect("Groth16 setup");
	let proof = Groth16::<E>::prove(&pk, circuit, rng).expect("Groth16 prove");
	let pvk = Groth16::<E>::process_vk(&vk).expect("Groth16 vk");
	let verify = || Groth16::<E>::verify_with_processed_vk(&pvk, &inputs, &proof).expect("Groth16 verify");
	assert!(verify(), "Groth16 rejected its own proof");
	(time(&FAST, |_| verify()), proof.compressed_size())
}

fn g1_msm_discount(k: usize) -> usize {
	[1000, 949, 848, 797, 764, 750, 738, 728][k.clamp(1, 8) - 1]
}

pub fn avail_to_eth(aggregates: &[Aggregate]) -> Section {
	let (bn, bn_size) = groth16::<ark_bn254::Bn254>();
	let (bls, bls_size) = groth16::<ark_bls12_381::Bls12_381>();
	let (bn_calldata, bls_calldata) = (64 + 128 + 64, 128 + 256 + 128);
	let inputs = PUBLIC_INPUTS * 32;
	let bn_gas = 34_000 * PAIRS + 45_000 + PUBLIC_INPUTS * (6_000 + 150) + (bn_calldata + inputs) * CALLDATA_GAS_PER_BYTE;
	let bls_gas = 32_600 * PAIRS
		+ 37_700 + PUBLIC_INPUTS * 12_000 * g1_msm_discount(PUBLIC_INPUTS) / 1000
		+ 375 + (bls_calldata + inputs) * CALLDATA_GAS_PER_BYTE;
	let columns = ["Proof", "Classical security", "Verify (native)", "Proof size", "EVM calldata", "EVM gas"];
	let mut today = Table::new("Today and stopgap (not PQ)", &columns);
	today.rows.push(vec![text("Groth16 BN254 (today)"), text("about 78 bits"), Value::Time(bn), Value::Bytes(bn_size), Value::Bytes(bn_calldata), Value::Gas(bn_gas)]);
	today.rows.push(vec![text("Groth16 BLS12-381 (stopgap)"), text("about 117 bits"), Value::Time(bls), Value::Bytes(bls_size), Value::Bytes(bls_calldata), Value::Gas(bls_gas)]);
	let mut pq = Table::new("PQ candidates", &columns);
	for a in aggregates.iter().filter(|a| a.authorities > 10) {
		pq.rows.push(vec![
			text(format!("leanVM GRANDPA proof, {} authorities", a.authorities)),
			text("128 bits (hash based)"),
			Value::Time(a.verify),
			Value::Bytes(a.proof),
			Value::Bytes(a.proof),
			text(format!("{} for calldata alone, no EVM verifier yet", crate::report::grouped(a.proof * CALLDATA_GAS_PER_BYTE))),
		]);
	}
	pq.rows.push(vec![text("SP1 proof of SLH-DSA signatures"), text("128 bits"), text("not measured"), text("not measured"), text("not measured"), text("not measured")]);
	let max = aggregates.last().unwrap();
	Section {
		title: "Bridge Avail to Ethereum".into(),
		intro: format!(
			"The Ethereum contract verifies a proof of Avail finality. Today it is Groth16 on BN254; the stopgap moves it to BLS12-381 with the EIP-2537 precompiles. Both are broken by a quantum computer. Same toy circuit on both curves, with {PUBLIC_INPUTS} public inputs like the SP1 Groth16 proof."
		),
		tables: vec![today, pq],
		notes: vec![
			"Gas is computed, not measured: EIP-1108 for BN254 (pairing `34000 k + 45000`, ECMUL 6000, ECADD 150), EIP-2537 for BLS12-381 (pairing `32600 k + 37700`, G1MSM with discount, G1ADD 375), calldata at 16 gas per non-zero byte. The 21,000 base cost and contract overhead are left out.".into(),
			"Classical security is from published estimates, not measured. BN254 was designed for about 128 bits; number field sieve attacks brought it to about 100, and recent Ethereum Foundation estimates put it nearer 78. BLS12-381 keeps about 117 bits.".into(),
			"The leanVM rows are the GRANDPA justification proofs measured above. Ethereum has no leanVM verifier today: the gas is only what the proof bytes cost as calldata, verification would come on top.".into(),
		],
		findings: vec![format!(
			"**Bridge Avail to Ethereum**: the PQ proof of a {}-validator justification is {}, which costs {} gas as calldata alone, before any verifier exists on Ethereum. Groth16 BN254 costs {} gas in all.",
			max.authorities,
			bytes(max.proof),
			crate::report::grouped(max.proof * CALLDATA_GAS_PER_BYTE),
			crate::report::grouped(bn_gas)
		)],
		key: vec![[
			"Bridge Avail to ETH".into(),
			format!("Groth16 BN254: {}, {} gas", bytes(bn_size), crate::report::grouped(bn_gas)),
			format!("leanVM proof ({}): {}, no EVM verifier yet", max.authorities, bytes(max.proof)),
			"-".into(),
		]],
	}
}
