//! Vector PostScript and EPS through Ghostscript, when the user has it installed.
//!
//! Ghostscript is AGPL-licensed, so PdfXraft never ships or links it: it is found on the machine
//! and run as a separate program (`-sDEVICE=ps2write` / `eps2write`) on a temporary copy of the
//! document, and the result is read back. Without it, [`super::Exporter::postscript`] makes the
//! file from page images.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::PostScriptKind;

/// The longest a conversion may run before it is stopped.
const TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// The program names tried on `PATH`, in order.
const NAMES: &[&str] = &["gswin64c.exe", "gswin32c.exe", "gs"];

/// Where Ghostscript usually is when it is not on `PATH`: each is a folder, and on Windows the
/// versioned folders inside it (`gs10.05.1`) are searched, newest first.
fn install_folders() -> Vec<PathBuf> {
    let mut v = Vec::new();
    for var in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(var) {
            v.push(PathBuf::from(base).join("gs"));
        }
    }
    for fixed in ["/usr/bin", "/usr/local/bin", "/opt/homebrew/bin", "/opt/local/bin", "/snap/bin"] {
        v.push(PathBuf::from(fixed));
    }
    v
}

/// Every place the program may be, in the order to try them: the user's own choice first.
fn candidates(configured: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(p) = configured.filter(|p| !p.as_os_str().is_empty()) {
        out.push(p.to_path_buf());
    }
    // For the command-line tool and for machines where it is in none of the usual places.
    if let Some(p) = std::env::var_os("PDFCRAFT_GHOSTSCRIPT").filter(|p| !p.is_empty()) {
        out.push(PathBuf::from(p));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in NAMES {
                out.push(dir.join(name));
            }
        }
    }
    for folder in install_folders() {
        for name in NAMES {
            out.push(folder.join(name));
        }
        // Windows: gs\gs10.05.1\bin\gswin64c.exe, newest version first.
        if let Ok(rd) = std::fs::read_dir(&folder) {
            let mut versions: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect();
            versions.sort();
            for dir in versions.into_iter().rev() {
                for name in NAMES {
                    out.push(dir.join("bin").join(name));
                }
            }
        }
    }
    out
}

/// The first of `paths` that is a file and for which `works` says it is Ghostscript.
fn first_working(paths: impl IntoIterator<Item = PathBuf>, works: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    paths.into_iter().find(|p| p.is_file() && works(p))
}

