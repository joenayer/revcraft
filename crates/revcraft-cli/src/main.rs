//! `revcraft` CLI: Pure-Rust AI-Agent-Native Revit-Parity BIM Engine.
//! Exit codes: 0 = ok, 1 = syntax/eval/io error, 2 = bad CLI arg, 3 = strict invariant / code-check failure.

use revcraft_bim::analysis::{
    check_building_code, code_report_to_sarif, compute_qto, qto_to_csv, qto_to_markdown,
};
use revcraft_bim::bbs::{RoundingMode, bbs_to_csv, bbs_to_markdown, generate_bbs_for_model};
use revcraft_bim::bem::{EnvelopePreset, analyze_model_bem, bem_report_to_markdown};
use revcraft_bim::mep_network::{analyze_model_mep, mep_report_to_markdown};
use revcraft_bim::schedule4d::{schedule_report_to_markdown, synthesize_schedule_from_model};
use revcraft_bim::structural_code::{
    DesignCode, check_model_structural_codes, structural_report_to_markdown,
};
use revcraft_engine::Session;
use revcraft_engine::crdt::{CrdtBimDoc, read_git_workset_refs, write_git_workset_ref};
use revcraft_engine::diff::{diff_models, diff_to_markdown};
use revcraft_formats::fea::{FeaLoadOptions, fea_report_to_markdown, solve_saf_fea};
use revcraft_formats::pdf::ViewPreset;
use revcraft_formats::pointcloud::{
    RansacOptions, analyze_point_cloud, parse_ascii_xyz_pts, parse_las, scan_report_to_markdown,
};
use revcraft_formats::{export_schedule_csv, glb, ifc, pdf, rvt_cfb, saf, saf_xlsx, svg};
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
        "diff" => cmd_diff(&args[1..]),
        "check" => cmd_check(&args[1..]),
        "qto" => cmd_qto(&args[1..]),
        "bbs" => cmd_bbs(&args[1..]),
        "design" => cmd_design(&args[1..]),
        "fea" => cmd_fea(&args[1..]),
        "mep" => cmd_mep(&args[1..]),
        "schedule" => cmd_schedule(&args[1..]),
        "bem" => cmd_bem(&args[1..]),
        "scan" => cmd_scan(&args[1..]),
        "saf" => cmd_saf(&args[1..]),
        "workset" => cmd_workset(&args[1..]),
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
  revcraft diff <BASE.rcp|.ifc> <TARGET.rcp|.ifc> [--json]
  revcraft check <SCRIPT.rcp|.ifc> [--format text|json|sarif] [--strict-metric]
  revcraft qto <SCRIPT.rcp|.ifc> [--format md|csv|json] [--cci <FLOAT>]
  revcraft bbs <SCRIPT.rcp|.ifc> [--format md|csv|json] [--rounding ceil25|nearest25] [--strict-bs8666]
  revcraft design <SCRIPT.rcp|.ifc> [--code ec2|aci318|both] [--format md|json]
  revcraft fea <SCRIPT.rcp|.ifc> [--udl-kn-m 25] [--slab-kpa 0] [--self-weight 1.35] [--p-delta] [--modes N] [--lateral-x-kn 0] [--drift-limit 0.02] [--snap-tol-mm 25] [--support fixed|hinged] [--format md|json]
  revcraft mep <SCRIPT.rcp|.ifc> [--reservoir-head-m 40] [--friction-pa-m 0.8] [--format md|json]
  revcraft schedule <SCRIPT.rcp|.ifc> [--cci 1.0] [--ifc <OUT_4D.ifc>] [--format md|json]
  revcraft bem <SCRIPT.rcp|.ifc> [--preset nycecc2020|ashrae901] [--strict] [--format md|json]
  revcraft scan <CLOUD.las|.xyz|.pts> [--voxel-m 0.05] [--max-planes 12] [--dist-tol-m 0.02] [--out-rcp <OUT.rcp>] [--format md|json]
  revcraft saf <SCRIPT.rcp|.ifc> [--format json|md|csv] [--snap-tol-mm 10] [--support fixed|hinged] [--xlsx <FILE.xlsx>] [--out <DIR>]
  revcraft workset <claim|relinquish|status|sync|compact> [--peer <NAME>] [--workset <NAME>] [--repo <DIR>]
  revcraft rvt-inspect <FILE.rvt|.rfa> [--json]
  revcraft ifc-import <FILE.ifc> [--out model.glb|sheet.pdf|plan.svg]
  revcraft spec [--gbnf | --topic <arch|struct|mep|families|views|formats|invariants>]
  revcraft version

