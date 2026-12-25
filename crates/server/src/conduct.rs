//! Кодекс поведения (`enable-code-of-conduct`) и ссылки сервера из настроек.

use crate::config::Properties;
use std::collections::BTreeMap;
use std::path::Path;

/// `DedicatedServer.readCodeOfConducts`: `codeofconduct/<язык>.txt`.
pub(crate) fn read(dir: &Path, props: &Properties) -> Result<BTreeMap<String, String>, String> {
    let mut codes = BTreeMap::new();
    if !props.enable_code_of_conduct {
        return Ok(codes);
    }
    let folder = dir.join("codeofconduct");
    let fail = |e: std::io::Error| format!("read {}: {e}", folder.display());
    for entry in std::fs::read_dir(&folder).map_err(fail)? {
        let path = entry.map_err(fail)?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let Some(language) = name.strip_suffix(".txt") else {
            continue;
        };
        if !path.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(fail)?;
        let text = text.lines().collect::<Vec<_>>().join("\n");
        codes.insert(language.to_lowercase(), strip_color(&text));
    }
    Ok(codes)
}

/// `StringUtil.stripColor`: коды `§x`.
fn strip_color(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '§'
            && chars
                .peek()
                .is_some_and(|n| "0123456789abcdefklmnor".contains(n.to_ascii_lowercase()))
        {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

/// `createServerLinks`: `bug-report-link` — ссылка вида `BUG_REPORT` (0).
pub(crate) fn server_links(props: &Properties) -> String {
    let url = props.bug_report_link.trim();
    if url.is_empty() {
        return String::new();
    }
    let lower = url.to_ascii_lowercase();
    if (lower.starts_with("http://") || lower.starts_with("https://"))
        && !url.contains(char::is_whitespace)
    {
        format!("t 0 {url}")
    } else {
        tracing::warn!("Failed to parse bug link {url}");
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_codes_only_when_enabled() {
        let dir = std::env::temp_dir().join(format!("cw-conduct-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("codeofconduct")).unwrap();
        std::fs::write(dir.join("codeofconduct/RU_ru.txt"), "§aПравила\r\nдва\r\n").unwrap();
        std::fs::write(dir.join("codeofconduct/readme.md"), "x").unwrap();
        let off = Properties::parse("").unwrap();
        assert!(read(&dir, &off).unwrap().is_empty());
        let on =
            Properties::parse("enable-code-of-conduct=true\nbug-report-link=https://a.example/b")
                .unwrap();
        let codes = read(&dir, &on).unwrap();
        assert_eq!(codes.len(), 1);
        assert_eq!(codes["ru_ru"], "Правила\nдва");
        assert_eq!(server_links(&on), "t 0 https://a.example/b");
        assert_eq!(server_links(&off), "");
        std::fs::remove_dir_all(dir).ok();
    }
}
