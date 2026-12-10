mod bridge;
mod consensus;
mod fixtures;
mod fri;
mod report;
mod schemes;
mod signatures;

use clap::{Parser, Subcommand, ValueEnum};
use fixtures::{signed_extrinsics, submit_data, Header, Network};
use report::{bytes, text, Table, Value};
use std::path::Path;
use std::process::Command;

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Part {
	Accounts,
	Grandpa,
	Babe,
	Hash,
	Fri,
	Bridges,
}

#[derive(Subcommand)]
enum Action {
	#[command(about = "Fetch real blocks and consensus state from Avail mainnet and Infinity into fixtures/")]
	Fetch,
}

#[derive(Parser)]
#[command(about = "Benchmark today's Avail crypto against its post-quantum candidates, on real chain data")]
struct Args {
	#[command(subcommand)]
	action: Option<Action>,
	#[arg(long, value_enum, value_delimiter = ',', help = "Parts to run, all by default")]
	only: Vec<Part>,
	#[arg(long, default_value_t = 18, help = "log2 of the leanSig active epochs, at most 18")]
	lean_lifetime: u32,
	#[arg(long, help = "CPU threads for parallel code (provers, FRI, leanSig keygen), all by default")]
	threads: Option<usize>,
}

fn read(path: &str) -> String {
	std::fs::read_to_string(path).unwrap_or_default()
}

fn field<'a>(text: &'a str, key: &str) -> &'a str {
	text.lines().find(|l| l.starts_with(key)).and_then(|l| l.split_once([':', '='])).map_or("unknown", |(_, v)| v.trim().trim_matches('"'))
}

