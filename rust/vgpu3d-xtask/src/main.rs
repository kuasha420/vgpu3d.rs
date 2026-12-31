//! Small build/deploy/parity driver for the Rust vgpu3d rewrite.
//! Thin wrappers over the existing shell scripts and the guest test suite.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Locate the repo root from the working directory (or the build-time manifest
/// path as a fallback) so xtask works whether invoked from the repo root or
/// from `rust/` as `cargo run -p vgpu3d-xtask`.
fn repo_root() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        for dir in cwd.ancestors() {
            if dir.join("build/unsafe_budget.py").is_file() && dir.join("rust/Cargo.toml").is_file() {
                return dir.to_path_buf();
            }
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .to_path_buf()
}

fn run_at(dir: &Path, cmd: &str, args: &[&str]) -> i32 {
    let status = Command::new(cmd)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status();
    match status {
        Ok(s) => s.code().unwrap_or(1),
        Err(e) => {
            eprintln!("xtask: {cmd}: {e}");
            127
        }
    }
}

fn run(cmd: &str, args: &[&str]) -> i32 {
    run_at(&repo_root(), cmd, args)
}

fn cargo(args: &[&str]) -> i32 {
    let root = repo_root();
    run_at(&root.join("rust"), "cargo", args)
}

#[derive(Clone, Debug)]
struct Metric {
    api: String,
    value: f64,
    unit: String,
}

fn field(line: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\":", key);
    let i = line.find(&needle)? + needle.len();
    let rest = &line[i..];
    if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        Some(stripped[..end].to_string())
    } else {
        let end = rest.find(&[',', '}'][..]).unwrap_or(rest.len());
        Some(rest[..end].trim().to_string())
    }
}

fn load_bench(path: &str) -> Result<BTreeMap<String, Metric>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let mut out = BTreeMap::new();
    for line in text.lines() {
        if !line.contains("\"api\":") {
            continue;
        }
        let name = match field(line, "name") {
            Some(n) => n,
            None => continue,
        };
        let api = field(line, "api").unwrap_or_default();
        let unit = field(line, "unit").unwrap_or_default();
        let value = field(line, "value")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        out.insert(name, Metric { api, value, unit });
    }
    if out.is_empty() {
        return Err(format!("{path}: no bench metrics found"));
    }
    Ok(out)
}

fn parity(base_path: &str, cand_path: &str, pct: f64) -> i32 {
    let base = match load_bench(base_path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("xtask parity: {e}");
            return 2;
        }
    };
    let cand = match load_bench(cand_path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("xtask parity: {e}");
            return 2;
        }
    };
    println!(
        "{:<28} {:>12} {:>12} {:>8}  verdict",
        "metric", "base", "candidate", "delta%"
    );
    let mut bad = 0usize;
    let mut missing = 0usize;
    for (name, b) in &base {
        let c = match cand.get(name) {
            Some(c) => c,
            None => {
                println!("{:<28} {:>12.3} {:>12} {:>8}  MISSING", name, b.value, "-", "-");
                missing += 1;
                continue;
            }
        };
        let delta = if b.value != 0.0 {
            (c.value - b.value) / b.value * 100.0
        } else if c.value == 0.0 {
            0.0
        } else {
            f64::INFINITY
        };
        let ok = delta.abs() <= pct;
        if !ok {
            bad += 1;
        }
        println!(
            "{:<28} {:>12.3} {:>12.3} {:>8.2}  {}",
            name,
            b.value,
            c.value,
            delta,
            if ok { "ok" } else { "DRIFT" }
        );
        let _ = (&b.api, &b.unit, &c.api, &c.unit);
    }
    let extra: Vec<&String> = cand.keys().filter(|k| !base.contains_key(*k)).collect();
    if !extra.is_empty() {
        println!("candidate-only metrics: {}", extra.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "));
    }
    println!(
        "parity: {} metrics compared, {} drifted > {:.2}%, {} missing",
        base.len(),
        bad,
        pct,
        missing
    );
    if bad == 0 && missing == 0 {
        println!("PARITY PASS");
        0
    } else {
        println!("PARITY FAIL");
        1
    }
}

