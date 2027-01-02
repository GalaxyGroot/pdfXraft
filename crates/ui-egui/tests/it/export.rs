//! Export a PDF ▸ Image and Text from the real shell (egui_kittest).

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_ui_egui::PdfCraftApp;

const FIXTURE: &[u8] = b"%PDF-1.7
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 100] >> endobj
3 0 obj << /Type /Page /Parent 2 0 R >> endobj
4 0 obj << /Type /Page /Parent 2 0 R >> endobj
trailer << /Root 1 0 R >>
%%EOF";

#[test]
fn export_dialogs_write_images_and_text() {
    let dir = std::env::temp_dir().join(format!("pdfcraft-export-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.clone();
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(move |_cc| {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        app.open_bytes("doc.pdf", None, FIXTURE.to_vec()).unwrap();
        app.export_dir_override = Some(d.to_string_lossy().into_owned());
        app
    });
    h.run_steps(4);
    assert!(h.state_mut().execute("export.image"));
    h.run_steps(2);
    h.get_by_label("Export to Image");
    h.get_by_label("Export").click();
    h.run_steps(4);
    assert!(dir.join("doc_page_1.png").exists() && dir.join("doc_page_2.png").exists());
    h.get_by_label_contains("Exported 2 images");
    assert!(h.state_mut().execute("export.text"));
    h.run_steps(2);
    h.get_by_label("Export").click();
    h.run_steps(4);
    assert!(dir.join("doc.txt").exists());
    // Export all images: this document has none, and says so.
    assert!(h.state_mut().execute("export.all_images"));
    h.run_steps(2);
    h.get_by_label("Export All Images");
    h.get_by_label("Export").click();
    h.run_steps(4);
    h.get_by_label_contains("Exported 0 images");
}

#[test]
fn the_postscript_dialog_writes_a_print_file_and_holds_eps_to_one_page() {
    let dir = std::env::temp_dir().join(format!("pdfcraft-export-ps-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.clone();
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(move |_cc| {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        app.open_bytes("doc.pdf", None, FIXTURE.to_vec()).unwrap();
        app.export_dir_override = Some(d.to_string_lossy().into_owned());
        app
    });
    h.run_steps(4);
    // Page pictures, whether or not this machine has Ghostscript.
    h.state_mut().export_draft.ps_vector = false;
    assert!(h.state_mut().execute("export.ps"));
    h.run_steps(2);
    h.get_by_label("Export to PostScript / EPS");
    h.get_by_label("Export").click();
    h.run_steps(4);
    let ps = std::fs::read_to_string(dir.join("doc.ps")).unwrap();
    assert!(ps.starts_with("%!PS-Adobe-3.0\n") && ps.contains("%%Pages: 2\n"));
    h.get_by_label_contains("Exported 2 pages as PostScript");
    // With Ghostscript (when installed) the same dialog makes vector PostScript, and says so.
    h.state_mut().export_draft.ps_vector = true;
    let found = pdfcraft_engine::export::ghostscript::find(None).is_some();
    let _ = std::fs::remove_file(dir.join("doc.ps"));
    assert!(h.state_mut().execute("export.ps"));
    h.run_steps(2);
    h.get_by_label("Export").click();
    h.run_steps(4);
    let vector = std::fs::read(dir.join("doc.ps")).unwrap();
    assert!(vector.starts_with(b"%!PS-Adobe"));
    assert_eq!(String::from_utf8_lossy(&vector).contains("Ghostscript") || found, found, "a vector file only when Ghostscript was found");
    if found {
        h.get_by_label_contains("with Ghostscript");
    }
    // EPS holds one page: with both pages chosen the Export button does nothing.
    h.state_mut().export_draft.ps_kind = pdfcraft_engine::export::PostScriptKind::Eps;
    assert!(h.state_mut().execute("export.ps"));
    h.run_steps(2);
    h.get_by_label("Export").click();
    h.run_steps(4);
    assert!(!dir.join("doc.eps").exists(), "two pages cannot be one EPS file");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_ghostscript_location_is_kept_in_the_settings_and_a_bad_one_is_refused() {
    let mut app = PdfCraftApp::new();
    app.set_option("ghostscript", r"C:\gs\bin\gswin64c.exe").unwrap();
    let saved = app.persist();
    let mut again = PdfCraftApp::new();
    again.restore(&saved);
    assert_eq!(again.ghostscript, r"C:\gs\bin\gswin64c.exe");
    assert!(app.set_option("ghostscript", "gs\u{0}x").is_err(), "control characters are refused");
    app.set_option("ghostscript", "").unwrap();
    assert!(app.ghostscript.is_empty(), "empty means look for it");
}