EVAL OPTIONS:
  --strict / --no-strict   Enforce watertightness & BIM invariants (default: --strict)
  --out, -o <PATHS>        Comma-separated outputs (.ifc,.glb,.obj,.dxf,.svg,.pdf,.png,.csv,.json)
  --draw <FILE.svg>        Export 2D architectural floor plan SVG
  --sheet <ANSI-D|ARCH-D|A1|A3>  Vector PDF 1.7 sheet size (default: ARCH-D)
  --section <north|south|east|west|section-aa>  Analytic HLR section/elevation PDF view
  --hidden-lines           Draw occluded edges as dashed lines in HLR PDF views
  --render <FILE.png>      Export headless 3D PNG render
  --view <iso|top|front|right>  3D render camera view (default: iso)
  --size <PX>              3D PNG resolution (default: 512)
  --level <NAME>           Filter 2D SVG/PDF/DXF export to one level
  --schedule <KIND>        Print schedule CSV (walls|doors|windows|rooms|mep|boq)
  --select <QUERY>         Run semantic selector (level:L1, category:Walls, hosted_on:W1)
  --root <DIR>             Confine file I/O to sandbox root (repeatable)
  --json                   Emit structured JSON observation",
        env!("CARGO_PKG_VERSION")
    );
}

fn load_model_from_path(path: &PathBuf) -> Result<revcraft_bim::BimModel, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "ifc" {
        Ok(ifc::import_ifc4(&text))
    } else {
        let mut session = Session::new();
        eval_script(&mut session, &text, false).map_err(|e| format!("eval error: {e}"))?;
        Ok(session.model().clone())
    }
}

fn cmd_eval(args: &[String]) -> ExitCode {
    let mut strict = true;
    let mut json_out = false;
    let mut outputs: Vec<PathBuf> = Vec::new();
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut view = "iso".to_string();
    let mut sheet = "arch-d".to_string();
    let mut section: Option<ViewPreset> = None;
    let mut show_hidden = false;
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
            "--sheet" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("missing value for --sheet");
                    return ExitCode::from(2);
                };
                sheet = v.clone();
            }
            "--section" => {
                i += 1;
                let Some(v) = args.get(i).and_then(|s| ViewPreset::parse(s)) else {
                    eprintln!("invalid --section (expected north|south|east|west|section-aa)");
                    return ExitCode::from(2);
                };
                section = Some(v);
            }
            "--hidden-lines" => show_hidden = true,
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
        if let Err(e) = session.export_to_path_full(
            out_path,
            &roots,
            level_filter.as_deref(),
            size,
            &view,
            &sheet,
            section,
            show_hidden,
        ) {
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

fn cmd_bbs(args: &[String]) -> ExitCode {
    let mut format = "md".to_string();
    let mut rounding = RoundingMode::Ceil25;
    let mut strict_bs8666 = true;
    let mut path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" | "-f" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("missing value for --format");
                    return ExitCode::from(2);
                };
                format = v.to_ascii_lowercase();
            }
            "--rounding" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("missing value for --rounding");
                    return ExitCode::from(2);
                };
                rounding = RoundingMode::parse(v);
            }
            "--strict-bs8666" => strict_bs8666 = true,
            "--no-strict-bs8666" => strict_bs8666 = false,
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            p => path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!("usage: revcraft bbs <SCRIPT.rcp|.ifc> [--format md|csv|json]");
        return ExitCode::from(2);
    };
    let model = match load_model_from_path(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let sched = generate_bbs_for_model(&model, rounding, strict_bs8666);
    match format.as_str() {
        "csv" => print!("{}", bbs_to_csv(&sched)),
        "json" => println!(
            "{}",
            serde_json::to_string_pretty(&sched).unwrap_or_default()
        ),
        _ => print!("{}", bbs_to_markdown(&sched)),
    }
    ExitCode::SUCCESS
}

