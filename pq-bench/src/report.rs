use std::fmt::Write;
use std::hint::black_box;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct Timing {
	pub median: Duration,
	pub p99: Duration,
	pub samples: usize,
}

impl Timing {
	pub fn once(d: Duration) -> Timing {
		Timing { median: d, p99: d, samples: 1 }
	}

	pub fn times(self, n: usize) -> Timing {
		Timing { median: self.median * n as u32, p99: self.p99 * n as u32, samples: self.samples }
	}
}

pub struct Budget {
	pub max: usize,
	pub min: usize,
	pub seconds: f64,
}

pub const FAST: Budget = Budget { max: 1000, min: 20, seconds: 3.0 };
pub const SLOW: Budget = Budget { max: 10, min: 3, seconds: 20.0 };

pub fn time<T>(budget: &Budget, mut f: impl FnMut(usize) -> T) -> Timing {
	black_box(f(0));
	let start = Instant::now();
	let mut times = Vec::new();
	while times.len() < budget.max && (times.len() < budget.min || start.elapsed().as_secs_f64() < budget.seconds) {
		let i = times.len() + 1;
		let t = Instant::now();
		black_box(f(i));
		times.push(t.elapsed());
	}
	times.sort();
	let n = times.len();
	Timing { median: times[n / 2], p99: times[((n * 99).div_ceil(100)).max(1) - 1], samples: n }
}

#[derive(Clone)]
pub enum Value {
	Time(Timing),
	Bytes(usize),
	Gas(usize),
	Text(String),
}

pub fn text(s: impl Into<String>) -> Value {
	Value::Text(s.into())
}

pub struct Table {
	pub caption: String,
	pub columns: Vec<String>,
	pub rows: Vec<Vec<Value>>,
}

impl Table {
	pub fn new(caption: impl Into<String>, columns: &[&str]) -> Table {
		Table { caption: caption.into(), columns: columns.iter().map(|c| c.to_string()).collect(), rows: Vec::new() }
	}
}

pub struct Section {
	pub title: String,
	pub intro: String,
	pub tables: Vec<Table>,
	pub notes: Vec<String>,
	pub findings: Vec<String>,
	pub key: Vec<[String; 4]>,
}

pub fn grouped(n: usize) -> String {
	let digits = n.to_string();
	let mut out = String::new();
	for (i, c) in digits.chars().enumerate() {
		if i > 0 && (digits.len() - i) % 3 == 0 {
			out.push(',');
		}
		out.push(c);
	}
	out
}

fn unit(s: f64) -> (f64, &'static str) {
	match s {
		s if s < 1e-6 => (1e9, "ns"),
		s if s < 1e-3 => (1e6, "µs"),
		s if s < 1.0 => (1e3, "ms"),
		_ => (1.0, "s"),
	}
}

fn number(x: f64) -> String {
	match x {
		x if x >= 100.0 => format!("{x:.0}"),
		x if x >= 10.0 => format!("{x:.1}"),
		x => format!("{x:.2}"),
	}
}

pub fn duration(d: Duration) -> String {
	let (scale, name) = unit(d.as_secs_f64());
	format!("{} {name}", number(d.as_secs_f64() * scale))
}

pub fn bytes(b: usize) -> String {
	match b {
		b if b < 100_000 => format!("{} B", grouped(b)),
		b if b < 1 << 20 => format!("{:.1} KiB", b as f64 / 1024.0),
		b => format!("{:.1} MiB", b as f64 / (1 << 20) as f64),
	}
}

pub fn ratio(after: f64, before: f64) -> String {
	match after / before {
		r if r >= 100.0 => format!("×{}", grouped(r.round() as usize)),
		r if r >= 10.0 => format!("×{r:.0}"),
		r => format!("×{r:.1}"),
	}
}

