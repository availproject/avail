use frame_support::{assert_noop, assert_ok};
use frame_system::RawOrigin;
use sp_core::H256;

use crate::{
	mock::{new_test_ext, DataAvailability, RuntimeEvent, RuntimeOrigin, System, Test},
	AppKeyFor, AppKeyInfoFor, Event,
};

type Error = crate::Error<Test>;

const ALICE: u64 = 1;

mod create_application_key {
	use super::*;

	#[test]
	fn create_application_key() {
		new_test_ext().execute_with(|| {
			let alice: RuntimeOrigin = RawOrigin::Signed(ALICE).into();
			let new_id = DataAvailability::peek_next_application_id();
			let new_key = AppKeyFor::<Test>::try_from(b"New App".to_vec()).unwrap();

			assert_eq!(DataAvailability::application_key(&new_key), None);
			assert_ok!(DataAvailability::create_application_key(
				alice,
				new_key.clone()
			));
			assert_eq!(
				DataAvailability::application_key(&new_key),
				Some(AppKeyInfoFor::<Test> {
					id: new_id,
					owner: ALICE
				})
			);

			let event = RuntimeEvent::DataAvailability(Event::ApplicationKeyCreated {
				key: new_key,
				owner: ALICE,
				id: new_id,
			});
			System::assert_last_event(event);
		})
	}

	#[test]
	fn app_key_cannot_be_empty() {
		new_test_ext().execute_with(|| {
			let alice: RuntimeOrigin = RawOrigin::Signed(ALICE).into();
			let new_key = AppKeyFor::<Test>::try_from(vec![]).unwrap();

			let err = DataAvailability::create_application_key(alice, new_key);
			assert_noop!(err, Error::AppKeyCannotBeEmpty);
		})
	}

	#[test]
	fn app_key_already_exists() {
		new_test_ext().execute_with(|| {
			let alice: RuntimeOrigin = RawOrigin::Signed(ALICE).into();
			let new_key = AppKeyFor::<Test>::try_from(b"New App".to_vec()).unwrap();

			assert_ok!(DataAvailability::create_application_key(
				alice.clone(),
				new_key.clone()
			));

			let err = DataAvailability::create_application_key(alice, new_key);
			assert_noop!(err, Error::AppKeyAlreadyExists);
		})
	}
}

mod set_application_key {
	use super::*;

	#[test]
	fn set_application_key() {
		new_test_ext().execute_with(|| {
			let root: RuntimeOrigin = RawOrigin::Root.into();

			let old_key = AppKeyFor::<Test>::try_from(b"Avail".to_vec()).unwrap();
			let new_key = AppKeyFor::<Test>::try_from(b"Avail Let's goo".to_vec()).unwrap();

			let old_info = DataAvailability::application_key(&old_key);

			assert_ok!(DataAvailability::set_application_key(
				root,
				old_key.clone(),
				new_key.clone(),
			));

			assert_eq!(DataAvailability::application_key(&new_key), old_info);

			let event =
				RuntimeEvent::DataAvailability(Event::ApplicationKeySet { old_key, new_key });
			System::assert_last_event(event);
		})
	}

	#[test]
	fn app_key_cannot_be_empty() {
		new_test_ext().execute_with(|| {
			let root: RuntimeOrigin = RawOrigin::Root.into();

			let old_key = AppKeyFor::<Test>::try_from(b"".to_vec()).unwrap();
			let new_key = AppKeyFor::<Test>::try_from(b"Avail Let's goo".to_vec()).unwrap();

			let err = DataAvailability::set_application_key(root.clone(), old_key, new_key);
			assert_noop!(err, Error::AppKeyCannotBeEmpty);

			let old_key = AppKeyFor::<Test>::try_from(b"Avail Let's goo".to_vec()).unwrap();
			let new_key = AppKeyFor::<Test>::try_from(b"".to_vec()).unwrap();

			let err = DataAvailability::set_application_key(root, old_key, new_key);
			assert_noop!(err, Error::AppKeyCannotBeEmpty);
		})
	}