fn run(cmd: &str, args: &[&str]) -> String {
	Command::new(cmd).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

fn locked(name: &str) -> String {
	let lock = include_str!("../Cargo.lock");
	let entries: Vec<String> = lock
		.split("[[package]]")
		.filter(|b| b.contains(&format!("name = \"{name}\"\n")))
		.map(|block| {
			let version = field(block, "version");
			match block.lines().find(|l| l.starts_with("source = \"git+")) {
				Some(source) => {
					let (repo, rev) = source.trim_end_matches('"').rsplit_once('#').unwrap();
					let repo = repo.trim_start_matches("source = \"git+https://github.com/").trim_end_matches(".git");
					format!("`{}` at `{}`", repo.split(['?', '.']).next().unwrap(), &rev[..8])
				},
				None => version.to_string(),
			}
		})
		.collect();
	entries.join("; ")
}

fn machine(threads: usize, started: chrono::DateTime<chrono::Local>) -> Vec<(&'static str, String)> {
	let cpu = read("/proc/cpuinfo");
	let flags = field(&cpu, "flags");
	let simd: Vec<&str> = ["sse4_2", "avx2", "avx512f", "sha_ni", "aes"].into_iter().filter(|f| flags.split(' ').any(|x| x == *f)).collect();
	let mem: f64 = field(&read("/proc/meminfo"), "MemTotal").trim_end_matches(" kB").parse().unwrap_or(0.0);
	let kernel = read("/proc/sys/kernel/osrelease");
	let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
	let git = |args: &[&str]| run("git", &[&["-C", crate_dir.parent().unwrap().to_str().unwrap()], args].concat());
	let avail = match git(&["status", "--porcelain"]).is_empty() {
		true => git(&["rev-parse", "--short", "HEAD"]),
		false => format!("{} (with local changes)", git(&["rev-parse", "--short", "HEAD"])),
	};
	vec![
		("CPU", field(&cpu, "model name").to_string()),
		("Cores", format!("{} cores, {} threads", field(&cpu, "cpu cores"), std::thread::available_parallelism().map_or(0, |n| n.get()))),
		("SIMD", simd.join(", ")),
		("Memory", format!("{:.1} GiB", mem / (1 << 20) as f64)),
		("OS", format!("{}, kernel {}", field(&read("/etc/os-release"), "PRETTY_NAME"), kernel.trim())),
		("Rust", run("rustc", &["--version"])),
		("Build", "`--release`, `-C target-cpu=native`".into()),
		("Threads", format!("{threads} for provers, FRI and leanSig keygen; 1 for signatures, hashes and verifiers")),
		("Date", started.format("%Y-%m-%d %H:%M").to_string()),
		("Duration", format!("{} min", (chrono::Local::now() - started).num_minutes())),
		("Samples", "fast operations: up to 1000 samples or 3 s (at least 20); FRI: up to 40 samples or 15 s (at least 15); slow ones (leanVM provers, Groth16 fixture): up to 10 or 20 s (at least 3). Each measurement starts with one untimed warm-up run".into()),
		("avail", format!("`{avail}`")),
		("avail-core, avail-fri", locked("avail-core")),
		("polkadot-sdk (sp-core)", locked("sp-core")),
		("leanXMSS and leanVM provers", locked("lean-xmss-leanvm-host")),
		("leanVM (leanSPHINCS, lean_vrf, keccak256)", locked("lean_sphincs")),
		("leanSig (Poseidon1; Poseidon2)", locked("leansig")),
		("SLH-DSA", format!("RustCrypto `slh-dsa` {}", locked("slh-dsa"))),
		("Falcon, ML-DSA", format!("PQClean via `pqcrypto-falcon` {}, `pqcrypto-mldsa` {}", locked("pqcrypto-falcon"), locked("pqcrypto-mldsa"))),
	]
}

fn real_data(networks: &[Network]) -> Vec<Table> {
	let mut blocks = Table::new("Blocks", &["Network", "Block", "Why", "Extrinsics", "Signed", "Data submitted", "Header", "Slot"]);
	let mut state = Table::new("Consensus state", &["Network", "Runtime", "GRANDPA authorities", "Justification", "BABE epoch", "Block time"]);
	for n in networks {
		for b in &n.blocks {
			let why = match b.label.as_str() {
				"big" => "biggest data block found",
				"busy" => "recent block with data",
				"blobs" => "most signed txs found",
				_ => "recent",
			};
			blocks.rows.push(vec![
				text(n.name.clone()),
				text(format!("{}", b.number)),
				text(why),
				text(b.extrinsics.len().to_string()),
				text(signed_extrinsics(b).len().to_string()),
				Value::Bytes(submit_data(b).iter().map(Vec::len).sum()),
				Value::Bytes(b.header.len()),
				text(Header::parse(&b.header).slot().to_string()),
			]);
		}
		let j = n.justification();
		state.rows.push(vec![
			text(n.name.clone()),
			text(format!("spec {}", n.spec_version)),
			text(format!("{} (set id {})", n.finality.authorities.len(), n.finality.set_id)),
			text(format!("block {}, {} signatures, {}", j.target_number, j.precommits.len(), bytes(n.finality.justification.len()))),
			text(format!("#{}, {} authorities, {} slots", n.epoch.index, n.epoch.authorities.len(), n.epoch_length)),
			text(if n.slot_duration_ms == 6000 { "6 s".to_string() } else { format!("{} s (the bench uses 6 s, as on Infinity)", n.slot_duration_ms / 1000) }),
		]);
	}
	vec![blocks, state]
}

fn main() {
	let args = Args::parse();
	if let Some(Action::Fetch) = args.action {
		fixtures::fetch("mainnet", &[("big".into(), 3_406_734), ("busy".into(), 3_835_100)]);
		fixtures::fetch("infinity", &[("blobs".into(), 417_920)]);
		return;
	}
	let threads = args.threads.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
	rayon::ThreadPoolBuilder::new().num_threads(threads).build_global().expect("rayon pool");
	let on = |p: Part| args.only.is_empty() || args.only.contains(&p);
	let started = chrono::Local::now();
	let networks = fixtures::load();

	let keys = match on(Part::Accounts) || on(Part::Grandpa) || on(Part::Babe) {
		true => {
			eprintln!("key generation");
			schemes::all(args.lean_lifetime)
		},
		false => Vec::new(),
	};
	let mut sections = Vec::new();
	let mut aggregates = Vec::new();
	if on(Part::Accounts) {
		eprintln!("accounts");
		sections.push(signatures::accounts(&networks, &keys));
	}
	if on(Part::Grandpa) {
		eprintln!("grandpa");
		sections.push(consensus::grandpa_votes(&networks, &keys));
		let (section, agg) = consensus::grandpa_justifications(&networks, &keys);
		sections.push(section);
		aggregates = agg;
	}
	if on(Part::Babe) {
		eprintln!("babe");
		let (seal, seal_verify) = consensus::babe_seal(&networks, &keys);
		let (slot, vrf_verify) = consensus::babe_slot(&networks);
		sections.push(seal);
		sections.push(slot);
		sections.push(consensus::babe_range(&networks, seal_verify, vrf_verify));
	}
	if on(Part::Hash) {
		eprintln!("header hash");
		sections.push(consensus::header_hash(&networks));
	}
	if on(Part::Fri) {
		eprintln!("fri");
		sections.push(fri::fri(&networks));
	}
	if on(Part::Bridges) {
		eprintln!("bridges");
		sections.push(bridge::eth_to_avail());
		if !aggregates.is_empty() {
			sections.push(bridge::avail_to_eth(&aggregates));
		}
	}

	let skipped = [
		"Authority discovery, blob attestations and vouchers: off chain, so there is no real data to replay. Each is one signature per message, so its cost per message is the Accounts row of the same scheme.".to_string(),
		"ImOnline heartbeats: the pallet is being removed.".into(),
		"SP1 proving and the SP1 compressed STARK verifier: SP1's CPU prover could not build a proof on this machine. The colleague's `pqc-bench` reports about 1.35 M RISC-V cycles to verify one SLH-DSA signature in SP1 (unverified here).".into(),
		"leanSig aggregation with leanMultisig (Poseidon): not wired here. The aggregation measured is the leanXMSS (Keccak) one of the leanVM provers.".into(),
		"ML-DSA-65 and other FRI rates or query counts: out of scope.".into(),
	];
	let markdown = report::render("Avail post-quantum benchmark", &real_data(&networks), &machine(threads, started), &sections, &skipped);
	let output = Path::new(env!("CARGO_MANIFEST_DIR")).join("output");
	std::fs::create_dir_all(&output).expect("create output dir");
	let path = output.join(started.format("pq-bench-%Y-%m-%dT%H-%M.md").to_string());
	std::fs::write(&path, markdown).expect("write report");
	println!("{}", path.display());
}
