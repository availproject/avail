use crate::report::{time, Budget, Timing, FAST};
use pqcrypto_falcon::{falcon1024, falcon512};
use pqcrypto_mldsa::mldsa44;
use pqcrypto_traits::sign::{DetachedSignature, PublicKey};
use rand::RngCore;
use sp_core::{ecdsa, ed25519, sr25519, Pair};
use std::time::Instant;

pub trait Scheme {
	fn public_key(&self) -> Vec<u8>;
	fn sign(&self, msg: &[u8]) -> Vec<u8>;
	fn verify(&self, msg: &[u8], sig: &[u8]) -> bool;
}

pub struct Key {
	pub name: &'static str,
	pub pq: bool,
	pub log_lifetime: Option<u32>,
	pub keygen: Timing,
	pub keygen_note: &'static str,
	pub scheme: Box<dyn Scheme>,
}

pub struct Stats {
	pub sign: Timing,
	pub verify: Timing,
	pub public_key: usize,
	pub signature: usize,
}

impl Key {
	pub fn stats(&self, messages: &[Vec<u8>]) -> Stats {
		let signed: Vec<(&Vec<u8>, Vec<u8>)> = messages.iter().map(|m| (m, self.scheme.sign(m))).collect();
		for (m, sig) in &signed {
			assert!(self.scheme.verify(m, sig), "{} rejected its own signature", self.name);
		}
		let pick = |i: usize| &signed[i % signed.len()];
		Stats {
			sign: time(&FAST, |i| self.scheme.sign(pick(i).0)),
			verify: time(&FAST, |i| {
				let (m, sig) = pick(i);
				self.scheme.verify(m, sig)
			}),
			public_key: self.scheme.public_key().len(),
			signature: signed[0].1.len(),
		}
	}

	pub fn stateful(&self) -> bool {
		self.log_lifetime.is_some()
	}
}

fn digest(msg: &[u8]) -> [u8; 32] {
	msg.try_into().unwrap_or_else(|_| keccak256::hash(msg))
}

fn seed() -> [u8; 32] {
	let mut s = [0u8; 32];
	rand::rng().fill_bytes(&mut s);
	s
}

macro_rules! substrate_scheme {
	($name:ident, $module:ident) => {
		struct $name($module::Pair);
		impl Scheme for $name {
			fn public_key(&self) -> Vec<u8> {
				self.0.public().0.to_vec()
			}
			fn sign(&self, msg: &[u8]) -> Vec<u8> {
				self.0.sign(msg).0.to_vec()
			}
			fn verify(&self, msg: &[u8], sig: &[u8]) -> bool {
				let sig = $module::Signature::from_raw(sig.try_into().expect("signature length"));
				$module::Pair::verify(&sig, msg, &self.0.public())
			}
		}
	};
}

macro_rules! pqclean_scheme {
	($name:ident, $module:ident) => {
		struct $name($module::PublicKey, $module::SecretKey);
		impl Scheme for $name {
			fn public_key(&self) -> Vec<u8> {
				self.0.as_bytes().to_vec()
			}
			fn sign(&self, msg: &[u8]) -> Vec<u8> {
				$module::detached_sign(msg, &self.1).as_bytes().to_vec()
			}
			fn verify(&self, msg: &[u8], sig: &[u8]) -> bool {
				let sig = $module::DetachedSignature::from_bytes(sig).expect("signature encoding");
				$module::verify_detached_signature(&sig, msg, &self.0).is_ok()
			}
		}
	};
}

macro_rules! slh_scheme {
	($name:ident, $params:ty) => {
		struct $name(slh_dsa::SigningKey<$params>);
		impl Scheme for $name {
			fn public_key(&self) -> Vec<u8> {
				let vk: &slh_dsa::VerifyingKey<$params> = self.0.as_ref();
				vk.to_vec()
			}
			fn sign(&self, msg: &[u8]) -> Vec<u8> {
				use slh_dsa::signature::Signer;
				self.0.sign(msg).to_vec()
			}
			fn verify(&self, msg: &[u8], sig: &[u8]) -> bool {
				use slh_dsa::signature::Verifier;
				let vk: &slh_dsa::VerifyingKey<$params> = self.0.as_ref();
				let sig = slh_dsa::Signature::<$params>::try_from(sig).expect("signature encoding");
				vk.verify(msg, &sig).is_ok()
			}
		}
	};
}