fn parity_tools(base_dir: &str, cand_dir: &str, names: &[String]) -> i32 {
    let all: Vec<String> = if names.is_empty() {
        let mut found: Vec<String> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(base_dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if let Some(stem) = n.strip_suffix(".out") {
                    found.push(stem.to_string());
                }
            }
        }
        found.sort();
        found
    } else {
        names.to_vec()
    };
    if all.is_empty() {
        println!("parity-tools: no <name>.out files in {base_dir}");
        return 2;
    }
    let mut ok = 0usize;
    let mut bad = 0usize;
    let mut missing = 0usize;
    for name in &all {
        let bpath = format!("{base_dir}/{name}.out");
        let cpath = format!("{cand_dir}/{name}.out");
        let b = match std::fs::read_to_string(&bpath) {
            Ok(t) => normalize_text(&t),
            Err(_) => {
                println!("{name}: MISSING base {bpath}");
                missing += 1;
                continue;
            }
        };
        let c = match std::fs::read_to_string(&cpath) {
            Ok(t) => normalize_text(&t),
            Err(_) => {
                println!("{name}: MISSING cand {cpath}");
                missing += 1;
                continue;
            }
        };
        if b == c {
            println!("{name}: MATCH ({} lines)", b.len());
            ok += 1;
        } else {
            println!("{name}: DIFF (base {} lines, cand {} lines)", b.len(), c.len());
            for i in 0..b.len().max(c.len()) {
                let bl = b.get(i).map(String::as_str).unwrap_or("<eof>");
                let cl = c.get(i).map(String::as_str).unwrap_or("<eof>");
                if bl != cl {
                    println!("  line {}: base={bl}", i + 1);
                    println!("  line {}: cand={cl}", i + 1);
                    break;
                }
            }
            bad += 1;
        }
    }
    println!("parity-tools: {ok} match, {bad} diff, {missing} missing");
    if bad == 0 && missing == 0 {
        println!("TOOLS PARITY PASS");
        0
    } else {
        println!("TOOLS PARITY FAIL");
        1
    }
}

/// Replace the all-digit text between `prefix` and `suffix` with `repl`.
fn mask_digits_between(line: &str, prefix: &str, suffix: &str, repl: &str) -> String {
    if let Some(i) = line.find(prefix) {
        let start = i + prefix.len();
        let rest = &line[start..];
        if let Some(j) = rest.find(suffix) {
            let mid = &rest[..j];
            if !mid.is_empty() && mid.chars().all(|c| c.is_ascii_digit()) {
                return format!(
                    "{}{}{}{}",
                    &line[..start],
                    repl,
                    suffix,
                    &rest[j + suffix.len()..]
                );
            }
        }
    }
    line.to_string()
}

/// Replace any text between `prefix` and the first `suffix` after it.
fn mask_any_between(line: &str, prefix: &str, suffix: &str, repl: &str) -> String {
    if let Some(i) = line.find(prefix) {
        let start = i + prefix.len();
        let rest = &line[start..];
        if let Some(j) = rest.find(suffix) {
            return format!(
                "{}{}{}{}",
                &line[..start],
                repl,
                suffix,
                &rest[j + suffix.len()..]
            );
        }
    }
    line.to_string()
}

/// Mask every digit run after `marker` (only applied to lines whose fields are
/// all runtime counters, e.g. the tearcheck capture summary).
fn mask_digits_after(line: &str, marker: &str) -> String {
    let Some(i) = line.find(marker) else {
        return line.to_string();
    };
    let mut out = String::from(&line[..i + marker.len()]);
    let mut it = line[i + marker.len()..].chars().peekable();
    while let Some(c) = it.next() {
        if c.is_ascii_digit() {
            while matches!(it.peek(), Some(d) if d.is_ascii_digit()) {
                it.next();
            }
            out.push_str("<n>");
        } else {
            out.push(c);
        }
    }
    out
}

