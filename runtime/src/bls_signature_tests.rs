use crate::{
	extensions::check_batch_transactions::CheckBatchTransactions, AccountId, Balances, Executive,
	Header, Runtime, RuntimeCall, SignedExtra, SignedPayload, System, UncheckedExtrinsic,
};
use avail_core::currency::AVAIL;
use codec::{Decode, Encode};
use sp_core::{bls381, sr25519, Pair};
use sp_runtime::{
	generic::Era, traits::IdentifyAccount, transaction_validity::InvalidTransaction, BuildStorage,
	MultiSignature, MultiSigner,
};

const INITIAL_BALANCE: u128 = 1_000 * AVAIL;
const TRANSFER: u128 = 10 * AVAIL;

fn account(pair: &bls381::Pair) -> AccountId {
	MultiSigner::from(pair.public()).into_account()
}

fn externalities() -> sp_io::TestExternalities {
	let bls = bls381::Pair::from_seed(&[42; 32]);
	let sr = sr25519::Pair::from_seed(&[43; 32]);
	let mut storage = frame_system::GenesisConfig::<Runtime>::default()
		.build_storage()
		.unwrap();
	pallet_babe::GenesisConfig::<Runtime> {
		epoch_config: crate::constants::babe::GENESIS_EPOCH_CONFIG,
		..Default::default()
	}
	.assimilate_storage(&mut storage)
	.unwrap();
	pallet_balances::GenesisConfig::<Runtime> {
		balances: vec![
			(account(&bls), INITIAL_BALANCE),
			(
				MultiSigner::from(sr.public()).into_account(),
				INITIAL_BALANCE,
			),
		],
		..Default::default()
	}
	.assimilate_storage(&mut storage)
	.unwrap();
	storage.into()
}

fn transfer_payload() -> SignedPayload {
	let call = RuntimeCall::Balances(pallet_balances::Call::transfer_keep_alive {
		dest: AccountId::from([99; 32]).into(),
		value: TRANSFER,
	});
	let extra: SignedExtra = (
		frame_system::AuthorizeCall::<Runtime>::new(),
		frame_system::CheckNonZeroSender::<Runtime>::new(),
		frame_system::CheckSpecVersion::<Runtime>::new(),
		frame_system::CheckTxVersion::<Runtime>::new(),
		frame_system::CheckGenesis::<Runtime>::new(),
		frame_system::CheckEra::<Runtime>::from(Era::Immortal),
		frame_system::CheckNonce::<Runtime>::from(0),
		frame_system::CheckWeight::<Runtime>::new(),
		pallet_transaction_payment::ChargeTransactionPayment::<Runtime>::from(0),
		CheckBatchTransactions::<Runtime>::new(),
	);
	SignedPayload::new(call, extra).unwrap()
}

fn signed_transfer(pair: &bls381::Pair) -> UncheckedExtrinsic {
	let payload = transfer_payload();
	let signature = payload.using_encoded(|bytes| MultiSignature::Bls381 {
		signature: pair.sign(bytes),
		public: pair.public(),
	});
	let (call, extra, _) = payload.deconstruct();
	UncheckedExtrinsic::new_signed(call, account(pair).into(), signature, extra)
}

fn initialize_block() {
	Executive::initialize_block(&Header::new(
		1,
		Default::default(),
		Default::default(),
		Default::default(),
		Default::default(),
		Default::default(),
	));
}

#[test]
fn bls_signed_transfer_executes_and_charges_fees() {
	externalities().execute_with(|| {
		initialize_block();
		let pair = bls381::Pair::from_seed(&[42; 32]);
		// Exercise the same SCALE representation submitted through RPC.
		let encoded = signed_transfer(&pair).encode();
		let tx = UncheckedExtrinsic::decode(&mut &encoded[..]).unwrap();
		assert_eq!(Executive::apply_extrinsic(tx), Ok(Ok(())));
		assert_eq!(Balances::free_balance(AccountId::from([99; 32])), TRANSFER);
		assert_eq!(System::account_nonce(account(&pair)), 1);
		assert!(Balances::free_balance(account(&pair)) < INITIAL_BALANCE - TRANSFER);
	});
}

#[test]
fn bls_invalid_proofs_do_not_change_balances_or_nonce() {
	for case in 0..3 {
		externalities().execute_with(|| {
			initialize_block();
			let pair = bls381::Pair::from_seed(&[42; 32]);
			let other = bls381::Pair::from_seed(&[44; 32]);
			let payload = transfer_payload();
			let signature = payload.using_encoded(|bytes| MultiSignature::Bls381 {
				signature: if case == 0 {
					pair.sign(b"wrong payload")
				} else {
					pair.sign(bytes)
				},
				public: if case == 1 {
					other.public()
				} else {
					pair.public()
				},
			});
			let sender = if case == 2 {
				account(&other)
			} else {
				account(&pair)
			};
			let (call, extra, _) = payload.deconstruct();
			let tx = UncheckedExtrinsic::new_signed(call, sender.into(), signature, extra);
			assert_eq!(
				Executive::apply_extrinsic(tx),
				Err(InvalidTransaction::BadProof.into())
			);
			assert_eq!(Balances::free_balance(account(&pair)), INITIAL_BALANCE);
			assert_eq!(Balances::free_balance(AccountId::from([99; 32])), 0);
			assert_eq!(System::account_nonce(account(&pair)), 0);
		});
	}
}

#[test]
fn bls_integration_preserves_sr25519_transfers() {
	externalities().execute_with(|| {
		initialize_block();
		let pair = sr25519::Pair::from_seed(&[43; 32]);
		let sender = MultiSigner::from(pair.public()).into_account();
		let payload = transfer_payload();
		let signature = payload.using_encoded(|bytes| MultiSignature::from(pair.sign(bytes)));
		let (call, extra, _) = payload.deconstruct();
		let tx = UncheckedExtrinsic::new_signed(call, sender.clone().into(), signature, extra);
		assert_eq!(Executive::apply_extrinsic(tx), Ok(Ok(())));
		assert_eq!(Balances::free_balance(AccountId::from([99; 32])), TRANSFER);
		assert_eq!(System::account_nonce(sender), 1);
	});
}