	#[test]
	fn app_key_already_exists() {
		new_test_ext().execute_with(|| {
			let root: RuntimeOrigin = RawOrigin::Root.into();

			let old_key = AppKeyFor::<Test>::try_from(b"Avail".to_vec()).unwrap();
			let new_key = AppKeyFor::<Test>::try_from(b"Reserved-1".to_vec()).unwrap();

			let err = DataAvailability::set_application_key(root, old_key, new_key);
			assert_noop!(err, Error::AppKeyAlreadyExists);
		})
	}

	#[test]
	fn unknown_app_key() {
		new_test_ext().execute_with(|| {
			let root: RuntimeOrigin = RawOrigin::Root.into();

			let old_key = AppKeyFor::<Test>::try_from(b"NotExisting".to_vec()).unwrap();
			let new_key = AppKeyFor::<Test>::try_from(b"Hello".to_vec()).unwrap();

			let err = DataAvailability::set_application_key(root, old_key, new_key);
			assert_noop!(err, Error::UnknownAppKey);
		})
	}
}

mod submit_blob_metadata {
	use crate::BlobRuntimeParams;
	use avail_core::AppId;

	use super::*;

	#[test]
	fn weight_scales_with_blob_size_but_not_aggregate_capacity() {
		new_test_ext().execute_with(|| {
			let small = crate::weight_helper::submit_blob_metadata::<Test>(1024);
			let large = crate::weight_helper::submit_blob_metadata::<Test>(32 * 1024 * 1024);

			BlobRuntimeParams::<Test>::mutate(|params| params.max_block_size = 1);
			let after_capacity_change =
				crate::weight_helper::submit_blob_metadata::<Test>(32 * 1024 * 1024);

			assert!(large.ref_time() > small.ref_time());
			assert_eq!(large, after_capacity_change);
		});
	}

	#[test]
	fn submit_blob_metadata() {
		new_test_ext().execute_with(|| {
			let alice: RuntimeOrigin = RawOrigin::Signed(ALICE).into();
			let blob_hash = H256::random();
			let size: u64 = 1;
			let commitment = vec![1u8; avail_base::FRI_COMMITMENT_SIZE];

			assert_ok!(DataAvailability::submit_blob_metadata(
				alice,
				AppId(1),
				blob_hash,
				size,
				commitment,
				[0u8; 32],
				[0u8; 16],
			));
			assert_eq!(
				crate::PrepaidBlobSummaryEncodedBytes::<Test>::get(),
				crate::weight_helper::projected_summary_size(size)
			);

			let event = RuntimeEvent::DataAvailability(Event::SubmitBlobMetadataRequest {
				who: ALICE,
				blob_hash,
			});
			System::assert_last_event(event);
		})
	}

	#[test]
	fn rejects_metadata_after_per_block_blob_limit() {
		new_test_ext().execute_with(|| {
			crate::PrepaidBlobSummaryEntryCount::<Test>::put(crate::types::MAX_BLOB_TX_SUMMARIES);

			assert_noop!(
				DataAvailability::submit_blob_metadata(
					RawOrigin::Signed(ALICE).into(),
					AppId(1),
					H256::repeat_byte(1),
					1,
					vec![1; avail_base::FRI_COMMITMENT_SIZE],
					[0; 32],
					[0; 16],
				),
				Error::TooManyBlobTransactions
			);
		});
	}

	#[test]
	fn commitment_cannot_be_empty() {
		new_test_ext().execute_with(|| {
			let alice: RuntimeOrigin = RawOrigin::Signed(ALICE).into();
			let blob_hash = H256::random();
			let size: u64 = 1;
			let commitment = Vec::<u8>::new();

			let err = DataAvailability::submit_blob_metadata(
				alice,
				AppId(1),
				blob_hash,
				size,
				commitment,
				[0u8; 32],
				[0u8; 16],
			);
			assert_noop!(err, Error::CommitmentCannotBeEmpty);
		})
	}

	#[test]
	fn data_cannot_be_empty_1() {
		new_test_ext().execute_with(|| {
			let alice: RuntimeOrigin = RawOrigin::Signed(ALICE).into();
			let blob_hash = H256::random();
			let size: u64 = 0;
			let commitment = vec![1u8; avail_base::FRI_COMMITMENT_SIZE];

			let err = DataAvailability::submit_blob_metadata(
				alice,
				AppId(1),
				blob_hash,
				size,
				commitment,
				[0u8; 32],
				[0u8; 16],
			);
			assert_noop!(err, Error::DataCannotBeEmpty);
		})
	}

