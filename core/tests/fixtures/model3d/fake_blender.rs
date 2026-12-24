// A stand-in for Blender used by the tests: built with rustc, it takes the arguments Lanterna gives
// Blender and does what the text of `<input>.script`, else of the input file itself, says (the file is not a real
// .blend, or it is a small one with no mesh):
//   ok <glb file>   copies that GLB to the output after <ms> milliseconds when `ok <glb> <ms>`
//   fail            prints to stderr and exits with 3
//   hang            works forever, writing a heartbeat file
//   garbage         writes bytes that are no model
//   huge            writes 3 MB and then keeps working
//   nothing         ends well and writes nothing
//   mem             takes 64 MB of memory (touched) and then keeps working
// Beside the input it leaves `<input>.seen` (the arguments and the environment it was given) and, while it
// works, `<input>.beat` (a counter that grows).
use std::io::Write;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let input = args
        .iter()
        .find(|a| !a.starts_with('-') && std::path::Path::new(a).is_file() && !a.ends_with(".py"))
        .cloned()
        .unwrap_or_default();
    let out = args.last().cloned().unwrap_or_default();
    let mut seen = String::new();
    for a in &args {
        seen.push_str(&format!("arg {a}\n"));
    }
    if let Ok(dir) = std::env::current_dir() {
        seen.push_str(&format!("cwd {}\n", dir.display()));
    }
    for (k, v) in std::env::vars() {
        if k.starts_with("BLENDER_") || k.starts_with("LANTERNA_") {
            seen.push_str(&format!("env {k}={v}\n"));
        }
    }
    let log = format!("{input}.seen");
    let mut runs = std::fs::read_to_string(&log).unwrap_or_default();
    runs.push_str(&seen);
    runs.push_str("--\n");
    let _ = std::fs::write(&log, runs);
    let text = std::fs::read_to_string(format!("{input}.script"))
        .or_else(|_| std::fs::read_to_string(&input))
        .unwrap_or_default();
    let mut words = text.split_whitespace();
    match words.next().unwrap_or("") {
        "ok" => {
            let glb = words.next().unwrap_or("");
            let wait: u64 = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
            std::thread::sleep(Duration::from_millis(wait));
            std::fs::copy(glb, &out).expect("copy");
        }
        "fail" => {
            let wait: u64 = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
            std::thread::sleep(Duration::from_millis(wait));
            eprintln!("Error: Python: Traceback: boom");
            std::process::exit(3);
        }
        "hang" => {
            let mut n = 0u64;
            loop {
                n += 1;
                let _ = std::fs::write(format!("{input}.beat"), n.to_string());
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        "garbage" => {
            std::fs::write(&out, b"this is not a model").expect("write");
        }
        "huge" => {
            let mut file = std::fs::File::create(&out).expect("create");
            let chunk = vec![0u8; 1 << 20];
            for _ in 0..3 {
                file.write_all(&chunk).expect("write");
            }
            file.flush().expect("flush");
            drop(file);
            std::thread::sleep(Duration::from_secs(60));
        }
        "mem" => {
            let mut block = vec![0u8; 64 << 20];
            for i in (0..block.len()).step_by(4096) {
                block[i] = 1;
            }
            let mut n = 0u64;
            loop {
                n += 1;
                let at = (n as usize * 4096) % block.len();
                block[at] = 2;
                let _ = std::fs::write(format!("{input}.beat"), n.to_string());
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        _ => {}
    }
}