/// Mask every digit run immediately before `suffix`.
fn mask_digits_before(line: &str, suffix: &str) -> String {
    let mut out = line.to_string();
    while let Some(j) = out.find(suffix) {
        let bytes = out.as_bytes();
        let mut k = j;
        while k > 0 && bytes[k - 1].is_ascii_digit() {
            k -= 1;
        }
        if k == j {
            // No digits before this occurrence; move past it to avoid looping.
            let next = j + suffix.len();
            if next >= out.len() {
                break;
            }
            let tail = mask_digits_before(&out[next..], suffix);
            out = format!("{}{}", &out[..next], tail);
            break;
        }
        out = format!("{}{}{}", &out[..k], "<n>", &out[j..]);
    }
    out
}

fn mask_runtime_counts(line: &str) -> String {
    let mut s = mask_digits_between(line, "presented ", " frames", "<n>");
    s = mask_digits_between(&s, "frames ", " (", "<n>");
    s = mask_digits_between(&s, "swapchain recreated ", " times", "<n>");
    s = mask_any_between(&s, "mapped at ", " (type", "<ptr>");
    s = mask_digits_after(&s, "captures ");
    s = mask_digits_after(&s, "mixed-frame captures: ");
    s = mask_digits_before(&s, " handles");
    s
}