	#[test]
	fn data_cannot_be_empty_2() {
		new_test_ext().execute_with(|| {
			let alice: RuntimeOrigin = RawOrigin::Signed(ALICE).into();
			let blob_hash = H256::zero();
			let size: u64 = 1;
			let commitment = vec![1u8; avail_base::FRI_COMMITMENT_SIZE];

			let err = DataAvailability::submit_blob_metadata(
				alice,
				AppId(1),
				blob_hash,
				size,
				commitment,
				[0u8; 32],
				[0u8; 16],
			);
			assert_noop!(err, Error::DataCannotBeEmpty);
		})
	}
}

mod submit_blob_txs_summary {
	use super::*;
	use crate::weights::WeightInfo;
	use frame_support::traits::Get;
	use frame_support::weights::RuntimeDbWeight;

	fn summary_with_peer_ids(peer_ids: &[&[u8]], success: bool) -> crate::BlobTxSummaryRuntime {
		crate::BlobTxSummaryRuntime {
			hash: H256::repeat_byte(1),
			tx_index: 0,
			success,
			reason: None,
			ownership: peer_ids
				.iter()
				.map(|peer_id| {
					(
						sp_runtime::AccountId32::new([1; 32]),
						sp_core::sr25519::Public::from_raw([2; 32]).into(),
						peer_id.to_vec().try_into().unwrap(),
						vec![0; 64].try_into().unwrap(),
					)
				})
				.collect::<Vec<_>>()
				.try_into()
				.unwrap(),
			eval_proof: None,
		}
	}

	#[test]
	fn accepts_valid_utf8_peer_ids() {
		new_test_ext().execute_with(|| {
			let summary =
				summary_with_peer_ids(&[b"12D3KooWValidPeer", b"12D3KooWOtherPeer"], true);
			assert_ok!(DataAvailability::submit_blob_txs_summary(
				RawOrigin::None.into(),
				64,
				1,
				vec![summary].try_into().unwrap(),
			));
		});
	}

	#[test_case::test_case(true; "successful summary")]
	#[test_case::test_case(false; "failed summary")]
	fn rejects_non_utf8_peer_ids_without_clearing_prepaid_accounting(success: bool) {
		use codec::{Decode, Encode};

		new_test_ext().execute_with(|| {
			crate::PrepaidBlobSummaryEntryCount::<Test>::put(2);
			crate::PrepaidBlobSummaryEncodedBytes::<Test>::put(1024);
			let valid = summary_with_peer_ids(&[b"12D3KooWValidPeer"], true);
			let mut malformed =
				summary_with_peer_ids(&[b"12D3KooWValidPeer", &[0xff, 0xfe]], success);
			malformed.hash = H256::repeat_byte(2);
			malformed.tx_index = 1;
			// The bounded runtime type accepts these bytes through SCALE decoding.
			let malformed =
				crate::BlobTxSummaryRuntime::decode(&mut &malformed.encode()[..]).unwrap();

			assert_noop!(
				DataAvailability::submit_blob_txs_summary(
					RawOrigin::None.into(),
					128,
					2,
					vec![valid, malformed].try_into().unwrap(),
				),
				Error::InvalidPeerIdEncoding
			);
		});
	}

	#[test]
	fn weight_accounts_for_encoded_summary_size() {
		let small = <() as WeightInfo>::submit_blob_txs_summary(1, 1024);
		let large = <() as WeightInfo>::submit_blob_txs_summary(1, 96 * 1024 * 1024);

		assert!(large.ref_time() > small.ref_time());
		assert_eq!(large.proof_size(), small.proof_size());
	}

	#[test]
	fn summary_conversion_marks_oversized_proof_failed() {
		let result = crate::BlobTxSummaryRuntime::convert_into(vec![(
			H256::zero(),
			0,
			true,
			None,
			Vec::new(),
			Some(vec![0u8; crate::types::MAX_EVAL_PROOF_SIZE as usize + 1]),
		)])
		.unwrap();
		assert_eq!(result.len(), 1);
		assert!(!result[0].success);
		assert!(result[0].eval_proof.is_none());
	}

