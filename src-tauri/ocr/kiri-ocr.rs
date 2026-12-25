//! Public `kiri-ocr` command. The app runs `kiri-ocr-engine` directly; this
//! wrapper is the installed command's stdout, name, and model-list contract.

use std::env;
use std::ffi::OsString;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

const KIRI_VERSION: &str = match option_env!("KIRI_VERSION") {
    Some(version) => version,
    None => "0.0.0-test",
};

const SMALL_MODEL_FILES: [&str; 3] = [
    "PP-OCRv6_small_det.mnn",
    "PP-OCRv6_small_rec.mnn",
    "ppocr_keys_v6_small.txt",
];

fn main() {
    // SAFETY: SIGPIPE is 13 on Linux and macOS. Restoring the default handler
    // only changes how a closed stdout pipe is reported for this process.
    #[cfg(unix)]
    unsafe {
        extern "C" {
            fn signal(sig: i32, handler: usize) -> usize;
        }
        signal(13, 0);
    }
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let executable = env::current_exe().unwrap_or_else(|_| PathBuf::from("kiri-ocr"));
    let engine = find_engine(&executable);
    let models = installed_models_dir(&executable);

    if is_version_request(&args) {
        print_version(engine.as_deref());
        return;
    }
    if is_help_request(&args) {
        std::process::exit(print_help(engine.as_deref(), &args));
    }
    if is_list_request(&args) {
        std::process::exit(print_list(engine.as_deref(), models.as_deref(), &args));
    }
    let Some(engine) = engine else {
        eprintln!("kiri-ocr: bundled recognition engine was not found");
        std::process::exit(1);
    };
    let args = augment_model_args(&args, models.as_deref());
    std::process::exit(forward(&engine, &args));
}

fn print_version(engine: Option<&Path>) {
    match engine.and_then(engine_version) {
        Some(upstream) => println!("kiri-ocr {KIRI_VERSION} ({upstream})"),
        None => println!("kiri-ocr {KIRI_VERSION}"),
    }
}

fn print_help(engine: Option<&Path>, args: &[OsString]) -> i32 {
    let Some(engine) = engine else {
        eprintln!("kiri-ocr: bundled recognition engine was not found");
        return 1;
    };
    let output = match engine_command(engine).args(args).output() {
        Ok(output) => output,
        Err(error) => {
            eprintln!("kiri-ocr: could not start the recognition engine: {error}");
            return 1;
        }
    };
    let upstream = engine_version(engine);
    let stdout = rewrite_branding(&decode_clean(&output.stdout));
    let stderr = rewrite_branding(&decode_clean(&output.stderr));
    print!(
        "kiri-ocr {KIRI_VERSION} — Kiri's bundled text recognition tool\n\n\
         This is the kiri-ocr command installed with Kiri. It runs {}.\n\
         Stdout is only the recognition result for the requested format.\n\
         Hardware diagnostics are written to stderr.\n\n\
         {stdout}",
        upstream_phrase(upstream.as_deref())
    );
    eprint!("{stderr}");
    output.status.code().unwrap_or(1)
}

fn print_list(engine: Option<&Path>, install_dir: Option<&Path>, args: &[OsString]) -> i32 {
    let request = match parse_list_args(args) {
        Ok(request) => request,
        Err(error) => {
            eprintln!("kiri-ocr: {error}");
            eprintln!("Usage: kiri-ocr list [--detailed] [--models-dir DIR]");
            return 2;
        }
    };
    println!("kiri-ocr {KIRI_VERSION}");
    println!();
    match install_dir {
        Some(dir) => print!(
            "{}",
            format_model_report("Installed with Kiri: PP-OCRv6 small", dir)
        ),
        None => println!("Installed with Kiri: PP-OCRv6 small\n  not found next to this command\n"),
    }
    if let Some(dir) = request.models_dir.as_deref() {
        let same = install_dir.is_some_and(|installed| same_dir(installed, dir));
        if !same {
            println!();
            print!("{}", format_model_report("Requested model directory", dir));
        }
    }
    println!("These files ship with the Kiri package. The app uses them for local OCR.");
    println!("`kiri-ocr recognize IMAGE` uses the engine's embedded PP-OCRv6 tiny model.");
    println!(
        "`kiri-ocr recognize --det-model v6-small IMAGE` reads the installed PP-OCRv6 small files."
    );
    println!();
    let Some(engine) = engine else {
        eprintln!("kiri-ocr: bundled recognition engine was not found");
        return 1;
    };
    let upstream = engine_version(engine).unwrap_or_else(|| "newbee-ocr".to_string());
    println!("Engine catalog ({upstream}). [external] means that engine can download the model.");
    println!("It does not mean the installed PP-OCRv6 small files above are missing.");
    println!();
    let mut engine_args = vec![OsString::from("list")];
    if request.detailed {
        engine_args.push(OsString::from("--detailed"));
    }
    forward(engine, &engine_args)
}