/// Whether `text` (what `gs --version` prints) is a version number such as `10.05.1`.
fn looks_like_version(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty() && t.len() < 24 && t.chars().all(|c| c.is_ascii_digit() || c == '.') && t.chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// The longest `program --version` may take before the program is taken for not being Ghostscript.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// Runs `program --version` and returns the version it prints, if it is Ghostscript.
pub fn version(program: &Path) -> Option<String> {
    let mut child = Command::new(program).arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait().ok()? {
            Some(s) => break s,
            None if started.elapsed() > VERSION_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let mut text = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut text).ok()?;
    (status.success() && looks_like_version(&text)).then(|| text.trim().to_string())
}

/// Ghostscript on this machine: `configured` (Preferences) if it runs, else the program the
/// `PDFCRAFT_GHOSTSCRIPT` variable names, else the first working one on `PATH` or in a usual
/// install folder. `None` when there is none.
pub fn find(configured: Option<&Path>) -> Option<PathBuf> {
    first_working(candidates(configured), |p| version(p).is_some())
}

/// The command-line arguments that turn `input` into `output`. `pages` are 1-based page numbers
/// (empty: all of them); EPS is one page.
fn arguments(kind: PostScriptKind, pages: &[usize], input: &Path, output: &Path) -> Vec<OsString> {
    let device = match kind {
        PostScriptKind::Ps => "ps2write",
        PostScriptKind::Eps => "eps2write",
    };
    let mut a: Vec<OsString> = ["-q", "-dBATCH", "-dNOPAUSE", "-dSAFER", "-dNOPROMPT"].iter().map(OsString::from).collect();
    a.push(format!("-sDEVICE={device}").into());
    if !pages.is_empty() {
        let list: Vec<String> = pages.iter().map(|p| (p + 1).to_string()).collect();
        a.push(format!("-sPageList={}", list.join(",")).into());
    }
    let mut out = OsString::from("-sOutputFile=");
    out.push(output);
    a.push(out);
    a.push("-f".into());
    a.push(input.into());
    a
}

/// A folder of our own in the temp folder, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, String> {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("pdfxraft-ps-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The PDF `pdf` (a whole file) as PostScript or EPS made by the Ghostscript at `program`.
/// `pages` are 0-based (empty: all). The file is built in a scratch folder, read back and
/// removed; a program that fails or runs past the time limit is an error saying what it printed.
pub fn convert(program: &Path, pdf: &[u8], kind: PostScriptKind, pages: &[usize]) -> Result<Vec<u8>, String> {
    if kind == PostScriptKind::Eps && pages.len() != 1 {
        return Err(format!("an EPS file holds one page, {} were chosen", pages.len()));
    }
    let scratch = Scratch::new()?;
    let (input, output) = (scratch.0.join("in.pdf"), scratch.0.join(format!("out.{}", kind.extension())));
    std::fs::write(&input, pdf).map_err(|e| format!("{}: {e}", input.display()))?;
    let mut child = Command::new(program)
        .args(arguments(kind, pages, &input, &output))
        .current_dir(&scratch.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", program.display()))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None if started.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Ghostscript did not finish in {} minutes", TIMEOUT.as_secs() / 60));
            }
            None => std::thread::sleep(Duration::from_millis(25)),
        }
    };
    if !status.success() {
        let mut said = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut e, &mut said);
        }
        let said: String = said.lines().filter(|l| !l.trim().is_empty()).take(3).collect::<Vec<_>>().join(" / ");
        return Err(format!("Ghostscript stopped ({status}){}", if said.is_empty() { String::new() } else { format!(": {said}") }));
    }
    std::fs::read(&output).map_err(|e| format!("Ghostscript wrote no {} file: {e}", kind.label()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_number_is_told_from_anything_else() {
        for ok in ["10.05.1\n", "9.56.1", "10.0"] {
            assert!(looks_like_version(ok), "{ok:?}");
        }
        for bad in ["", "\n", "Microsoft Windows [Version 10.0]", "v10.1", "10.1; rm -rf", &"1".repeat(40)] {
            assert!(!looks_like_version(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_users_choice_is_tried_first_and_an_empty_one_is_ignored() {
        let mine = PathBuf::from("/opt/mine/gs");
        assert_eq!(candidates(Some(&mine)).first(), Some(&mine));
        assert_ne!(candidates(Some(Path::new(""))).first(), Some(&PathBuf::from("")));
        assert!(candidates(None).len() >= NAMES.len());
    }

    #[test]
    fn the_first_program_that_exists_and_works_is_chosen() {
        let dir = std::env::temp_dir().join(format!("pdfxraft-gs-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        for f in [&a, &b, &c] {
            std::fs::write(f, b"x").unwrap();
        }
        let missing = dir.join("missing");
        let broken = a.clone();
        let works = |p: &Path| p != broken;
        assert_eq!(
            first_working([missing.clone(), a.clone(), b.clone(), c.clone()], works),
            Some(b.clone()),
            "skips a missing file and a broken program"
        );
        assert_eq!(first_working([missing, a], works), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_arguments_name_the_device_the_pages_and_both_files_without_a_shell() {
        let args: Vec<String> = arguments(PostScriptKind::Ps, &[0, 2, 3], Path::new("in x.pdf"), Path::new("out.ps"))
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"-sDEVICE=ps2write".to_string()) && args.contains(&"-dSAFER".to_string()));
        assert!(args.contains(&"-sPageList=1,3,4".to_string()));
        assert_eq!(args.last().map(String::as_str), Some("in x.pdf"), "the input stays one argument");
        assert!(args.contains(&"-sOutputFile=out.ps".to_string()));
        let eps = arguments(PostScriptKind::Eps, &[], Path::new("i.pdf"), Path::new("o.eps"));
        assert!(eps.iter().any(|a| a == "-sDEVICE=eps2write") && !eps.iter().any(|a| a.to_string_lossy().starts_with("-sPageList")));
    }

    #[test]
    fn eps_needs_exactly_one_page_before_anything_runs() {
        assert!(convert(Path::new("/no/such/gs"), b"%PDF-1.4", PostScriptKind::Eps, &[0, 1]).is_err());
        let err = convert(Path::new("/no/such/gs"), b"%PDF-1.4", PostScriptKind::Ps, &[]).unwrap_err();
        assert!(err.contains("/no/such/gs"), "{err}");
    }

    /// With a real Ghostscript on the machine, a one-page PDF comes back as PostScript that
    /// starts with the DSC header. Skipped when there is none.
    #[test]
    fn a_real_ghostscript_makes_vector_postscript() {
        let Some(gs) = find(None) else { return };
        let pdf = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 100 100]>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/Contents 4 0 R>>endobj\n4 0 obj<</Length 24>>stream\n0 0 50 50 re f\nendstream endobj\ntrailer<</Root 1 0 R>>\n%%EOF";
        let ps = convert(&gs, pdf, PostScriptKind::Ps, &[]).unwrap();
        assert!(ps.starts_with(b"%!PS-Adobe"), "{:?}", String::from_utf8_lossy(&ps[..ps.len().min(40)]));
        let eps = convert(&gs, pdf, PostScriptKind::Eps, &[0]).unwrap();
        assert!(eps.starts_with(b"%!PS-Adobe") && String::from_utf8_lossy(&eps).contains("EPSF"));
    }
}
