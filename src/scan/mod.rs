//! Bilgisayarda kurulu oyunları bulan tarayıcılar.

mod epic;
pub mod steam;
mod vdf;

use std::path::{Path, PathBuf};

use crate::db::Source;

/// Tarayıcının bulduğu kurulu bir oyun.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundGame {
    pub source_id: String,
    pub name: String,
    pub install_dir: PathBuf,
    pub exe_path: Option<PathBuf>,
    pub launch_uri: String,
    pub size_bytes: Option<u64>,
    pub cover_path: Option<PathBuf>,
    /// Kapak bilgisayarda değilse indirileceği adres.
    pub cover_url: Option<String>,
}

#[derive(Debug)]
pub struct SourceScan {
    pub source: Source,
    /// Mağaza istemcisi bu bilgisayarda bulundu mu?
    pub launcher_found: bool,
    pub games: Vec<FoundGame>,
    /// Kullanıcıya gösterilecek sorunlar.
    pub warnings: Vec<String>,
    /// Bütün kayıtlar okunabildi mi? Değilse listede olmayan oyunlar
    /// "kaldırılmış" sayılmaz.
    pub complete: bool,
}

impl SourceScan {
    fn new(source: Source) -> Self {
        Self {
            source,
            launcher_found: true,
            games: Vec::new(),
            warnings: Vec::new(),
            complete: true,
        }
    }

    fn launcher_missing(source: Source) -> Self {
        Self {
            launcher_found: false,
            ..Self::new(source)
        }
    }

    fn incomplete(&mut self, warning: String) {
        self.complete = false;
        self.warnings.push(warning);
    }
}

pub fn scan_all() -> Vec<SourceScan> {
    vec![steam::scan(), epic::scan()]
}

/// Mağazalar yolları karışık eğik çizgilerle yazar; Windows biçimine çevirir.
fn windows_path(raw: &str) -> PathBuf {
    let path = raw.replace('/', "\\");
    // "D:" tek başına sürücünün kökü değildir, "D:\" olmalı.
    if path.ends_with(':') {
        return PathBuf::from(path + "\\");
    }
    let trimmed = path.trim_end_matches('\\');
    if trimmed.ends_with(':') {
        PathBuf::from(format!("{trimmed}\\"))
    } else {
        PathBuf::from(trimmed)
    }
}

/// Klasördeki, adı koşula uyan dosyalar; ada göre sıralı.
fn files_matching(dir: &Path, matches: impl Fn(&str) -> bool) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if matches(&entry.file_name().to_string_lossy().to_lowercase()) {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_store_paths() {
        for (raw, expected) in [
            (
                "c:/program files (x86)/steam",
                "c:\\program files (x86)\\steam",
            ),
            ("D:\\Oyunlar/Hades\\", "D:\\Oyunlar\\Hades"),
            ("E:", "E:\\"),
            ("E:/", "E:\\"),
        ] {
            assert_eq!(windows_path(raw), PathBuf::from(expected));
        }
    }
}