fn display(value: &Value) -> String {
	match value {
		Value::Time(t) if t.samples == 1 => duration(t.median),
		Value::Time(t) => {
			let (scale, name) = unit(t.median.as_secs_f64());
			format!(
				"{} {name} <sub>p99 {}</sub>",
				number(t.median.as_secs_f64() * scale),
				number(t.p99.as_secs_f64() * scale)
			)
		},
		Value::Bytes(b) => bytes(*b),
		Value::Gas(g) => format!("{} gas", grouped(*g)),
		Value::Text(s) => s.clone(),
	}
}

fn render_table(out: &mut String, table: &Table) {
	if !table.caption.is_empty() {
		writeln!(out, "**{}**\n", table.caption).unwrap();
	}
	writeln!(out, "| {} |", table.columns.join(" | ")).unwrap();
	let numeric = |i: usize| {
		table.rows.iter().all(|row| match &row[i] {
			Value::Text(s) => s.starts_with(|c: char| c.is_ascii_digit() || c == '×' || c == '+'),
			_ => true,
		})
	};
	let rule: Vec<&str> = (0..table.columns.len()).map(|i| if i > 0 && numeric(i) { "--:" } else { ":--" }).collect();
	writeln!(out, "|{}|", rule.join("|")).unwrap();
	for row in &table.rows {
		let cells: Vec<String> = row.iter().map(display).collect();
		writeln!(out, "| {} |", cells.join(" | ")).unwrap();
	}
	out.push('\n');
}

pub fn anchor(title: &str) -> String {
	title
		.to_lowercase()
		.chars()
		.filter_map(|c| match c {
			' ' => Some('-'),
			c if c.is_alphanumeric() || c == '-' => Some(c),
			_ => None,
		})
		.collect()
}

pub fn render(title: &str, front: &[Table], machine: &[(&str, String)], sections: &[Section], skipped: &[String]) -> String {
	let mut out = format!("# {title}\n\n");
	out.push_str("## Key findings\n\n");
	for section in sections {
		for finding in &section.findings {
			writeln!(out, "- {finding}").unwrap();
		}
	}
	if sections.iter().any(|s| !s.key.is_empty()) {
		out.push_str("\n## At a glance\n\nToday's scheme against the smallest and the fastest-to-verify post-quantum candidate. Sizes are what goes on chain or over the wire, times are verify times on one thread.\n\n");
		out.push_str("| Component | Today (not PQ unless noted) | Smallest PQ candidate | Fastest PQ verify |\n|:--|:--|:--|:--|\n");
		for section in sections {
			for [component, today, small, fast] in &section.key {
				writeln!(out, "| [{component}](#{}) | {today} | {small} | {fast} |", anchor(&section.title)).unwrap();
			}
		}
	}
	out.push_str("\nTimes read `median` then `p99` in small print. With fewer than 100 samples, p99 is the slowest sample.\n\n## Contents\n\n");
	for section in sections {
		writeln!(out, "- [{}](#{})", section.title, anchor(&section.title)).unwrap();
	}
	out.push_str("- [Real data used](#real-data-used)\n- [Machine and settings](#machine-and-settings)\n- [Not benchmarked](#not-benchmarked)\n");

	for section in sections {
		writeln!(out, "\n## {}\n\n{}\n", section.title, section.intro).unwrap();
		for table in &section.tables {
			render_table(&mut out, table);
		}
		for note in &section.notes {
			writeln!(out, "- {note}").unwrap();
		}
	}

	out.push_str("\n## Real data used\n\nEverything below is fetched from public RPC nodes by `pq-bench fetch`, checked (header hashes, GRANDPA signatures, BABE seals), and saved in `fixtures/`.\n\n");
	for table in front {
		render_table(&mut out, table);
	}
	out.push_str("## Machine and settings\n\n| | |\n|:--|:--|\n");
	for (name, value) in machine {
		writeln!(out, "| {name} | {value} |").unwrap();
	}
	out.push_str("\n## Not benchmarked\n\n");
	for line in skipped {
		writeln!(out, "- {line}").unwrap();
	}
	out
}