fn cmd_saf(args: &[String]) -> ExitCode {
    let mut format = "md".to_string();
    let mut snap_tol_mm = 10.0_f64;
    let mut support = "fixed".to_string();
    let mut out_dir: Option<PathBuf> = None;
    let mut xlsx_path: Option<PathBuf> = None;
    let mut path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" | "-f" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    format = v.to_ascii_lowercase();
                } else {
                    return ExitCode::from(2);
                }
            }
            "--snap-tol-mm" => {
                i += 1;
                if let Some(v) = args.get(i).and_then(|s| s.parse::<f64>().ok()) {
                    snap_tol_mm = v;
                } else {
                    return ExitCode::from(2);
                }
            }
            "--support" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    support = v.clone();
                } else {
                    return ExitCode::from(2);
                }
            }
            "--out" | "-o" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    out_dir = Some(PathBuf::from(v));
                } else {
                    return ExitCode::from(2);
                }
            }
            "--xlsx" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    xlsx_path = Some(PathBuf::from(v));
                } else {
                    return ExitCode::from(2);
                }
            }
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            p => path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!("usage: revcraft saf <SCRIPT.rcp|.ifc> [--format json|md|csv] [--out <DIR>]");
        return ExitCode::from(2);
    };
    let model = match load_model_from_path(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let saf_model = saf::extract_saf_model(&model, snap_tol_mm * 1e-3, &support);
    if let Some(xp) = xlsx_path {
        let bytes = saf_xlsx::export_saf_xlsx(&saf_model);
        if let Some(parent) = xp.parent()
            && !parent.as_os_str().is_empty()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            eprintln!("mkdir {} failed: {e}", parent.display());
            return ExitCode::from(1);
        }
        if let Err(e) = std::fs::write(&xp, &bytes) {
            eprintln!("write {} failed: {e}", xp.display());
            return ExitCode::from(1);
        }
        println!(
            "SAF XLSX written to {} ({} bytes)",
            xp.display(),
            bytes.len()
        );
        if out_dir.is_none() {
            return ExitCode::SUCCESS;
        }
    }
    if let Some(dir) = out_dir {
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("mkdir {} failed: {e}", dir.display());
            return ExitCode::from(1);
        }
        if let Err(e) = std::fs::write(
            dir.join("saf_model.xlsx"),
            saf_xlsx::export_saf_xlsx(&saf_model),
        ) {
            eprintln!("write saf_model.xlsx failed: {e}");
            return ExitCode::from(1);
        }
        if let Err(e) = std::fs::write(
            dir.join("saf_model.json"),
            serde_json::to_string_pretty(&saf_model).unwrap_or_default(),
        ) {
            eprintln!("write saf_model.json failed: {e}");
            return ExitCode::from(1);
        }
        if let Err(e) = std::fs::write(dir.join("SAF_SUMMARY.md"), saf::saf_to_markdown(&saf_model))
        {
            eprintln!("write SAF_SUMMARY.md failed: {e}");
            return ExitCode::from(1);
        }
        let csv_dir = dir.join("csv");
        if let Err(e) = std::fs::create_dir_all(&csv_dir) {
            eprintln!("mkdir {} failed: {e}", csv_dir.display());
            return ExitCode::from(1);
        }
        for (fname, content) in saf::saf_to_csv_bundle(&saf_model) {
            if let Err(e) = std::fs::write(csv_dir.join(&fname), content) {
                eprintln!("write {fname} failed: {e}");
                return ExitCode::from(1);
            }
        }
        println!("SAF bundle written to {}", dir.display());
        return ExitCode::SUCCESS;
    }
    match format.as_str() {
        "json" => println!(
            "{}",
            serde_json::to_string_pretty(&saf_model).unwrap_or_default()
        ),
        "csv" => {
            for (name, csv) in saf::saf_to_csv_bundle(&saf_model) {
                println!("=== {name} ===\n{csv}");
            }
        }
        _ => print!("{}", saf::saf_to_markdown(&saf_model)),
    }
    ExitCode::SUCCESS
}

