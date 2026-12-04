use std::fs;
use std::path::{Path, PathBuf};

fn scan_roots(root: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if root.is_file() {
        if root.extension().and_then(|extension| extension.to_str()) == Some("rs") {
            paths.push(root.to_path_buf());
        }
        return paths;
    }
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            paths.extend(scan_roots(&entry.path()));
        }
    }
    paths
}

#[test]
fn native_ui_sources_have_no_bare_icons_fonts_or_color_constructors() {
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let roots = [
        crate_root.join("src/ui"),
        crate_root.join("src/chart"),
        crate_root.join("src/workspace"),
    ];

    let mut offenders = Vec::new();
    for root in roots {
        for path in scan_roots(&root) {
            let source = fs::read_to_string(&path).expect("read Rust source");
            for forbidden in [
                "FontId::proportional",
                "FontId::monospace",
                "Color32::from_rgb",
                "Color32::from_rgba",
                "Color32::from_black_alpha",
                "Color32::LIGHT_RED",
                "Color32::YELLOW",
                "Color32::RED",
                "×",
                "—",
                "●",
                "○",
                "▾",
                "▸",
                "↑",
                "↓",
            ] {
                if source.contains(forbidden) {
                    offenders.push(format!("{}: {}", path.display(), forbidden));
                }
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "U1 UI compliance offenders:\n{}",
        offenders.join("\n")
    );
}