	#[test_case::test_case(129, 1; "oversized peer ID")]
	#[test_case::test_case(16, 101; "too many owners")]
	fn summary_conversion_preserves_other_entries_when_ownership_is_malformed(
		peer_id_len: usize,
		owner_count: usize,
	) {
		let owner = (
			sp_runtime::AccountId32::new([1; 32]),
			sp_core::sr25519::Public::from_raw([2; 32]).into(),
			"p".repeat(peer_id_len),
			vec![0; 64],
		);
		let result = crate::BlobTxSummaryRuntime::convert_into(vec![
			(H256::repeat_byte(1), 0, true, None, Vec::new(), None),
			(
				H256::repeat_byte(2),
				1,
				false,
				Some("Blob not stored".into()),
				Vec::new(),
				None,
			),
			(
				H256::repeat_byte(3),
				2,
				true,
				None,
				vec![owner; owner_count],
				None,
			),
		])
		.unwrap();

		assert_eq!(result.len(), 3);
		assert!(result[0].success);
		assert!(!result[1].success);
		assert_eq!(
			result[1].reason.as_ref().map(|reason| reason.as_slice()),
			Some(b"Blob not stored".as_slice())
		);
		assert_eq!(result[2].hash, H256::repeat_byte(3));
		assert_eq!(result[2].tx_index, 2);
		assert!(!result[2].success);
		assert!(result[2].reason.is_some());
		assert!(result[2].ownership.is_empty());
		assert!(result[2].eval_proof.is_none());
	}

	#[test]
	fn projection_is_below_the_hard_bound_and_excess_remains_chargeable() {
		use codec::MaxEncodedLen;

		let projected = crate::weight_helper::projected_summary_size(32 * 1024 * 1024);
		let hard_max = crate::BlobTxSummaryRuntime::max_encoded_len() as u32;
		assert!(projected < hard_max);

		new_test_ext().execute_with(|| {
			crate::PrepaidBlobSummaryEntryCount::<Test>::put(1);
			crate::PrepaidBlobSummaryEncodedBytes::<Test>::put(projected);
			let projected_weight =
				crate::weight_helper::submit_blob_txs_summary::<Test>(1, projected);
			let hard_max_weight =
				crate::weight_helper::submit_blob_txs_summary::<Test>(1, hard_max);
			assert!(hard_max_weight.ref_time() > projected_weight.ref_time());
		});
	}

	#[test]
	fn summary_only_charges_work_not_prepaid_by_metadata() {
		new_test_ext().execute_with(|| {
			let bytes = crate::weight_helper::projected_summary_size(32 * 1024 * 1024);
			let unprepaid = crate::weight_helper::submit_blob_txs_summary::<Test>(1, bytes);

			crate::PrepaidBlobSummaryEntryCount::<Test>::put(1);
			crate::PrepaidBlobSummaryEncodedBytes::<Test>::put(bytes);
			let prepaid = crate::weight_helper::submit_blob_txs_summary::<Test>(1, bytes);
			let bookkeeping =
				<<Test as frame_system::Config>::DbWeight as Get<RuntimeDbWeight>>::get()
					.reads_writes(4, 2);
			let expected =
				<() as WeightInfo>::submit_blob_txs_summary(0, 0).saturating_add(bookkeeping);

			assert_eq!(prepaid, expected);
			assert!(unprepaid.ref_time() > prepaid.ref_time());
		});
	}

	#[test]
	fn submit_blob_txs_summary() {
		new_test_ext().execute_with(|| {
			let none: RuntimeOrigin = RawOrigin::None.into();

			let s1 = crate::BlobTxSummaryRuntime {
				hash: H256::random(),
				tx_index: 0,
				success: true,
				reason: None,
				ownership: Vec::new().try_into().unwrap(),
				eval_proof: None,
			};
			let s2 = crate::BlobTxSummaryRuntime {
				hash: H256::random(),
				tx_index: 1,
				success: false,
				reason: Some(b"example".to_vec().try_into().unwrap()),
				ownership: Vec::new().try_into().unwrap(),
				eval_proof: None,
			};

			let total_blob_size: u64 = (2 * H256::random().0.len()) as u64;
			let nb_blobs: u32 = 2;

			assert_ok!(DataAvailability::submit_blob_txs_summary(
				none,
				total_blob_size,
				nb_blobs,
				vec![s1, s2].try_into().unwrap(),
			));
		})
	}
}