substrate_scheme!(Sr25519, sr25519);
substrate_scheme!(Ed25519, ed25519);
substrate_scheme!(Ecdsa, ecdsa);
pqclean_scheme!(Falcon512, falcon512);
pqclean_scheme!(Falcon1024, falcon1024);
pqclean_scheme!(MlDsa44, mldsa44);
slh_scheme!(SlhSha2s, slh_dsa::Sha2_128s);
slh_scheme!(SlhSha2f, slh_dsa::Sha2_128f);
slh_scheme!(SlhShakes, slh_dsa::Shake128s);

struct LeanSphincs([u8; 32], lean_sphincs::LeanSphincsPublicKey);

impl Scheme for LeanSphincs {
	fn public_key(&self) -> Vec<u8> {
		self.1.to_bytes().to_vec()
	}
	fn sign(&self, msg: &[u8]) -> Vec<u8> {
		lean_sphincs::sign(&self.0, &digest(msg)).to_bytes().to_vec()
	}
	fn verify(&self, msg: &[u8], sig: &[u8]) -> bool {
		let sig = lean_sphincs::LeanSphincsSignature::from_bytes(sig.try_into().expect("signature length"));
		lean_sphincs::verify(&self.1, &digest(msg), &sig)
	}
}

pub const LEAN_XMSS_LEAVES: u32 = 10;

struct LeanXmss(avail_lean_xmss::SigningKey);

impl Scheme for LeanXmss {
	fn public_key(&self) -> Vec<u8> {
		self.0.public_key().to_bytes().to_vec()
	}
	fn sign(&self, msg: &[u8]) -> Vec<u8> {
		self.0.sign(&digest(msg), 0).expect("leanXMSS sign").to_bytes().to_vec()
	}
	fn verify(&self, msg: &[u8], sig: &[u8]) -> bool {
		let sig = avail_lean_xmss::Signature::from_bytes(sig).expect("signature length");
		self.0.public_key().verify(&digest(msg), &sig)
	}
}

pub const LEAN_SIG_EPOCH: u32 = 600;

macro_rules! lean_sig {
	($module:ident, $lib:ident, $rng:expr) => {
		mod $module {
			use super::*;
			use $lib::serialization::Serializable;
			use $lib::signature::generalized_xmss::instantiations_poseidon::lifetime_2_to_the_18::target_sum::SIGTargetSumLifetime18W4Off10 as LeanSig;
			use $lib::signature::{SignatureScheme, SignatureSchemeSecretKey};

			pub struct Key(<LeanSig as SignatureScheme>::PublicKey, <LeanSig as SignatureScheme>::SecretKey);

			pub fn keygen(log_lifetime: u32) -> Key {
				let (pk, mut sk) = LeanSig::key_gen(&mut $rng, 0, 1 << log_lifetime);
				sk.advance_preparation();
				Key(pk, sk)
			}

			impl Scheme for Key {
				fn public_key(&self) -> Vec<u8> {
					self.0.to_bytes()
				}
				fn sign(&self, msg: &[u8]) -> Vec<u8> {
					LeanSig::sign(&self.1, LEAN_SIG_EPOCH, &digest(msg)).expect("leanSig sign").to_bytes()
				}
				fn verify(&self, msg: &[u8], sig: &[u8]) -> bool {
					let sig = <LeanSig as SignatureScheme>::Signature::from_bytes(sig).expect("signature encoding");
					LeanSig::verify(&self.0, LEAN_SIG_EPOCH, &digest(msg), &sig)
				}
			}
		}
	};
}