fn cmd_workset(args: &[String]) -> ExitCode {
    let Some(action) = args.first().map(String::as_str) else {
        eprintln!(
            "usage: revcraft workset <claim|relinquish|status|sync|compact> [--peer <NAME>] [--workset <NAME>] [--repo <DIR>]"
        );
        return ExitCode::from(2);
    };
    let mut peer = "local".to_string();
    let mut workset = "Architecture".to_string();
    let mut repo = PathBuf::from(".");
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--peer" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("missing value for --peer");
                    return ExitCode::from(2);
                };
                peer = v.clone();
            }
            "--workset" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("missing value for --workset");
                    return ExitCode::from(2);
                };
                workset = v.clone();
            }
            "--repo" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("missing value for --repo");
                    return ExitCode::from(2);
                };
                repo = PathBuf::from(v);
            }
            other => {
                eprintln!("unknown argument for workset: {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);

    let refs = match read_git_workset_refs(&repo) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("workset read failed: {e}");
            return ExitCode::from(1);
        }
    };
    let mut merged = CrdtBimDoc::new(&peer, now_ms);
    let mut total_conflicts = 0usize;
    for (_, remote) in &refs {
        let rep = merged.merge(remote, now_ms);
        total_conflicts += rep.conflicts.len();
    }
    match action {
        "status" => {
            println!(
                "CRDT Worksets: peers={} active_elements={} conflicts={}",
                refs.len(),
                merged.active_elements().len(),
                total_conflicts
            );
            for (ws, entry) in &merged.workset_claims {
                println!("- {ws}: {}", entry.value.as_deref().unwrap_or("unclaimed"));
            }
            ExitCode::SUCCESS
        }
        "claim" => {
            merged.claim_workset(&workset, now_ms);
            match write_git_workset_ref(&repo, &merged) {
                Ok(oid) => {
                    println!("claimed workset '{workset}' as '{peer}' (ref blob {oid})");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("claim failed: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "relinquish" => {
            merged.relinquish_workset(&workset, now_ms);
            match write_git_workset_ref(&repo, &merged) {
                Ok(oid) => {
                    println!("relinquished workset '{workset}' as '{peer}' (ref blob {oid})");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("relinquish failed: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "sync" => match write_git_workset_ref(&repo, &merged) {
            Ok(oid) => {
                println!(
                    "synced peer '{peer}' across {} peer refs (active={}, conflicts={}, blob={oid})",
                    refs.len(),
                    merged.active_elements().len(),
                    total_conflicts
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("sync failed: {e}");
                ExitCode::from(1)
            }
        },
        "compact" => {
            let active_peers: Vec<&str> = refs
                .iter()
                .map(|(_, doc)| doc.clock.peer.as_str())
                .collect();
            let pruned = merged.compact_stable_tombstones(&active_peers);
            match write_git_workset_ref(&repo, &merged) {
                Ok(oid) => {
                    println!(
                        "compacted peer '{peer}': pruned={pruned} stable tombstones (active={}, blob={oid})",
                        merged.active_elements().len(),
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("compact failed: {e}");
                    ExitCode::from(1)
                }
            }
        }
        other => {
            eprintln!("unknown workset action: {other}");
            ExitCode::from(2)
        }
    }
}

fn cmd_design(args: &[String]) -> ExitCode {
    let mut format = "md".to_string();
    let mut code = DesignCode::Both;
    let mut path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" | "-f" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    format = v.to_ascii_lowercase();
                } else {
                    return ExitCode::from(2);
                }
            }
            "--code" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    code = DesignCode::parse(v);
                } else {
                    return ExitCode::from(2);
                }
            }
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            p => path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!(
            "usage: revcraft design <SCRIPT.rcp|.ifc> [--code ec2|aci318|both] [--format md|json]"
        );
        return ExitCode::from(2);
    };
    let model = match load_model_from_path(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let report = check_model_structural_codes(&model, code);
    if format == "json" {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        print!("{}", structural_report_to_markdown(&report));
    }
    if report.total_fail == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(3)
    }
}

fn cmd_diff(args: &[String]) -> ExitCode {
    let mut json_out = false;
    let mut paths: Vec<PathBuf> = Vec::new();
    for a in args {
        match a.as_str() {
            "--json" => json_out = true,
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            p => paths.push(PathBuf::from(p)),
        }
    }
    if paths.len() != 2 {
        eprintln!("usage: revcraft diff <BASE.rcp|.ifc> <TARGET.rcp|.ifc> [--json]");
        return ExitCode::from(2);
    }
    let base = match load_model_from_path(&paths[0]) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let target = match load_model_from_path(&paths[1]) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let diff = diff_models(&base, &target);
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&diff).unwrap_or_default()
        );
    } else {
        print!("{}", diff_to_markdown(&diff));
    }
    ExitCode::SUCCESS
}