fn upstream_phrase(version: Option<&str>) -> String {
    match version {
        Some(version) => format!("the bundled {version} engine"),
        None => "the bundled newbee-ocr engine".to_string(),
    }
}

fn engine_command(engine: &Path) -> Command {
    let mut command = Command::new(engine);
    // Clap prints this argv0 in usage text. The engine file keeps its own name.
    #[cfg(unix)]
    command.arg0("kiri-ocr");
    command
}

fn engine_version(engine: &Path) -> Option<String> {
    let output = Command::new(engine).arg("--version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = decode_clean(&output.stdout);
    let line = text.lines().next()?.trim();
    if line.is_empty() {
        None
    } else {
        Some(line.to_string())
    }
}

fn forward(engine: &Path, args: &[OsString]) -> i32 {
    let mut child = match engine_command(engine)
        .args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            eprintln!("kiri-ocr: could not start the recognition engine: {error}");
            return 1;
        }
    };
    let mut stdout = child.stdout.take().expect("stdout pipe");
    let mut stderr = child.stderr.take().expect("stderr pipe");
    let stderr_thread = thread::spawn(move || {
        let mut raw = Vec::new();
        let _ = stderr.read_to_end(&mut raw);
        let text = rewrite_branding(&decode_clean(&raw));
        let _ = std::io::stderr().write_all(text.as_bytes());
        let _ = std::io::stderr().flush();
    });
    let mut pending = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        match stdout.read(&mut buffer) {
            Ok(0) => break,
            Ok(size) => {
                pending.extend_from_slice(&buffer[..size]);
                emit_ready(&mut pending, false);
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                eprintln!("kiri-ocr: {error}");
                let _ = child.kill();
                let _ = child.wait();
                let _ = stderr_thread.join();
                return 1;
            }
        }
    }
    emit_ready(&mut pending, true);
    let _ = std::io::stdout().flush();
    let _ = stderr_thread.join();
    match child.wait() {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            eprintln!("kiri-ocr: {error}");
            1
        }
    }
}

fn emit_ready(pending: &mut Vec<u8>, finished: bool) {
    let (stdout, stderr) = take_lines(pending, finished);
    let _ = std::io::stdout().write_all(&stdout);
    let _ = std::io::stderr().write_all(&stderr);
}

fn decode_clean(bytes: &[u8]) -> String {
    let mut owned = bytes.to_vec();
    let (stdout, _) = take_lines(&mut owned, true);
    String::from_utf8_lossy(&stdout).into_owned()
}

fn rewrite_branding(text: &str) -> String {
    text.replace("Newbee OCR", "Kiri OCR")
        .replace("newbee-ocr", "kiri-ocr")
}

fn take_lines(pending: &mut Vec<u8>, finished: bool) -> (Vec<u8>, Vec<u8>) {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    loop {
        let Some(index) = pending.iter().position(|byte| *byte == b'\n') else {
            break;
        };
        let line: Vec<u8> = pending.drain(..=index).collect();
        route_line(&line, &mut stdout, &mut stderr);
    }
    if finished && !pending.is_empty() {
        let line: Vec<u8> = pending.drain(..).collect();
        route_line(&line, &mut stdout, &mut stderr);
    }
    (stdout, stderr)
}

