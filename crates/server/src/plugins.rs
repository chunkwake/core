//! Что видно о плагинах до запуска JVM.

use std::path::Path;

/// Есть ли в `plugins/` jar с `bootstrapper:` в `paper-plugin.yml`: такому
/// плагину JVM нужна раньше реестров.
pub(crate) fn has_bootstrapper(plugins: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(plugins) else {
        return false;
    };
    entries.filter_map(Result::ok).any(|entry| {
        let path = entry.path();
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
            && declares_bootstrapper(&path)
    })
}

fn declares_bootstrapper(jar: &Path) -> bool {
    let Ok(file) = std::fs::File::open(jar) else {
        return false;
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return false;
    };
    let Ok(mut entry) = archive.by_name("paper-plugin.yml") else {
        return false;
    };
    let mut text = String::new();
    std::io::Read::read_to_string(&mut entry, &mut text).is_ok() && has_key(&text)
}

/// Ключ верхнего уровня `bootstrapper`.
fn has_key(yml: &str) -> bool {
    yml.lines().any(|line| {
        line.trim_start_matches('\u{feff}')
            .starts_with("bootstrapper:")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_top_level_key_counts() {
        assert!(has_key("name: A\nbootstrapper: a.B\n"));
        assert!(!has_key("name: A\n# bootstrapper: a.B\n"));
        assert!(!has_key("dependencies:\n  bootstrapper: {}\n"));
    }
}