mod set_blob_runtime_parameters {
	use crate::BlobRuntimeParams;
	use sp_runtime::Perbill;

	use super::*;

	#[test]
	fn set_blob_runtime_parameters() {
		new_test_ext().execute_with(|| {
			let before = BlobRuntimeParams::<Test>::get();

			let root: RuntimeOrigin = RawOrigin::Root.into();

			let max_blob_size = Some(10 * 1024 * 1024);
			let min_blob_holder_percentage = Some(Perbill::from_percent(5));
			let min_blob_holder_count = Some(3);
			let blob_ttl = Some(2_000);
			let temp_blob_ttl = Some(60);
			let min_tx_validity = Some(10);
			let max_tx_validity = Some(120);
			let max_retry = Some(5);
			let max_block_size = Some(1 * 1024 * 1024 * 1024);
			let vouch_threshold = Some(1);

			assert_ok!(DataAvailability::set_blob_runtime_parameters(
				root,
				max_blob_size,
				min_blob_holder_percentage,
				min_blob_holder_count,
				blob_ttl,
				temp_blob_ttl,
				min_tx_validity,
				max_tx_validity,
				max_retry,
				max_block_size,
				vouch_threshold,
			));

			let after = BlobRuntimeParams::<Test>::get();
			let expected = crate::BlobRuntimeParameters {
				max_blob_size: max_blob_size.unwrap(),
				min_blob_holder_percentage: min_blob_holder_percentage.unwrap(),
				min_blob_holder_count: min_blob_holder_count.unwrap(),
				blob_ttl: blob_ttl.unwrap(),
				temp_blob_ttl: temp_blob_ttl.unwrap(),
				min_transaction_validity: min_tx_validity.unwrap(),
				max_transaction_validity: max_tx_validity.unwrap(),
				max_blob_retry_before_discarding: max_retry.unwrap(),
				max_block_size: max_block_size.unwrap(),
				vouch_threshold: vouch_threshold.unwrap(),
			};

			assert_ne!(before, after);
			assert_eq!(after, expected);

			let event = RuntimeEvent::DataAvailability(Event::SubmitBlobRuntimeParametersSet {
				new_params: expected,
			});
			System::assert_last_event(event);
		})
	}

	#[test]
	fn set_blob_runtime_parameters_noop() {
		new_test_ext().execute_with(|| {
			let root: RuntimeOrigin = RawOrigin::Root.into();

			let before = BlobRuntimeParams::<Test>::get();

			assert_ok!(DataAvailability::set_blob_runtime_parameters(
				root, None, None, None, None, None, None, None, None, None, None
			));

			let after = BlobRuntimeParams::<Test>::get();
			assert_eq!(after, before);

			let event = RuntimeEvent::DataAvailability(Event::SubmitBlobRuntimeParametersSet {
				new_params: after,
			});
			System::assert_last_event(event);
		})
	}