fn cmd_check(args: &[String]) -> ExitCode {
    let mut format = "text".to_string();
    let mut strict_metric = false;
    let mut path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" => {
                i += 1;
                let Some(f) = args.get(i) else {
                    eprintln!("missing value for --format");
                    return ExitCode::from(2);
                };
                format = f.to_ascii_lowercase();
            }
            "--strict-metric" => strict_metric = true,
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            p => path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!(
            "usage: revcraft check <SCRIPT.rcp|.ifc> [--format text|json|sarif] [--strict-metric]"
        );
        return ExitCode::from(2);
    };
    let model = match load_model_from_path(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let report = check_building_code(&model, strict_metric);
    match format.as_str() {
        "sarif" => {
            let sarif = code_report_to_sarif(&report);
            println!(
                "{}",
                serde_json::to_string_pretty(&sarif).unwrap_or_default()
            );
        }
        "json" => {
            println!(
                "{}",
                serde_json::to_string_pretty(&report).unwrap_or_default()
            );
        }
        _ => {
            println!(
                "IBC 2024 / ADA 2010 Compliance: {} passed, {} errors, {} warnings ({} checks evaluated)",
                report.passed_count,
                report.failed_errors,
                report.warnings,
                report.findings.len()
            );
            for f in report.findings.iter().filter(|f| !f.passed) {
                println!(
                    "- [{:?}] {} ({}) [{}]: {}",
                    f.severity, f.rule_id, f.element, f.code_ref, f.message
                );
            }
        }
    }
    if report.failed_errors > 0 {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    }
}

fn cmd_qto(args: &[String]) -> ExitCode {
    let mut format = "md".to_string();
    let mut cci: f64 = 1.0;
    let mut path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" => {
                i += 1;
                let Some(f) = args.get(i) else {
                    eprintln!("missing value for --format");
                    return ExitCode::from(2);
                };
                format = f.to_ascii_lowercase();
            }
            "--cci" => {
                i += 1;
                let Some(v) = args.get(i).and_then(|s| s.parse::<f64>().ok()) else {
                    eprintln!("invalid --cci multiplier");
                    return ExitCode::from(2);
                };
                cci = v;
            }
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            p => path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!("usage: revcraft qto <SCRIPT.rcp|.ifc> [--format md|csv|json] [--cci <FLOAT>]");
        return ExitCode::from(2);
    };
    let model = match load_model_from_path(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let qto = compute_qto(&model, cci);
    match format.as_str() {
        "csv" => print!("{}", qto_to_csv(&qto)),
        "json" => println!("{}", serde_json::to_string_pretty(&qto).unwrap_or_default()),
        _ => print!("{}", qto_to_markdown(&qto)),
    }
    ExitCode::SUCCESS
}