fn route_line(line: &[u8], stdout: &mut Vec<u8>, stderr: &mut Vec<u8>) {
    if let Some(index) = diagnostic_split(line) {
        if index > 0 {
            stdout.extend_from_slice(&line[..index]);
        }
        stderr.extend_from_slice(&line[index..]);
        return;
    }
    stdout.extend_from_slice(line);
}

fn diagnostic_split(line: &[u8]) -> Option<usize> {
    let line = std::str::from_utf8(line).ok()?.trim_ascii_end();
    if is_mnn_diagnostic(line.trim_ascii_start()) {
        return Some(0);
    }
    // Buffered MNN output may directly follow the last JSON delimiter.
    // A CPU group has its own closing bracket, so check earlier delimiters too.
    line.rmatch_indices(['}', ']']).find_map(|(index, _)| {
        let offset = index + 1;
        is_mnn_diagnostic(&line[offset..]).then_some(offset)
    })
}

fn is_mnn_diagnostic(line: &str) -> bool {
    if line == "Init Metal Error" {
        return true;
    }
    if let Some(features) = line.strip_prefix("The device supports:") {
        return ["i8sdot:", "fp16:", "i8mm:"]
            .iter()
            .any(|name| features.contains(name))
            && !features.contains('"');
    }
    // The same hardware probe reports the file on failure and a list of
    // logical CPUs and frequency bounds on success. Both vary by host.
    if let Some(path) = line.strip_prefix("Can't open file:/sys/devices/system/cpu/cpufreq/") {
        return path.split_once('/').is_some_and(|(dir, file)| {
            !dir.is_empty()
                && matches!(
                    file,
                    "affected_cpus" | "cpuinfo_min_freq" | "cpuinfo_max_freq"
                )
        });
    }
    let Some((cpus, range)) = line
        .strip_prefix("CPU Group: [")
        .and_then(|s| s.split_once("],"))
    else {
        return false;
    };
    let Some((min, max)) = range.split_once(" - ") else {
        return false;
    };
    !cpus.trim_ascii().is_empty()
        && cpus
            .split_ascii_whitespace()
            .all(|cpu| cpu.parse::<u32>().is_ok())
        && min.trim_ascii().parse::<i64>().is_ok()
        && max.trim_ascii().parse::<i64>().is_ok()
}

fn find_engine(executable: &Path) -> Option<PathBuf> {
    if let Some(path) = env::var_os("KIRI_OCR_ENGINE") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let candidate = executable.parent()?.join("kiri-ocr-engine");
    candidate.is_file().then_some(candidate)
}

fn installed_models_dir(executable: &Path) -> Option<PathBuf> {
    if let Some(path) = env::var_os("KIRI_OCR_MODELS") {
        let path = PathBuf::from(path);
        if path.is_dir() {
            return Some(canonicalize_dir(&path));
        }
    }
    let exe_dir = executable.parent()?;
    let candidates = [
        exe_dir.join("ocr-runtime"),
        exe_dir.join("../lib/kiri/ocr-runtime"),
        exe_dir.join("../Resources/ocr-runtime"),
    ];
    candidates
        .iter()
        .find(|dir| small_models_present(dir))
        .or_else(|| candidates.iter().find(|dir| dir.is_dir()))
        .map(|dir| canonicalize_dir(dir))
}

fn canonicalize_dir(dir: &Path) -> PathBuf {
    dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf())
}

fn small_models_present(dir: &Path) -> bool {
    SMALL_MODEL_FILES
        .iter()
        .all(|name| dir.join(name).is_file())
}

fn same_dir(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn format_model_report(title: &str, dir: &Path) -> String {
    let mut lines = vec![title.to_string(), format!("  {}", dir.display())];
    for name in SMALL_MODEL_FILES {
        let state = if dir.join(name).is_file() {
            "present"
        } else {
            "missing"
        };
        lines.push(format!("  {name}  {state}"));
    }
    lines.push(String::new());
    lines.push(String::new());
    lines.join("\n")
}

struct ListRequest {
    detailed: bool,
    models_dir: Option<PathBuf>,
}

fn parse_list_args(args: &[OsString]) -> Result<ListRequest, String> {
    let mut detailed = false;
    let mut models_dir = None;
    let mut index = 1;
    while index < args.len() {
        let text = args[index].to_string_lossy();
        if text == "--detailed" || text == "-d" {
            detailed = true;
        } else if text == "--models-dir" || text == "-m" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(format!("missing value for {text}"));
            };
            models_dir = Some(PathBuf::from(value));
        } else if let Some(value) = text.strip_prefix("--models-dir=") {
            models_dir = Some(PathBuf::from(value));
        } else if let Some(value) = text.strip_prefix("-m") {
            if value.is_empty() || text.starts_with("--") {
                return Err(format!("unexpected argument: {text}"));
            }
            models_dir = Some(PathBuf::from(value));
        } else {
            return Err(format!("unexpected argument: {text}"));
        }
        index += 1;
    }
    Ok(ListRequest {
        detailed,
        models_dir,
    })
}

