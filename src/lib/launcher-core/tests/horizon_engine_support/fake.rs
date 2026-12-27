//! Stands in for `horizon-prepare` and `horizon-client`: the tests compile it
//! with rustc and steer it with files beside it.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn main() {
    let exe = std::env::current_exe().unwrap();
    let beside = exe.parent().unwrap().to_path_buf();
    let name = exe.file_stem().unwrap().to_string_lossy().to_string();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args[0] == "--heartbeat" {
        loop {
            append(&beside.join("heartbeat"), ".");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    append(
        &beside.join(format!("{name}.calls")),
        &format!("{}\n", args.join("|")),
    );
    if args[0] == "--launch-api" {
        println!("{}", read(&beside, &format!("{name}.api")));
    } else if name == "horizon-client" {
        play(&beside);
    } else if args[0] == "--check" {
        check(&beside, &args);
    } else {
        prepare(&beside, &args);
    }
}

fn append(path: &Path, text: &str) {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

fn read(beside: &Path, name: &str) -> String {
    std::fs::read_to_string(beside.join(name)).unwrap_or_default()
}

fn value(args: &[String], option: &str) -> PathBuf {
    let at = args.iter().position(|a| a == option).unwrap();
    PathBuf::from(&args[at + 1])
}

fn play(beside: &Path) {
    let ping = std::env::var_os("HORIZON_NO_HEARTBEAT").is_none();
    std::fs::write(beside.join("ping"), ping.to_string()).unwrap();
    let mut session = String::new();
    if read(beside, "mode") != "deaf" {
        std::io::stdin().read_to_string(&mut session).unwrap();
        std::fs::write("session.json", session).unwrap();
    }
    eprint!("{}", read(beside, "stderr"));
    std::process::exit(read(beside, "exit").parse().unwrap());
}

fn check(beside: &Path, args: &[String]) {
    let done = std::fs::read_to_string(value(args, "--output").join("stamp"));
    if done.is_ok_and(|stamp| stamp == read(beside, "wants")) {
        return;
    }
    println!("the sounds missing: horizon-prepare sounds");
    std::process::exit(1);
}

fn files_under(dir: &Path, root: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_under(&path, root, found);
        } else {
            let content = std::fs::read_to_string(&path).unwrap();
            let relative = path.strip_prefix(root).unwrap().to_string_lossy();
            found.push(format!("{}={content}", relative.replace('\\', "/")));
        }
    }
}

fn prepare(beside: &Path, args: &[String]) {
    let output = value(args, "--output");
    append(&output.join("work"), "x");
    let mut libraries = Vec::new();
    let root = value(args, "--libraries-dir");
    files_under(&root, &root, &mut libraries);
    libraries.sort();
    std::fs::write(beside.join("libraries"), libraries.join("\n")).unwrap();
    let home = std::env::var("JAVA_HOME").unwrap_or_default();
    std::fs::write(beside.join("java-home"), home).unwrap();
    println!("{{\"message\": \"Exporting blocks\"}}");
    println!("{{\"fraction\": 0.400}}");
    println!("{{\"fraction\": 0.300}}");
    println!("not json");
    match read(beside, "mode").as_str() {
        "fail" => {
            println!("{{\"error\": \"no space left\"}}");
            eprintln!("error: no space left");
            std::process::exit(1);
        }
        "refuse" => {
            eprintln!("horizon-prepare: error: unrecognized argument: --x");
            std::process::exit(2);
        }
        "hang" => {
            std::process::Command::new(std::env::current_exe().unwrap())
                .arg("--heartbeat")
                .spawn()
                .unwrap();
            println!("{{\"message\": \"hanging\"}}");
            std::thread::sleep(Duration::from_secs(60));
        }
        "incomplete" => return,
        _ => {}
    }
    std::fs::write(output.join("stamp"), read(beside, "wants")).unwrap();
    println!("{{\"fraction\": 1.000}}");
}