	#[test]
	fn set_blob_runtime_parameters_errors() {
		new_test_ext().execute_with(|| {
			let baseline = BlobRuntimeParams::<Test>::get();

			let assert_unchanged = || {
				let now = BlobRuntimeParams::<Test>::get();
				assert_eq!(now, baseline);
			};

			{
				let root: RuntimeOrigin = RawOrigin::Root.into();
				let err = DataAvailability::set_blob_runtime_parameters(
					root,
					Some(32 * 1024 * 1024 + 1),
					None,
					None,
					None,
					None,
					None,
					None,
					None,
					None,
					None,
				);
				assert_noop!(err, Error::BlobSizeTooLarge);
				assert_unchanged();
			}

			{
				let root: RuntimeOrigin = RawOrigin::Root.into();
				let err = DataAvailability::set_blob_runtime_parameters(
					root,
					None,
					Some(Perbill::from_percent(0)),
					None,
					None,
					None,
					None,
					None,
					None,
					None,
					None,
				);
				assert_noop!(err, Error::MinBlobHolderPercentageInvalid);
				assert_unchanged();
			}

			{
				let root: RuntimeOrigin = RawOrigin::Root.into();
				let err = DataAvailability::set_blob_runtime_parameters(
					root,
					None,
					None,
					Some(0),
					None,
					None,
					None,
					None,
					None,
					None,
					None,
				);
				assert_noop!(err, Error::MinBlobHolderCountInvalid);
				assert_unchanged();
			}

			{
				let root: RuntimeOrigin = RawOrigin::Root.into();
				let err = DataAvailability::set_blob_runtime_parameters(
					root,
					None,
					None,
					None,
					Some(1_000),
					None,
					None,
					None,
					None,
					None,
					None,
				);
				assert_noop!(err, Error::BlobTtlTooShort);
				assert_unchanged();
			}

			{
				let root: RuntimeOrigin = RawOrigin::Root.into();
				let err = DataAvailability::set_blob_runtime_parameters(
					root,
					None,
					None,
					None,
					None,
					Some(10),
					None,
					None,
					None,
					None,
					None,
				);
				assert_noop!(err, Error::TempBlobTtlTooShort);
				assert_unchanged();
			}

			{
				let root: RuntimeOrigin = RawOrigin::Root.into();
				let err = DataAvailability::set_blob_runtime_parameters(
					root,
					None,
					None,
					None,
					None,
					None,
					Some(3),
					None,
					None,
					None,
					None,
				);
				assert_noop!(err, Error::MinTransactionValidityTooLow);
				assert_unchanged();
			}

			{
				let root: RuntimeOrigin = RawOrigin::Root.into();
				let err = DataAvailability::set_blob_runtime_parameters(
					root,
					None,
					None,
					None,
					None,
					None,
					None,
					Some(150),
					None,
					None,
					None,
				);
				assert_noop!(err, Error::MaxTransactionValidityTooHigh);
				assert_unchanged();
			}

			{
				let root: RuntimeOrigin = RawOrigin::Root.into();
				let err = DataAvailability::set_blob_runtime_parameters(
					root,
					None,
					None,
					None,
					None,
					None,
					None,
					None,
					Some(2),
					None,
					None,
				);
				assert_noop!(err, Error::MaxBlobRetryTooLow);
				assert_unchanged();
			}

			{
				let root: RuntimeOrigin = RawOrigin::Root.into();
				let err = DataAvailability::set_blob_runtime_parameters(
					root,
					None,
					None,
					None,
					None,
					None,
					None,
					None,
					None,
					Some(10 * 1024 * 1024 * 1024),
					None,
				);
				assert_noop!(err, Error::MaxBlockSizeTooLarge);
				assert_unchanged();
			}

			{
				let root: RuntimeOrigin = RawOrigin::Root.into();
				let err = DataAvailability::set_blob_runtime_parameters(
					root,
					None,
					None,
					None,
					None,
					None,
					None,
					None,
					None,
					None,
					Some(0),
				);
				assert_noop!(err, Error::InvalidVouchThreshold);
				assert_unchanged();
			}
		})
	}
}

mod set_submit_blob_metadata_fee_modifier {
	use super::*;
	use crate::SubmitBlobMetadataFeeModifier;
	use frame_support::dispatch::DispatchFeeModifier;

	#[test]
	fn default_value() {
		new_test_ext().execute_with(|| {
			let value = SubmitBlobMetadataFeeModifier::<Test>::get();
			assert_eq!(value.weight_maximum_fee, None);
			assert_eq!(value.weight_fee_divider, None);
			assert_eq!(value.weight_fee_multiplier, None);
		})
	}

	#[test]
	fn only_sudo_can_call_this() {
		new_test_ext().execute_with(|| {
			let alice: RuntimeOrigin = RawOrigin::Signed(ALICE).into();
			let value = SubmitBlobMetadataFeeModifier::<Test>::get();
			assert!(DataAvailability::set_submit_blob_metadata_fee_modifier(alice, value).is_err());
		})
	}

