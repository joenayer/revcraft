//! `revcraft` CLI: Pure-Rust AI-Agent-Native Revit-Parity BIM Engine.
//! Exit codes: 0 = ok, 1 = syntax/eval/io error, 2 = bad CLI arg, 3 = strict invariant failure.

use revcraft_engine::Session;
use revcraft_formats::{export_schedule_csv, ifc, rvt_cfb};
use revcraft_lang::{GRAMMAR_GBNF, SPEC_CORE, eval_script, topic_doc};
use std::io::Read as _;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        print_help();
        return ExitCode::SUCCESS;
    }
    match args[0].as_str() {
        "eval" => cmd_eval(&args[1..]),
        "rvt-inspect" => cmd_rvt_inspect(&args[1..]),
        "ifc-import" => cmd_ifc_import(&args[1..]),
        "spec" => cmd_spec(&args[1..]),
        "version" | "--version" | "-V" => {
            println!("revcraft {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "help" | "--help" | "-h" => {
            print_help();
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("unknown subcommand: {other}");
            ExitCode::from(2)
        }
    }
}

fn print_help() {
    println!(
        "revcraft {} — Pure-Rust AI-Agent-Native Revit-Parity BIM Engine

USAGE:
  revcraft eval [OPTIONS] [SCRIPT.rcp]
  revcraft rvt-inspect <FILE.rvt|.rfa> [--json]
  revcraft ifc-import <FILE.ifc> [--out model.glb]
  revcraft spec [--gbnf | --topic <arch|struct|mep|families|views|formats|invariants>]
  revcraft version

EVAL OPTIONS:
  --strict / --no-strict   Enforce watertightness & BIM invariants (default: --strict)
  --out, -o <PATHS>        Comma-separated outputs (.ifc,.glb,.obj,.dxf,.svg,.png,.csv,.json)
  --draw <FILE.svg>        Export 2D architectural floor plan SVG
  --render <FILE.png>      Export headless 3D PNG render
  --view <iso|top|front|right>  3D render camera view (default: iso)
  --size <PX>              3D PNG resolution (default: 512)
  --level <NAME>           Filter 2D SVG/DXF export to one level
  --schedule <KIND>        Print schedule CSV (walls|doors|windows|rooms|mep|boq)
  --select <QUERY>         Run semantic selector (level:L1, category:Walls, hosted_on:W1)
  --root <DIR>             Confine file I/O to sandbox root (repeatable)
  --json                   Emit structured JSON observation",
        env!("CARGO_PKG_VERSION")
    );
}

fn cmd_eval(args: &[String]) -> ExitCode {
    let mut strict = true;
    let mut json_out = false;
    let mut outputs: Vec<PathBuf> = Vec::new();
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut view = "iso".to_string();
    let mut size: u32 = 512;
    let mut level_filter: Option<String> = None;
    let mut schedule_kind: Option<String> = None;
    let mut select_query: Option<String> = None;
    let mut script_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--strict" => strict = true,
            "--no-strict" => strict = false,
            "--json" => json_out = true,
            "--out" | "-o" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("missing value for --out");
                    return ExitCode::from(2);
                };
                for part in val.split(',') {
                    if !part.trim().is_empty() {
                        outputs.push(PathBuf::from(part.trim()));
                    }
                }
            }
            "--draw" | "--render" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("missing path for {}", args[i - 1]);
                    return ExitCode::from(2);
                };
                outputs.push(PathBuf::from(val));
            }
            "--view" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    view = v.clone();
                } else {
                    return ExitCode::from(2);
                }
            }
            "--size" => {
                i += 1;
                let Some(v) = args.get(i).and_then(|s| s.parse::<u32>().ok()) else {
                    eprintln!("invalid --size");
                    return ExitCode::from(2);
                };
                size = v;
            }
            "--level" => {
                i += 1;
                level_filter = args.get(i).cloned();
            }
            "--schedule" => {
                i += 1;
                schedule_kind = args.get(i).cloned();
            }
            "--select" => {
                i += 1;
                select_query = args.get(i).cloned();
            }
            "--root" => {
                i += 1;
                if let Some(r) = args.get(i) {
                    roots.push(PathBuf::from(r));
                } else {
                    return ExitCode::from(2);
                }
            }
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            path => {
                script_path = Some(PathBuf::from(path));
            }
        }
        i += 1;
    }

    let script = match script_path {
        Some(p) => match std::fs::read_to_string(&p) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("failed to read {}: {e}", p.display());
                return ExitCode::from(1);
            }
        },
        None => {
            let mut buf = String::new();
            if let Err(e) = std::io::stdin().read_to_string(&mut buf) {
                eprintln!("failed to read stdin: {e}");
                return ExitCode::from(1);
            }
            buf
        }
    };

    let mut session = Session::new();
    let obs = match eval_script(&mut session, &script, strict) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("eval error: {e}");
            return ExitCode::from(1);
        }
    };

    if strict && !obs.ok {
        if json_out {
            println!("{}", serde_json::to_string_pretty(&obs).unwrap_or_default());
        } else {
            eprintln!("{}", obs.text);
        }
        return ExitCode::from(3);
    }

    for out_path in &outputs {
        if let Err(e) = session.export_to_path(out_path, &roots, level_filter.as_deref(), size, &view) {
            eprintln!("export {} failed: {e}", out_path.display());
            return ExitCode::from(1);
        }
    }

    if json_out {
        println!("{}", serde_json::to_string_pretty(&obs).unwrap_or_default());
    } else {
        println!("{}", obs.text);
    }

    if let Some(kind) = schedule_kind {
        print!("{}", export_schedule_csv(session.model(), &kind));
    }
    if let Some(q) = select_query {
        let hits = session.select(&q);
        println!("select({q}): {}", hits.join(", "));
    }

    ExitCode::SUCCESS
}

fn cmd_rvt_inspect(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("usage: revcraft rvt-inspect <file.rvt|.rfa> [--json]");
        return ExitCode::from(2);
    };
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("failed to read {path}: {e}");
            return ExitCode::from(1);
        }
    };
    match rvt_cfb::inspect_rvt_bytes(&bytes) {
        Ok(info) => {
            println!("{}", serde_json::to_string_pretty(&info).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rvt-inspect error: {e}");
            ExitCode::from(1)
        }
    }
}

fn cmd_ifc_import(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("usage: revcraft ifc-import <file.ifc> [--out model.glb]");
        return ExitCode::from(2);
    };
    let text = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("failed to read {path}: {e}");
            return ExitCode::from(1);
        }
    };
    let model = ifc::import_ifc4(&text);
    println!(
        "Imported IFC project=\"{}\" levels={} walls={}",
        model.project_name,
        model.levels.len(),
        model.walls.len()
    );
    ExitCode::SUCCESS
}

fn cmd_spec(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "--gbnf") {
        print!("{GRAMMAR_GBNF}");
        return ExitCode::SUCCESS;
    }
    if let Some(pos) = args.iter().position(|a| a == "--topic")
        && let Some(topic) = args.get(pos + 1)
    {
        println!("{}", topic_doc(topic));
        return ExitCode::SUCCESS;
    }
    println!("{SPEC_CORE}");
    ExitCode::SUCCESS
}