fn is_version_request(args: &[OsString]) -> bool {
    args.iter().any(|arg| arg == "--version" || arg == "-V")
}

fn is_help_request(args: &[OsString]) -> bool {
    args.iter().any(|arg| arg == "--help" || arg == "-h") || first_positional(args) == Some("help")
}

fn is_list_request(args: &[OsString]) -> bool {
    matches!(first_positional(args), Some("list" | "ls"))
}

fn first_positional(args: &[OsString]) -> Option<&str> {
    args.iter().find_map(|arg| {
        let text = arg.to_str()?;
        (!text.starts_with('-')).then_some(text)
    })
}

fn augment_model_args(args: &[OsString], install_dir: Option<&Path>) -> Vec<OsString> {
    let Some(command) = first_positional(args) else {
        return args.to_vec();
    };
    if !matches!(command, "recognize" | "r" | "batch" | "b") || is_help_request(args) {
        return args.to_vec();
    }
    let (det_model, has_models_dir) = recognition_options(args);
    let mut forwarded = args.to_vec();
    if det_model.as_deref() == Some("v6-small")
        && !has_models_dir
        && install_dir.is_some_and(small_models_present)
    {
        forwarded.push(OsString::from("--models-dir"));
        forwarded.push(install_dir.expect("checked").as_os_str().to_os_string());
    }
    forwarded
}

fn recognition_options(args: &[OsString]) -> (Option<String>, bool) {
    let mut det_model = None;
    let mut has_models_dir = false;
    let mut pending: Option<&str> = None;
    for arg in args {
        let Some(text) = arg.to_str() else {
            pending = None;
            continue;
        };
        if let Some(slot) = pending.take() {
            if slot == "det" {
                det_model = Some(text.to_string());
            } else if slot == "models" {
                has_models_dir = true;
            }
            continue;
        }
        if text == "--" {
            break;
        }
        if let Some(value) = text.strip_prefix("--det-model=") {
            det_model = Some(value.to_string());
            continue;
        }
        if text.starts_with("--models-dir=") {
            has_models_dir = true;
            continue;
        }
        if text == "--det-model" || text == "-d" {
            pending = Some("det");
            continue;
        }
        if text == "--models-dir" || text == "-m" {
            pending = Some("models");
            continue;
        }
        if let Some(value) = short_attached(text, "-d") {
            det_model = Some(value.to_string());
            continue;
        }
        if short_attached(text, "-m").is_some() {
            has_models_dir = true;
        }
    }
    (det_model, has_models_dir)
}