	#[test]
	fn set_submit_blob_metadata_fee_modifier() {
		new_test_ext().execute_with(|| {
			let root: RuntimeOrigin = RawOrigin::Root.into();

			let old_value = SubmitBlobMetadataFeeModifier::<Test>::get();
			let new_value = DispatchFeeModifier {
				weight_maximum_fee: Some(100),
				weight_fee_divider: Some(100),
				weight_fee_multiplier: Some(100),
			};

			assert_ne!(old_value, new_value);

			assert_ok!(DataAvailability::set_submit_blob_metadata_fee_modifier(
				root, new_value
			));
			assert_eq!(new_value, SubmitBlobMetadataFeeModifier::<Test>::get());
		})
	}
}

mod register_blob_offence {
	use crate::OffenceRecord;

	use super::*;
	use sp_core::sr25519::{Public, Signature};
	use sp_runtime::AccountId32;

	fn make_voucher(validator: AccountId32, block_author: AccountId32) -> crate::ValidatorVoucher {
		crate::ValidatorVoucher {
			validator,
			key: Public::from_h256(H256::zero()),
			session_index: 0,
			signature: Signature::from_raw([0u8; 64]),
			block_author,
		}
	}

	fn dummy_offence_key(kind: crate::BlobOffenceKind) -> crate::OffenceKey {
		crate::OffenceKey {
			kind,
			block_hash: H256::random(),
			blob_hash: None,
			missing_validator: None,
		}
	}

	#[test]
	fn register_blob_offence() {
		new_test_ext().execute_with(|| {
			let offence_key = dummy_offence_key(crate::BlobOffenceKind::SummaryNbBlobMismatch);

			let voucher = make_voucher(AccountId32::new([1; 32]), AccountId32::new([1; 32]));

			let res = DataAvailability::register_blob_offence(
				RawOrigin::Authorized.into(),
				offence_key.clone(),
				voucher.clone(),
			);
			assert_ok!(res);

			let expected = RuntimeEvent::DataAvailability(Event::BlobOffenceReported {
				who: 72340172838076673, // Hard coded account based on the voucher validator
				offence_key: offence_key.clone(),
				voucher,
				added: true,
			});
			System::assert_last_event(expected);

			let voucher = make_voucher(AccountId32::new([2; 32]), AccountId32::new([1; 32]));
			let res = DataAvailability::register_blob_offence(
				RawOrigin::Authorized.into(),
				offence_key.clone(),
				voucher.clone(),
			);
			assert_ok!(res);
			let expected = RuntimeEvent::DataAvailability(Event::BlobOffenceReported {
				who: 144680345676153346,
				offence_key,
				voucher,
				added: false,
			});
			System::assert_last_event(expected);
		});
	}

	#[test]
	fn register_blob_offence_errors() {
		new_test_ext().execute_with(|| {
			let origin: RuntimeOrigin = RawOrigin::Authorized.into();
			let alice_32 = AccountId32::new([1; 32]);
			let bob_32 = AccountId32::new([2; 32]);

			// Invalid Offence Key
			let offence_key = dummy_offence_key(crate::BlobOffenceKind::InvalidSignatureForBlob);
			let voucher = make_voucher(alice_32.clone(), alice_32.clone());
			let res = DataAvailability::register_blob_offence(origin.clone(), offence_key, voucher);
			assert_noop!(res, Error::InvalidOffenceKey);

			// Invalid session index
			let offence_key = dummy_offence_key(crate::BlobOffenceKind::SummaryNbBlobMismatch);
			let mut voucher = make_voucher(alice_32.clone(), alice_32.clone());
			voucher.session_index = 1000;
			let res = DataAvailability::register_blob_offence(origin.clone(), offence_key, voucher);
			assert_noop!(res, Error::InvalidVoucherSession);

			// DuplicateVouch
			let offence_key = dummy_offence_key(crate::BlobOffenceKind::SummaryNbBlobMismatch);
			let voucher = make_voucher(alice_32.clone(), alice_32.clone());
			assert_ok!(DataAvailability::register_blob_offence(
				origin.clone(),
				offence_key.clone(),
				voucher.clone()
			));
			let res = DataAvailability::register_blob_offence(
				origin.clone(),
				offence_key.clone(),
				voucher.clone(),
			);
			assert_noop!(res, Error::DuplicateVouch);

			// VouchListFull
			let mut record = OffenceRecord::<Test>::new(
				crate::BlobOffenceKind::SummaryNbBlobMismatch,
				H256::random(),
				None,
				None,
			);
			let max_vouches = <Test as crate::Config>::MaxVouchesPerRecord::get() as usize;
			let dummy_voucher = make_voucher(bob_32.clone(), bob_32.clone());
			for _ in 0..max_vouches {
				record.vouches.try_push(dummy_voucher.clone()).ok();
			}
			let res = record.vouches.try_push(dummy_voucher.clone());
			assert!(res.is_err());
		})
	}
}

