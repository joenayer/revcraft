use revcraft_engine::Session;
use revcraft_formats::{dxf, glb, ifc, png_render, svg};
use revcraft_lang::{GRAMMAR_GBNF, eval_script};

#[test]
fn full_multidiscipline_bim_pipeline() {
    let script = include_str!("../../../examples/two_story_office.rcp");
    let mut session = Session::new();
    let obs = eval_script(&mut session, script, true).unwrap();
    assert!(obs.ok, "expected strict ok, got: {}", obs.text);
    assert!(obs.watertight_ok);
    assert_eq!(obs.clashes, 0, "expected 0 clashes: {:?}", obs.issues);
    assert!(obs.total_elements >= 30);

    // Verify parametric family formula resolution: Height = Width * 0.42 = 1.8 * 0.42 = 0.756
    let desk = session.model().instances.get("Desk_01").unwrap();
    assert!((desk.resolved_params["Height"] - 0.756).abs() < 1e-6);

    // Verify IFC4X3 STEP export & round-trip import
    let step = ifc::export_ifc4(session.model());
    assert!(step.contains("FILE_SCHEMA(('IFC4X3_ADD2'));"));
    assert!(step.contains("IFCWALL"));
    assert!(step.contains("IFCRELVOIDSELEMENT"));
    assert!(step.contains("IFCDOOR"));
    assert!(step.contains("IFCWINDOW"));
    assert!(step.contains("IFCDUCTSEGMENT"));
    assert!(step.contains("IFCPIPESEGMENT"));
    let reimported = ifc::import_ifc4(&step);
    assert_eq!(reimported.levels.len(), 3);
    assert_eq!(reimported.walls.len(), 5);

    // Verify GLB binary magic & size
    let glb_bytes = glb::export_glb(session.model());
    assert_eq!(&glb_bytes[0..4], b"glTF");
    assert!(glb_bytes.len() > 2000);

    // Verify DXF layers
    let dxf_str = dxf::export_dxf(session.model(), Some("L1"));
    assert!(dxf_str.contains("A-WALL"));
    assert!(dxf_str.contains("S-GRID"));
    assert!(dxf_str.contains("M-DUCT"));

    // Verify SVG architectural floor plan (XML-escaped room name)
    let svg_str = svg::draw_floor_plan_svg(session.model(), Some("L1"));
    assert!(svg_str.contains("<svg"));
    assert!(svg_str.contains("Lobby &amp; Gallery"));
    assert!(!svg_str.contains("Lobby & Gallery"));
    assert!(svg_str.contains("wallHatch"));

    // Verify headless PNG 3D software render magic
    let png_bytes = png_render::render_model_png(session.model(), 256, png_render::RenderView::Iso);
    assert_eq!(
        &png_bytes[0..8],
        &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
    );
    assert!(png_bytes.len() > 1000);
}

#[test]
fn detects_mep_structural_clash_and_rolls_back_on_strict_error() {
    let mut session = Session::new();
    let base = r#"
level("L1", 0.0)
wall("W1", (0, 0), (10, 0), level="L1", h=3.0)
beam("B1", (0, 0, 3.0), (10, 0, 3.0), level="L1", w=0.4, d=0.5)
duct("D_CLASH", (2, -1, 2.75), (2, 1, 2.75), level="L1", w=0.4, h=0.3)
"#;
    let obs = eval_script(&mut session, base, true).unwrap();
    assert!(obs.ok); // clash is Warning
    assert_eq!(
        obs.clashes, 1,
        "expected 1 hard clash between B1 and D_CLASH"
    );

    // Checkpoint & strict failure auto-rollback (door extending beyond wall)
    session.checkpoint("clean");
    let bad = r#"door("D_OOB", host="W1", at=9.5, w=1.5, h=2.1)"#;
    let obs_bad = eval_script(&mut session, bad, true).unwrap();
    assert!(!obs_bad.ok);
    assert!(!session.model().doors.contains_key("D_OOB"));

    // Verify explicit CoW rollback
    session.rollback("clean").unwrap();
    assert!(session.model().walls.contains_key("W1"));
}

#[test]
fn gbnf_grammar_is_present() {
    assert!(GRAMMAR_GBNF.contains("pipe-op"));
    assert!(GRAMMAR_GBNF.contains("fn-name"));
}