fn short_attached<'a>(text: &'a str, flag: &str) -> Option<&'a str> {
    let value = text.strip_prefix(flag)?;
    if value.is_empty() || text.starts_with("--") {
        None
    } else {
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter_all(input: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let mut pending = Vec::new();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        for byte in input {
            pending.push(*byte);
            let (next_stdout, next_stderr) = take_lines(&mut pending, false);
            stdout.extend(next_stdout);
            stderr.extend(next_stderr);
        }
        let (next_stdout, next_stderr) = take_lines(&mut pending, true);
        stdout.extend(next_stdout);
        stderr.extend(next_stderr);
        (stdout, stderr)
    }

    const DIAGNOSTIC: &str = "The device supports: i8sdot:0, fp16:0, i8mm: 0, sve2: 0, sme2: 0\n";

    #[test]
    fn routes_hardware_warnings_without_changing_recognized_text() {
        for warning in [
            "Can't open file:/sys/devices/system/cpu/cpufreq/schedutil/affected_cpus",
            "Can't open file:/sys/devices/system/cpu/cpufreq/policy0/cpuinfo_min_freq",
            "Can't open file:/sys/devices/system/cpu/cpufreq/policy2/cpuinfo_max_freq",
            "CPU Group: [ 2  0  3  1 ], 800000 - 2300000",
            "CPU Group: [ 12 ], 0 - 4200000",
            "Init Metal Error",
        ] {
            for body in [
                "{\"results\":[]}\n",
                "{\n  \"results\": []\n}",
                "[1] KIRI LINUX 123 (99%)\n",
            ] {
                let (stdout, stderr) =
                    filter_all(format!("{body}{warning}\r\n{DIAGNOSTIC}").as_bytes());
                assert_eq!(stdout, body.as_bytes());
                assert_eq!(stderr, format!("{warning}\r\n{DIAGNOSTIC}").as_bytes());
            }
            let body = format!(
                "{{\"text\":\"{warning}\"}}\n[1] {warning}\nCan't open file:/tmp/photo.png\n"
            );
            let (stdout, stderr) = filter_all(format!("{body}{warning}").as_bytes());
            assert_eq!(stdout, body.as_bytes());
            assert_eq!(stderr, warning.as_bytes());
        }
    }

    #[test]
    fn routes_multiple_cpu_groups_and_probe_errors_in_order() {
        let body = "{\"results\":[]}\n";
        let diagnostics = format!(
            "Can't open file:/sys/devices/system/cpu/cpufreq/schedutil/affected_cpus\n\
             CPU Group: [ 2  0  3  1 ], 800000 - 2300000\n\
             CPU Group: [ 4 ], -1 - 3000000\n{DIAGNOSTIC}"
        );
        let (stdout, stderr) = filter_all(format!("{body}{diagnostics}").as_bytes());
        assert_eq!(stdout, body.as_bytes());
        assert_eq!(stderr, diagnostics.as_bytes());
    }

    #[test]
    fn keeps_cpu_group_phrases_and_unrelated_file_errors() {
        let body = concat!(
            "[1] The device supports: i8sdot:0, fp16:0 (99%)\n",
            "CPU Group: [ workers ], 800000 - 2300000\n",
            "CPU Group: [ 2 0 ], 800000 - 2300000 MHz\n",
            "Can't open file:/sys/devices/system/cpu/cpufreq/policy0/notes\n",
            "Can't open file:/tmp/affected_cpus\n",
            "{\"text\":\"}CPU Group: [ 2 0 ], 800000 - 2300000\"}\n",
        );
        let (stdout, stderr) = filter_all(body.as_bytes());
        assert_eq!(stdout, body.as_bytes());
        assert!(stderr.is_empty());
    }

    #[test]
    fn moves_hardware_diagnostic_off_stdout_for_every_format() {
        let json = "{\n  \"results\": []\n}\n";
        let jsonl = "{\"results\":[]}\n";
        let text = "[1] KIRI LINUX 123 (99%)\n";
        for body in [json, jsonl, text] {
            let (stdout, stderr) = filter_all(format!("{body}{DIAGNOSTIC}").as_bytes());
            assert_eq!(String::from_utf8(stdout).unwrap(), body);
            assert_eq!(String::from_utf8(stderr).unwrap(), DIAGNOSTIC);
        }
    }

    #[test]
    fn peels_a_diagnostic_glued_to_json_and_keeps_real_text() {
        let glued = "{\"results\":[]}The device supports: i8sdot:0, fp16:0, i8mm: 0\n";
        let (stdout, stderr) = filter_all(glued.as_bytes());
        assert_eq!(String::from_utf8(stdout).unwrap(), "{\"results\":[]}");
        assert!(String::from_utf8(stderr)
            .unwrap()
            .starts_with("The device supports:"));

        let sentence = "The device supports: a wide Unicode range\n";
        let (stdout, stderr) = filter_all(sentence.as_bytes());
        assert_eq!(String::from_utf8(stdout).unwrap(), sentence);
        assert!(stderr.is_empty());
    }

    #[test]
    fn keeps_the_diagnostic_phrase_inside_json_text() {
        let json = "{\"text\":\"The device supports: i8sdot:0, fp16:0\"}\n";
        let (stdout, stderr) = filter_all(json.as_bytes());
        assert_eq!(String::from_utf8(stdout).unwrap(), json);
        assert!(stderr.is_empty());
    }

    #[test]
    fn v6_small_without_models_dir_uses_the_install_directory() {
        let temp = tempfile_dir();
        for name in SMALL_MODEL_FILES {
            std::fs::write(temp.join(name), b"model").unwrap();
        }
        let image = OsString::from("image.png");
        let plain = vec![OsString::from("recognize"), image.clone()];
        assert_eq!(augment_model_args(&plain, Some(&temp)), plain);

        let mut selected = vec![
            OsString::from("recognize"),
            OsString::from("--det-model"),
            OsString::from("v6-small"),
            image.clone(),
        ];
        let forwarded = augment_model_args(&selected, Some(&temp));
        assert_eq!(
            &forwarded[forwarded.len() - 2..],
            &[
                OsString::from("--models-dir"),
                temp.as_os_str().to_os_string()
            ]
        );

        selected.insert(1, OsString::from("--models-dir"));
        selected.insert(2, OsString::from("/custom"));
        assert_eq!(augment_model_args(&selected, Some(&temp)), selected);

        std::fs::remove_file(temp.join(SMALL_MODEL_FILES[0])).unwrap();
        let short = vec![OsString::from("r"), OsString::from("-dv6-small"), image];
        assert_eq!(augment_model_args(&short, Some(&temp)), short);
    }

    #[test]
    fn list_accepts_models_dir_and_detailed() {
        let parsed = parse_list_args(&[
            OsString::from("list"),
            OsString::from("--models-dir"),
            OsString::from("/models"),
            OsString::from("--detailed"),
        ])
        .unwrap();
        assert!(parsed.detailed);
        assert_eq!(parsed.models_dir.unwrap(), PathBuf::from("/models"));
        assert!(parse_list_args(&[OsString::from("ls"), OsString::from("--nope")]).is_err());
        assert!(parse_list_args(&[OsString::from("list"), OsString::from("-m")]).is_err());
    }

    #[test]
    fn finds_the_sibling_engine_and_packaged_models() {
        let previous_engine = env::var_os("KIRI_OCR_ENGINE");
        let previous_models = env::var_os("KIRI_OCR_MODELS");
        set_test_var("KIRI_OCR_ENGINE", None);
        set_test_var("KIRI_OCR_MODELS", None);
        let temp = tempfile_dir();
        let bin = temp.join("bin");
        let models = temp.join("lib/kiri/ocr-runtime");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&models).unwrap();
        std::fs::write(bin.join("kiri-ocr-engine"), b"engine").unwrap();
        for name in SMALL_MODEL_FILES {
            std::fs::write(models.join(name), b"model").unwrap();
        }
        let command = bin.join("kiri-ocr");
        assert_eq!(find_engine(&command).unwrap(), bin.join("kiri-ocr-engine"));
        assert!(same_dir(&installed_models_dir(&command).unwrap(), &models));
        let report = format_model_report("Installed with Kiri: PP-OCRv6 small", &models);
        assert!(report.contains("PP-OCRv6_small_det.mnn  present"));
        assert!(report.contains("ppocr_keys_v6_small.txt  present"));
        set_test_var("KIRI_OCR_ENGINE", previous_engine);
        set_test_var("KIRI_OCR_MODELS", previous_models);
    }

    fn set_test_var(name: &str, value: Option<OsString>) {
        // Process environment is shared by the test binary. Rust 1.87 made
        // these setters unsafe; this test restores the previous values.
        unsafe {
            match value {
                Some(value) => env::set_var(name, value),
                None => env::remove_var(name),
            }
        }
    }

    #[test]
    fn renames_upstream_branding_without_touching_other_text() {
        assert_eq!(
            rewrite_branding("Newbee OCR provides text\nUsage: newbee-ocr list\n"),
            "Kiri OCR provides text\nUsage: kiri-ocr list\n"
        );
    }

    fn tempfile_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kiri-ocr-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