lean_sig!(poseidon2, leansig_poseidon2, rand::rng());
lean_sig!(poseidon1, leansig, rand10::rng());

fn build(budget: &Budget, mut f: impl FnMut() -> Box<dyn Scheme>) -> (Timing, Box<dyn Scheme>) {
	let mut last = None;
	let keygen = time(budget, |_| last = Some(f()));
	(keygen, last.unwrap())
}

fn once(f: impl FnOnce() -> Box<dyn Scheme>) -> (Timing, Box<dyn Scheme>) {
	let start = Instant::now();
	let scheme = f();
	(Timing::once(start.elapsed()), scheme)
}

pub fn all(lean_lifetime: u32) -> Vec<Key> {
	let few = Budget { max: 50, min: 5, seconds: 5.0 };
	let entries: Vec<(&str, bool, Option<u32>, &str, (Timing, Box<dyn Scheme>))> = vec![
		("sr25519", false, None, "", build(&FAST, || Box::new(Sr25519(sr25519::Pair::generate().0)))),
		("ed25519", false, None, "", build(&FAST, || Box::new(Ed25519(ed25519::Pair::generate().0)))),
		("ECDSA secp256k1", false, None, "", build(&FAST, || Box::new(Ecdsa(ecdsa::Pair::generate().0)))),
		("Falcon-512", true, None, "", build(&few, || {
			let (pk, sk) = falcon512::keypair();
			Box::new(Falcon512(pk, sk))
		})),
		("Falcon-1024", true, None, "", build(&few, || {
			let (pk, sk) = falcon1024::keypair();
			Box::new(Falcon1024(pk, sk))
		})),
		("ML-DSA-44", true, None, "", build(&FAST, || {
			let (pk, sk) = mldsa44::keypair();
			Box::new(MlDsa44(pk, sk))
		})),
		("SLH-DSA-SHA2-128s", true, None, "", build(&few, || {
			Box::new(SlhSha2s(slh_dsa::SigningKey::slh_keygen_internal(&seed()[..16], &seed()[..16], &seed()[..16])))
		})),
		("SLH-DSA-SHA2-128f", true, None, "", build(&few, || {
			Box::new(SlhSha2f(slh_dsa::SigningKey::slh_keygen_internal(&seed()[..16], &seed()[..16], &seed()[..16])))
		})),
		("SLH-DSA-SHAKE-128s", true, None, "", build(&few, || {
			Box::new(SlhShakes(slh_dsa::SigningKey::slh_keygen_internal(&seed()[..16], &seed()[..16], &seed()[..16])))
		})),
		("leanSPHINCS", true, None, "", build(&few, || {
			let sk = seed();
			Box::new(LeanSphincs(sk, lean_sphincs::key_gen(&sk)))
		})),
		("leanXMSS (Keccak)", true, Some(32), "pruned key, 2^10 of 2^32 leaves", build(&few, || {
			Box::new(LeanXmss(avail_lean_xmss::SigningKey::pruned(&seed(), 0..=(1 << LEAN_XMSS_LEAVES) - 1).expect("leanXMSS key")))
		})),
	];
	let mut keys: Vec<Key> = entries
		.into_iter()
		.map(|(name, pq, log_lifetime, keygen_note, (keygen, scheme))| Key { name, pq, log_lifetime, keygen, keygen_note, scheme })
		.collect();
	for (name, f) in [
		("leanSig (Poseidon2)", (|l| Box::new(poseidon2::keygen(l)) as Box<dyn Scheme>) as fn(u32) -> Box<dyn Scheme>),
		("leanSig (Poseidon1)", |l| Box::new(poseidon1::keygen(l)) as Box<dyn Scheme>),
	] {
		eprintln!("  {name} key generation for 2^{lean_lifetime} epochs");
		let (keygen, scheme) = once(|| f(lean_lifetime));
		keys.push(Key { name, pq: true, log_lifetime: Some(lean_lifetime), keygen, keygen_note: "all threads, measured once", scheme });
	}
	keys
}