/// Normalize tool output for C-vs-Rust comparison: timings/rates vary per run, so
/// decimal numbers are masked; runtime frame/capture/handle counters and the
/// mapped-pointer address in `vkcompute` are also masked. Everything else
/// (tags, names, PASS/FAIL, RESULT) must match line for line.
fn normalize_text(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end();
        let mut s = String::new();
        let mut num = String::new();
        for ch in line.chars() {
            if ch.is_ascii_digit() || ch == '.' {
                num.push(ch);
            } else {
                if num.contains('.') && num.chars().any(|c| c.is_ascii_digit()) {
                    s.push_str("<num>");
                } else {
                    s.push_str(&num);
                }
                num.clear();
                s.push(ch);
            }
        }
        if num.contains('.') && num.chars().any(|c| c.is_ascii_digit()) {
            s.push_str("<num>");
        } else {
            s.push_str(&num);
        }
        out.push(mask_runtime_counts(&s));
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    let rc = match cmd {
        "abi" => cargo(&["test", "-p", "vgpu3d-abi", "--target", "x86_64-unknown-linux-gnu"]),
        "test-umd" => cargo(&["test", "-p", "vgpu3d-umd", "--target", "x86_64-unknown-linux-gnu"]),
        "test" => cargo(&[
            "test",
            "-p",
            "vgpu3d-abi",
            "-p",
            "vgpu3d-umd",
            "-p",
            "vgpu3d-xtask",
            "--target",
            "x86_64-unknown-linux-gnu",
        ]),
        "unsafe" => run("python3", &["build/unsafe_budget.py"]),
        "build-tools" => run("bash", &["build/build_rust_tools.sh"]),
        "build-umd" => run("bash", &["build/build_rust_umd.sh"]),
        "ci" => run("bash", &["build/rust_ci.sh"]),
        "parity" => {
            let rest = &args[1..];
            if rest.len() < 2 {
                println!("usage: vgpu3d-xtask parity <baseline.json> <candidate.json> [--pct N]");
                2
            } else {
                let mut pct = 2.0;
                let mut i = 2;
                while i + 1 < rest.len() {
                    if rest[i] == "--pct" {
                        pct = rest[i + 1].parse().unwrap_or(2.0);
                    }
                    i += 1;
                }
                parity(&rest[0], &rest[1], pct)
            }
        }
        "clippy" => cargo(&[
            "clippy",
            "--offline",
            "--target",
            "x86_64-pc-windows-gnu",
            "--workspace",
            "--no-deps",
            "--",
            "-D",
            "warnings",
        ]),
        "parity-tools" => {
            let rest = &args[1..];
            if rest.len() < 2 {
                println!("usage: vgpu3d-xtask parity-tools <base_dir> <cand_dir> [name...]");
                2
            } else {
                let names: Vec<String> = rest[2..].to_vec();
                parity_tools(&rest[0], &rest[1], &names)
            }
        }
        _ => {
            println!("usage: vgpu3d-xtask <abi|test-umd|test|unsafe|build-tools|build-umd|ci|clippy|parity|parity-tools>");
            0
        }
    };
    std::process::exit(rc);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_root_contains_build_scripts() {
        let root = repo_root();
        assert!(root.join("build/unsafe_budget.py").is_file(), "repo root: {}", root.display());
        assert!(root.join("rust/Cargo.toml").is_file());
    }

    #[test]
    fn field_parses_string_and_number() {
        let line = r#"  {"api":"Vulkan","name":"vk_submit_fence_lat","value":24.500,"unit":"us","note":"x"}"#;
        assert_eq!(field(line, "api").as_deref(), Some("Vulkan"));
        assert_eq!(field(line, "name").as_deref(), Some("vk_submit_fence_lat"));
        assert_eq!(field(line, "value").as_deref(), Some("24.500"));
        assert_eq!(field(line, "note").as_deref(), Some("x"));
        assert_eq!(field(line, "missing"), None);
    }

    #[test]
    fn load_bench_reads_metrics() {
        let path = std::env::temp_dir().join("vgpu3d_xtask_bench_test.json");
        std::fs::write(
            &path,
            "[\n  {\"api\":\"Win32\",\"name\":\"win32_dwm_flush\",\"value\":126.000,\"unit\":\"FPS\",\"p50_ms\":7.9,\"p95_ms\":8.4,\"p99_ms\":8.9,\"note\":\"\"}\n]\n",
        )
        .unwrap();
        let m = load_bench(path.to_str().unwrap()).unwrap();
        assert_eq!(m.len(), 1);
        let x = &m["win32_dwm_flush"];
        assert_eq!(x.api, "Win32");
        assert_eq!(x.value, 126.0);
        assert_eq!(x.unit, "FPS");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn load_bench_rejects_empty() {
        let path = std::env::temp_dir().join("vgpu3d_xtask_empty_test.json");
        std::fs::write(&path, "[]\n").unwrap();
        assert!(load_bench(path.to_str().unwrap()).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn normalize_text_masks_only_decimals() {
        assert_eq!(
            normalize_text("fps=1353.8 us, 12 frames\n"),
            vec!["fps=<num> us, 12 frames".to_string()]
        );
        assert_eq!(
            normalize_text("[PASS] 2d 64x64 fmt 10\n"),
            vec!["[PASS] 2d 64x64 fmt 10".to_string()]
        );
    }

    #[test]
    fn normalize_text_masks_runtime_counts() {
        assert_eq!(
            normalize_text("[PASS] presented 183 frames (61.0 fps)\n"),
            vec!["[PASS] presented <n> frames (<num> fps)".to_string()]
        );
        assert_eq!(
            normalize_text("frames 180 (66.7 fps, 400 shader loops, interval 0, 3 buffers, flip model)\n"),
            vec!["frames <n> (<num> fps, 400 shader loops, interval 0, 3 buffers, flip model)".to_string()]
        );
        assert_eq!(
            normalize_text("captures 58: red 29, blue 28, mixed 0, mostly-other 1\n"),
            vec!["captures <n>: red <n>, blue <n>, mixed <n>, mostly-other <n>".to_string()]
        );
        assert_eq!(
            normalize_text("[PASS] mixed-frame captures: 0 of 58\n"),
            vec!["[PASS] mixed-frame captures: <n> of <n>".to_string()]
        );
        assert_eq!(
            normalize_text("[INFO] after 1 s: 100 handles, 12.5 MiB reserved; after 4 s: 101 handles, 12.5 MiB reserved\n"),
            vec!["[INFO] after 1 s: <n> handles, <num> MiB reserved; after 4 s: <n> handles, <num> MiB reserved".to_string()]
        );
        assert_eq!(
            normalize_text("[PASS] host visible buffer 4096 KiB mapped at 0x0000000001234567 (type 1, flags 0x3, heap 0)\n"),
            vec!["[PASS] host visible buffer 4096 KiB mapped at <ptr> (type 1, flags 0x3, heap 0)".to_string()]
        );
    }

}