fn cmd_fea(args: &[String]) -> ExitCode {
    let mut format = "md".to_string();
    let mut udl_kn_m: f64 = 25.0;
    let mut slab_kpa: f64 = 0.0;
    let mut self_weight: f64 = 1.35;
    let mut p_delta = false;
    let mut modal_modes: usize = 0;
    let mut lateral_x_kn: f64 = 0.0;
    let mut drift_limit: f64 = 0.020;
    let mut snap_tol_mm: f64 = 25.0;
    let mut support = "fixed".to_string();
    let mut path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" => {
                i += 1;
                let Some(f) = args.get(i) else {
                    eprintln!("missing value for --format");
                    return ExitCode::from(2);
                };
                let f_low = f.to_ascii_lowercase();
                if !matches!(f_low.as_str(), "md" | "json") {
                    eprintln!("invalid --format value '{f}': expected 'md' or 'json'");
                    return ExitCode::from(2);
                }
                format = f_low;
            }
            "--udl-kn-m" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                else {
                    eprintln!("invalid --udl-kn-m value");
                    return ExitCode::from(2);
                };
                udl_kn_m = v;
            }
            "--slab-kpa" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v >= 0.0)
                else {
                    eprintln!("invalid --slab-kpa value");
                    return ExitCode::from(2);
                };
                slab_kpa = v;
            }
            "--self-weight" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v >= 0.0)
                else {
                    eprintln!("invalid --self-weight value");
                    return ExitCode::from(2);
                };
                self_weight = v;
            }
            "--p-delta" => p_delta = true,
            "--modes" => {
                i += 1;
                let Some(v) = args.get(i).and_then(|s| s.parse::<usize>().ok()) else {
                    eprintln!("invalid --modes value");
                    return ExitCode::from(2);
                };
                modal_modes = v;
            }
            "--lateral-x-kn" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                else {
                    eprintln!("invalid --lateral-x-kn value");
                    return ExitCode::from(2);
                };
                lateral_x_kn = v;
            }
            "--drift-limit" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0)
                else {
                    eprintln!("invalid --drift-limit value");
                    return ExitCode::from(2);
                };
                drift_limit = v;
            }
            "--snap-tol-mm" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v >= 0.0)
                else {
                    eprintln!("invalid --snap-tol-mm value");
                    return ExitCode::from(2);
                };
                snap_tol_mm = v;
            }
            "--support" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("missing value for --support");
                    return ExitCode::from(2);
                };
                let s_low = v.to_ascii_lowercase();
                if !matches!(s_low.as_str(), "fixed" | "hinged") {
                    eprintln!("invalid --support value '{v}': expected 'fixed' or 'hinged'");
                    return ExitCode::from(2);
                }
                support = s_low;
            }
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            p => path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!(
            "usage: revcraft fea <SCRIPT.rcp|.ifc> [--udl-kn-m 25] [--slab-kpa 0] [--self-weight 1.35] [--p-delta] [--modes N] [--lateral-x-kn 0] [--drift-limit 0.02] [--snap-tol-mm 25] [--support fixed|hinged] [--format md|json]"
        );
        return ExitCode::from(2);
    };
    let model = match load_model_from_path(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let saf_model = saf::extract_saf_model(&model, snap_tol_mm * 1e-3, &support);
    if saf_model.point_supports.is_empty() {
        eprintln!(
            "warning: SAF model extracted 0 point supports (check column/foundation connectivity or --snap-tol-mm)"
        );
    }
    let opts = FeaLoadOptions {
        beam_udl_kn_m: udl_kn_m,
        slab_pressure_kpa: slab_kpa,
        self_weight_factor: self_weight,
        p_delta,
        modal_modes,
        lateral_x_kn,
        story_drift_limit: drift_limit,
        ..FeaLoadOptions::default()
    };
    let rep = match solve_saf_fea(&saf_model, &opts) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("fea solve error: {e}");
            return ExitCode::from(1);
        }
    };
    match format.as_str() {
        "json" => println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default()),
        _ => print!("{}", fea_report_to_markdown(&rep)),
    }
    let has_code_fail = rep
        .members
        .iter()
        .any(|m| m.ec2_rebar.status == "FAIL" || m.aci318_rebar.status == "FAIL")
        || rep.story_drifts.iter().any(|s| s.status == "FAIL")
        || rep.p_delta.as_ref().is_some_and(|pd| !pd.converged);
    if has_code_fail {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    }
}

fn cmd_mep(args: &[String]) -> ExitCode {
    let mut format = "md".to_string();
    let mut reservoir_head_m: f64 = 40.0;
    let mut friction_pa_m: f64 = 0.8;
    let mut path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" | "-f" => {
                i += 1;
                let Some(f) = args.get(i) else {
                    eprintln!("missing value for --format");
                    return ExitCode::from(2);
                };
                let f_low = f.to_ascii_lowercase();
                if !matches!(f_low.as_str(), "md" | "json") {
                    eprintln!("invalid --format value '{f}': expected 'md' or 'json'");
                    return ExitCode::from(2);
                }
                format = f_low;
            }
            "--reservoir-head-m" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                else {
                    eprintln!("invalid --reservoir-head-m value");
                    return ExitCode::from(2);
                };
                reservoir_head_m = v;
            }
            "--friction-pa-m" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0)
                else {
                    eprintln!("invalid --friction-pa-m value");
                    return ExitCode::from(2);
                };
                friction_pa_m = v;
            }
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            p => path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!(
            "usage: revcraft mep <SCRIPT.rcp|.ifc> [--reservoir-head-m 40] [--friction-pa-m 0.8] [--format md|json]"
        );
        return ExitCode::from(2);
    };
    let model = match load_model_from_path(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let bundle = match analyze_model_mep(&model, reservoir_head_m, friction_pa_m) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("mep solve error: {e}");
            return ExitCode::from(1);
        }
    };
    match format.as_str() {
        "json" => println!(
            "{}",
            serde_json::to_string_pretty(&bundle).unwrap_or_default()
        ),
        _ => print!("{}", mep_report_to_markdown(&bundle)),
    }
    ExitCode::SUCCESS
}

