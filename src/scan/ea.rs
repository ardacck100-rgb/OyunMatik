//! EA app (eski adıyla Origin) ile kurulmuş oyunlar.
//!
//! EA'nın her oyunda bıraktığı `__Installer\installerdata.xml` dosyası oyunun
//! kimliğini, adını ve başlatılacak dosyasını yazar. Oyun klasörleri sistem
//! kaydından bulunur.

use std::path::Path;

use super::{FoundGame, SourceScan, UNINSTALL_KEYS, read_error};
use crate::db::Source;
use crate::platform::Record;
use crate::platform::stores::{self, store_path};

const PUBLISHER_KEYS: [&str; 6] = [
    "SOFTWARE\\WOW6432Node\\EA Games",
    "SOFTWARE\\EA Games",
    "SOFTWARE\\WOW6432Node\\EA Sports",
    "SOFTWARE\\EA Sports",
    "SOFTWARE\\WOW6432Node\\Electronic Arts",
    "SOFTWARE\\Electronic Arts",
];

pub fn scan() -> SourceScan {
    let mut scan = SourceScan::new(Source::Ea);
    let keys = PUBLISHER_KEYS.iter().chain(&UNINSTALL_KEYS);
    for record in keys.flat_map(|key| stores::registry(key)) {
        match read_game(&record) {
            Ok(Some(game)) => scan.add(game),
            Ok(None) => {}
            Err(problem) => scan.incomplete(problem),
        }
    }
    scan
}

/// Kayıt kurulu bir EA oyununa ait değilse `Ok(None)` döner.
fn read_game(record: &Record) -> Result<Option<FoundGame>, String> {
    let dir = ["Install Dir", "InstallDir", "InstallLocation"]
        .iter()
        .find_map(|key| record.text(key));
    let Some(install_dir) = dir.map(|dir| store_path(dir.trim_matches('"'))) else {
        return Ok(None);
    };
    let file = install_dir.join("__Installer").join("installerdata.xml");
    if !file.is_file() {
        return Ok(None);
    }
    let bytes =
        std::fs::read(&file).map_err(|error| read_error("EA app", &file, &error.to_string()))?;
    let xml = decode(&bytes);
    let Some(id) = elements(&xml, "contentID").next() else {
        return Ok(None); // Oyun değil, EA'nın ortak bir bileşeni.
    };
    let title = record.text("DisplayName").map(str::to_owned).or_else(|| {
        elements(&xml, "gameTitle")
            .next()
            .map(|(_, title)| unescape(title))
    });
    let folder = install_dir.file_name().unwrap_or_default();
    let exe_path = main_exe(&xml, &install_dir);
    let id = id.1.trim();
    Ok(Some(FoundGame {
        source_id: id.to_owned(),
        name: title.unwrap_or_else(|| folder.to_string_lossy().into_owned()),
        // Oyunun kendi dosyası gerekirse EA app'i açar. Adres yalnızca dosya
        // bulunamazsa kullanılır; EA bu adresi belgelemez.
        launch_uri: exe_path
            .is_none()
            .then(|| format!("origin2://game/launch?offerIds={id}")),
        exe_path,
        install_dir,
        ..FoundGame::default()
    }))
}

/// Deneme sürümü olmayan, diskte bulunan ilk başlatma dosyası; varsa 64 bitlik.
fn main_exe(xml: &str, install_dir: &Path) -> Option<std::path::PathBuf> {
    let flag = |launcher: &str, name: &str| {
        let mut values = elements(launcher, name);
        values.next().is_some_and(|(_, value)| value.trim() == "1")
    };
    let launchers = elements(xml, "launcher").filter(|(_, launcher)| !flag(launcher, "trial"));
    let mut found: Vec<_> = launchers
        .filter_map(|(_, launcher)| {
            let path = unescape(elements(launcher, "filePath").next()?.1);
            // "[HKEY_LOCAL_MACHINE\\SOFTWARE\\...\\Install Dir]oyun.exe"
            let file = path
                .rsplit(']')
                .next()?
                .trim()
                .trim_start_matches(['\\', '/']);
            let exe = install_dir.join(store_path(file));
            exe.is_file()
                .then(|| (!flag(launcher, "requires64BitOS"), exe))
        })
        .collect();
    found.sort_by_key(|(needs_32_bit, _)| *needs_32_bit);
    Some(found.into_iter().next()?.1)
}