mod clear_blob_offence_records {
	use super::*;
	use crate::{
		mock::{Balances, BlobVouchFeeReserve},
		BlobOffenceRecords,
	};
	use avail_core::currency::AVAIL;
	use frame_support::traits::ReservableCurrency;

	#[test]
	fn clear_blob_offence_records() {
		new_test_ext().execute_with(|| {
			BlobVouchFeeReserve::set(&AVAIL);
			// This reserve is unrelated to offence reporting and must remain untouched.
			assert_ok!(Balances::reserve(&ALICE, AVAIL));
			let original_balances = [Balances::free_balance(ALICE), Balances::free_balance(2)];
			for _ in 0..5 {
				let key = crate::OffenceKey {
					kind: crate::BlobOffenceKind::SummaryNbBlobMismatch,
					block_hash: H256::random(),
					blob_hash: Some(H256::random()),
					missing_validator: None,
				};
				let mut record = crate::OffenceRecord::<Test>::new(
					key.kind.clone(),
					key.block_hash,
					key.blob_hash.clone(),
					key.missing_validator.clone(),
				);
				for reporter in [ALICE, 2] {
					assert_ok!(DataAvailability::reserve_vouch_fee(&reporter));
					let mut account = [0; 32];
					account[..8].copy_from_slice(&reporter.to_le_bytes());
					record
						.vouches
						.try_push(crate::ValidatorVoucher {
							validator: account.into(),
							key: sp_core::sr25519::Public::from_h256(H256::zero()),
							session_index: 0,
							signature: sp_core::sr25519::Signature::from_raw([0; 64]),
							block_author: account.into(),
						})
						.unwrap();
				}
				BlobOffenceRecords::<Test>::insert(key, record);
			}

			assert!(!BlobOffenceRecords::<Test>::iter()
				.collect::<Vec<_>>()
				.is_empty());

			assert_ok!(DataAvailability::clear_blob_offence_records(
				RawOrigin::Root.into(),
				0
			));
			assert_eq!(BlobOffenceRecords::<Test>::iter().count(), 5);
			assert_eq!(Balances::reserved_balance(ALICE), 6 * AVAIL);
			assert_eq!(Balances::reserved_balance(2), 5 * AVAIL);

			assert_ok!(DataAvailability::clear_blob_offence_records(
				RawOrigin::Root.into(),
				1
			));
			assert_eq!(BlobOffenceRecords::<Test>::iter().count(), 4);
			assert_eq!(Balances::reserved_balance(ALICE), 5 * AVAIL);
			assert_eq!(Balances::reserved_balance(2), 4 * AVAIL);

			let root: RuntimeOrigin = RawOrigin::Root.into();
			assert_ok!(DataAvailability::clear_blob_offence_records(root, 5));

			assert!(BlobOffenceRecords::<Test>::iter()
				.collect::<Vec<_>>()
				.is_empty());
			assert_eq!(Balances::reserved_balance(ALICE), AVAIL);
			assert_eq!(Balances::reserved_balance(2), 0);
			assert_eq!(
				[Balances::free_balance(ALICE), Balances::free_balance(2)],
				original_balances
			);

			assert_ok!(DataAvailability::clear_blob_offence_records(
				RawOrigin::Root.into(),
				5
			));
			assert_eq!(Balances::reserved_balance(ALICE), AVAIL);
			assert_eq!(
				[Balances::free_balance(ALICE), Balances::free_balance(2)],
				original_balances
			);
		});
	}

	#[test]
	fn bad_origin() {
		new_test_ext().execute_with(|| {
			let alice: RuntimeOrigin = RawOrigin::Signed(ALICE).into();
			let res = DataAvailability::clear_blob_offence_records(alice, 5);
			assert_noop!(res, sp_runtime::DispatchError::BadOrigin);
		});
	}
}