fn cmd_schedule(args: &[String]) -> ExitCode {
    let mut format = "md".to_string();
    let mut cci: f64 = 1.0;
    let mut ifc_out: Option<PathBuf> = None;
    let mut path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" | "-f" => {
                i += 1;
                let Some(f) = args.get(i) else {
                    eprintln!("missing value for --format");
                    return ExitCode::from(2);
                };
                let f_low = f.to_ascii_lowercase();
                if !matches!(f_low.as_str(), "md" | "json") {
                    eprintln!("invalid --format value '{f}': expected 'md' or 'json'");
                    return ExitCode::from(2);
                }
                format = f_low;
            }
            "--cci" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0)
                else {
                    eprintln!("invalid --cci value: expected finite positive number");
                    return ExitCode::from(2);
                };
                cci = v;
            }
            "--ifc" => {
                i += 1;
                let Some(p) = args.get(i) else {
                    eprintln!("missing path for --ifc");
                    return ExitCode::from(2);
                };
                ifc_out = Some(PathBuf::from(p));
            }
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            p => path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!(
            "usage: revcraft schedule <SCRIPT.rcp|.ifc> [--cci 1.0] [--ifc <OUT_4D.ifc>] [--format md|json]"
        );
        return ExitCode::from(2);
    };
    let model = match load_model_from_path(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let rep = match synthesize_schedule_from_model(&model, cci) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("schedule error: {e}");
            return ExitCode::from(1);
        }
    };
    if let Some(out_p) = ifc_out {
        let step = ifc::export_ifc4_with_schedule(&model, Some(&rep));
        if let Err(e) = std::fs::write(&out_p, step.as_bytes()) {
            eprintln!("failed to write {}: {e}", out_p.display());
            return ExitCode::from(1);
        }
    }
    match format.as_str() {
        "json" => println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default()),
        _ => print!("{}", schedule_report_to_markdown(&rep)),
    }
    ExitCode::SUCCESS
}

fn cmd_bem(args: &[String]) -> ExitCode {
    let mut format = "md".to_string();
    let mut preset = EnvelopePreset::Nycecc2020Zone4A;
    let mut strict = false;
    let mut path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" | "-f" => {
                i += 1;
                let Some(f) = args.get(i) else {
                    eprintln!("missing value for --format");
                    return ExitCode::from(2);
                };
                let f_low = f.to_ascii_lowercase();
                if !matches!(f_low.as_str(), "md" | "json") {
                    eprintln!("invalid --format value '{f}': expected 'md' or 'json'");
                    return ExitCode::from(2);
                }
                format = f_low;
            }
            "--preset" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("missing value for --preset");
                    return ExitCode::from(2);
                };
                match v.to_ascii_lowercase().as_str() {
                    "nycecc2020" | "nycecc" => preset = EnvelopePreset::Nycecc2020Zone4A,
                    "ashrae901" | "ashrae" => preset = EnvelopePreset::Ashrae901Zone4A,
                    other => {
                        eprintln!(
                            "invalid --preset '{other}': expected 'nycecc2020' or 'ashrae901'"
                        );
                        return ExitCode::from(2);
                    }
                }
            }
            "--strict" => strict = true,
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            p => path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!(
            "usage: revcraft bem <SCRIPT.rcp|.ifc> [--preset nycecc2020|ashrae901] [--strict] [--format md|json]"
        );
        return ExitCode::from(2);
    };
    let model = match load_model_from_path(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let rep = analyze_model_bem(&model, preset);
    match format.as_str() {
        "json" => println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default()),
        _ => print!("{}", bem_report_to_markdown(&rep)),
    }
    if strict && !rep.envelope.all_pass {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    }
}