/// Dosya eski oyunlarda UTF-16 yazılmıştır.
fn decode(bytes: &[u8]) -> String {
    let wide = |order: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks()
            .0
            .iter()
            .map(|pair| order(*pair))
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// `name` adlı öğelerin öznitelikleri ve içerikleri. Bu dosyada aynı adlı
/// öğeler iç içe geçmediği için tam bir XML okuyucusu gerekmez.
fn elements<'a>(xml: &'a str, name: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let (open, close) = (format!("<{name}"), format!("</{name}>"));
    let mut rest = xml;
    std::iter::from_fn(move || {
        loop {
            rest = &rest[rest.find(&open)? + open.len()..];
            // "<launcher", "<launchers>" öğesiyle karışmasın.
            if !rest.starts_with(|c: char| c == '>' || c == '/' || c.is_whitespace()) {
                continue;
            }
            let (attributes, after) = rest.split_once('>')?;
            rest = after;
            if attributes.ends_with('/') {
                continue;
            }
            let (inner, after) = after.split_once(&close)?;
            rest = after;
            return Some((attributes, inner));
        }
    })
}

fn unescape(text: &str) -> String {
    text.trim()
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::tests::record;
    use std::fs;

    const XML: &str = r#"<?xml version="1.0" encoding="utf-16"?>
<DiPManifest version="4.0">
  <contentIDs><contentID>1039093</contentID><contentID>2</contentID></contentIDs>
  <gameTitles><gameTitle locale="tr_TR">Sims &amp; Co</gameTitle></gameTitles>
  <runtime><launchers/>
    <launcher uid="1"><filePath>[HKEY_LOCAL_MACHINE\SOFTWARE\X\Install Dir]deneme.exe</filePath><trial>1</trial></launcher>
    <launcher uid="2"><filePath>[HKEY_LOCAL_MACHINE\SOFTWARE\X\Install Dir]oyun32.exe</filePath><trial>0</trial></launcher>
    <launcher uid="3"><filePath>[HKEY_LOCAL_MACHINE\SOFTWARE\X\Install Dir]oyun.exe</filePath><requires64BitOS>1</requires64BitOS></launcher>
  </runtime>
</DiPManifest>"#;

    #[test]
    fn reads_id_title_and_exe_from_the_manifest() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Sims");
        fs::create_dir_all(dir.join("__Installer")).unwrap();
        let path = dir.to_string_lossy();
        let entry = record("Sims", &[("Install Dir", &path)]);
        assert_eq!(read_game(&entry), Ok(None));

        let wide: Vec<u8> = XML.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let file = dir.join("__Installer/installerdata.xml");
        fs::write(&file, [&[0xFF, 0xFE][..], &wide].concat()).unwrap();
        let game = read_game(&entry).unwrap().unwrap();
        assert_eq!(
            (game.source_id.as_str(), game.name.as_str()),
            ("1039093", "Sims & Co")
        );
        let uri = game.launch_uri.as_deref();
        assert_eq!(uri, Some("origin2://game/launch?offerIds=1039093"));

        fs::write(&file, XML).unwrap();
        for exe in ["deneme.exe", "oyun32.exe"] {
            fs::write(dir.join(exe), "").unwrap();
        }
        let game = read_game(&entry).unwrap().unwrap();
        assert_eq!(game.exe_path, Some(dir.join("oyun32.exe")));
        assert_eq!(game.launch_uri, None);
        fs::write(dir.join("oyun.exe"), "").unwrap();
        let quoted = format!("\"{path}\"");
        let entry = record(
            "{1}",
            &[("InstallLocation", &quoted), ("DisplayName", "The Sims")],
        );
        let game = read_game(&entry).unwrap().unwrap();
        assert_eq!(
            (game.exe_path, game.name.as_str()),
            (Some(dir.join("oyun.exe")), "The Sims")
        );
        fs::write(&file, "<başka/>").unwrap();
        assert_eq!(read_game(&entry), Ok(None));
    }
}