fn cmd_scan(args: &[String]) -> ExitCode {
    let mut format = "md".to_string();
    let mut voxel_m: f64 = 0.05;
    let mut max_planes: usize = 12;
    let mut dist_tol_m: f64 = 0.02;
    let mut out_rcp: Option<PathBuf> = None;
    let mut path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" | "-f" => {
                i += 1;
                let Some(f) = args.get(i) else {
                    eprintln!("missing value for --format");
                    return ExitCode::from(2);
                };
                let f_low = f.to_ascii_lowercase();
                if !matches!(f_low.as_str(), "md" | "json") {
                    eprintln!("invalid --format value '{f}': expected 'md' or 'json'");
                    return ExitCode::from(2);
                }
                format = f_low;
            }
            "--voxel-m" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0)
                else {
                    eprintln!("invalid --voxel-m value: expected finite positive number");
                    return ExitCode::from(2);
                };
                voxel_m = v;
            }
            "--max-planes" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|v| *v >= 1 && *v <= 64)
                else {
                    eprintln!("invalid --max-planes value: expected integer 1..=64");
                    return ExitCode::from(2);
                };
                max_planes = v;
            }
            "--dist-tol-m" => {
                i += 1;
                let Some(v) = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0)
                else {
                    eprintln!("invalid --dist-tol-m value: expected finite positive number");
                    return ExitCode::from(2);
                };
                dist_tol_m = v;
            }
            "--out-rcp" => {
                i += 1;
                let Some(p) = args.get(i) else {
                    eprintln!("missing path for --out-rcp");
                    return ExitCode::from(2);
                };
                out_rcp = Some(PathBuf::from(p));
            }
            flag if flag.starts_with('-') => {
                eprintln!("unknown flag: {flag}");
                return ExitCode::from(2);
            }
            p => path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!(
            "usage: revcraft scan <CLOUD.las|.xyz|.pts> [--voxel-m 0.05] [--max-planes 12] [--dist-tol-m 0.02] [--out-rcp <OUT.rcp>] [--format md|json]"
        );
        return ExitCode::from(2);
    };
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let cloud = if ext == "las" {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("failed to read {}: {e}", path.display());
                return ExitCode::from(1);
            }
        };
        match parse_las(&bytes) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("LAS parse error: {e}");
                return ExitCode::from(1);
            }
        }
    } else {
        let text = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("failed to read {}: {e}", path.display());
                return ExitCode::from(1);
            }
        };
        match parse_ascii_xyz_pts(&text) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("point cloud parse error: {e}");
                return ExitCode::from(1);
            }
        }
    };
    let opts = RansacOptions {
        voxel_size_m: voxel_m,
        max_planes,
        dist_threshold_m: dist_tol_m,
        ..RansacOptions::default()
    };
    let rep = match analyze_point_cloud(&cloud, &opts) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("scan-to-bim error: {e}");
            return ExitCode::from(1);
        }
    };
    if let Some(rcp_p) = out_rcp
        && let Err(e) = std::fs::write(&rcp_p, rep.candidate_dsl.as_bytes())
    {
        eprintln!("failed to write {}: {e}", rcp_p.display());
        return ExitCode::from(1);
    }
    match format.as_str() {
        "json" => println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default()),
        _ => print!("{}", scan_report_to_markdown(&rep)),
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
            println!(
                "{}",
                serde_json::to_string_pretty(&info).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rvt-inspect error: {e}");
            ExitCode::from(1)
        }
    }
}

fn cmd_ifc_import(args: &[String]) -> ExitCode {
    let mut in_path: Option<PathBuf> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" | "-o" => {
                i += 1;
                out_path = args.get(i).map(PathBuf::from);
            }
            p if !p.starts_with('-') => in_path = Some(PathBuf::from(p)),
            other => {
                eprintln!("unknown flag: {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    let Some(path) = in_path else {
        eprintln!("usage: revcraft ifc-import <file.ifc> [--out model.glb|sheet.pdf|plan.svg]");
        return ExitCode::from(2);
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("failed to read {}: {e}", path.display());
            return ExitCode::from(1);
        }
    };
    let model = ifc::import_ifc4(&text);
    println!(
        "Imported IFC project=\"{}\" levels={} walls={} doors={} windows={} floors={} rooms={} columns={} beams={} ducts={} pipes={}",
        model.project_name,
        model.levels.len(),
        model.walls.len(),
        model.doors.len(),
        model.windows.len(),
        model.floors.len(),
        model.rooms.len(),
        model.columns.len(),
        model.beams.len(),
        model.ducts.len(),
        model.pipes.len(),
    );
    if let Some(out) = out_path {
        let ext = out
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let bytes = match ext.as_str() {
            "glb" => glb::export_glb(&model),
            "svg" => svg::draw_floor_plan_svg(&model, None).into_bytes(),
            "pdf" => pdf::export_sheet_pdf(&model, None, pdf::SheetSize::ArchD),
            "json" => serde_json::to_vec_pretty(&model).unwrap_or_default(),
            other => {
                eprintln!("unsupported --out format for ifc-import: {other}");
                return ExitCode::from(2);
            }
        };
        if let Err(e) = std::fs::write(&out, &bytes) {
            eprintln!("failed to write {}: {e}", out.display());
            return ExitCode::from(1);
        }
        println!("Wrote {} ({} bytes)", out.display(), bytes.len());
    }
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
