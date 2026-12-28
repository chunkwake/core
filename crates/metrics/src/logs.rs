//! Хвост серверного лога для дашборда.
//!
//! Сервер пишет `logs/latest.log` (см. `init_logging` в `chunkwake-server`),
//! а дашборд показывает последние строки во вкладке «Логи». Читаем только
//! хвост файла: лог может быть большим, а браузеру всё равно нужны последние
//! сотни строк. ANSI-последовательности из консольного формата срезаем — в
//! HTML они не нужны.

use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Сколько последних строк отдаём по умолчанию.
pub const DEFAULT_LINES: usize = 400;
/// Верхняя граница строк в одном ответе.
pub const MAX_LINES: usize = 2000;
/// Больше этого хвоста файла не читаем: 512 КиБ.
pub const MAX_TAIL_BYTES: usize = 512 * 1024;

/// Последние строки лога и метаданные файла.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LogTail {
    /// Источник логов вообще подключён к HTTP-серверу.
    pub enabled: bool,
    /// Файл лога существует.
    pub exists: bool,
    /// Строки от старых к новым, уже без ANSI.
    pub lines: Vec<String>,
    /// В файле есть строки старше попавших в ответ.
    pub truncated: bool,
    /// Размер файла в байтах.
    pub size: u64,
    /// Время изменения файла, секунды Unix (0 — нет файла).
    pub modified: u64,
    /// Человекочитаемая причина, если файл не прочитался.
    #[serde(default)]
    pub error: Option<String>,
}

/// Читает последние `max_lines` строк файла `path`.
///
/// Отсутствие файла — не ошибка: сервер мог ещё не успеть создать лог.
pub fn tail(path: &Path, max_lines: usize) -> LogTail {
    let max_lines = max_lines.clamp(1, MAX_LINES);
    let mut out = LogTail {
        enabled: true,
        ..LogTail::default()
    };
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return out,
        Err(_) => {
            out.error = Some("файл лога недоступен".into());
            return out;
        }
    };
    out.exists = true;
    out.size = meta.len();
    out.modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    if meta.len() == 0 {
        return out;
    }

    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(_) => {
            out.error = Some("не удалось открыть файл лога".into());
            return out;
        }
    };
    // Читаем с конца, но не больше MAX_TAIL_BYTES: начало длинного файла
    // браузеру не нужно, а память и диск бережём.
    let start = meta.len().saturating_sub(MAX_TAIL_BYTES as u64);
    if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        out.error = Some("не удалось прочитать файл лога".into());
        return out;
    }
    let mut buf = Vec::new();
    if file
        .take(MAX_TAIL_BYTES as u64)
        .read_to_end(&mut buf)
        .is_err()
    {
        out.error = Some("не удалось прочитать файл лога".into());
        return out;
    }
    // Если читали не с начала файла, первый фрагмент почти наверняка
    // обрезан посередине строки — выбрасываем его до ближайшего перевода.
    let slice = if start > 0 {
        match buf.iter().position(|&b| b == b'\n') {
            Some(pos) => &buf[pos + 1..],
            None => &buf[buf.len()..],
        }
    } else {
        &buf[..]
    };
    let raw = String::from_utf8_lossy(slice);
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw.as_ref());
    if raw.is_empty() {
        out.truncated = start > 0;
        return out;
    }
    let mut lines: Vec<String> = raw
        .split('\n')
        .map(|line| strip_ansi(line.strip_suffix('\r').unwrap_or(line)))
        .collect();
    // Перевод строки в конце файла — не отдельная пустая строка.
    if raw.ends_with('\n') {
        lines.pop();
    }
    let too_many = lines.len() > max_lines;
    if too_many {
        lines.drain(..lines.len() - max_lines);
    }
    out.truncated = start > 0 || too_many;
    out.lines = lines;
    out
}

/// Убирает ANSI-последовательности (цвета консоли) из строки.
fn strip_ansi(input: &str) -> String {
    if !input.contains('\u{1b}') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            // CSI: ESC [ параметры... финальный байт @..~
            Some('[') => {
                chars.next();
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            // OSC: ESC ] ... BEL или ESC \
            Some(']') => {
                chars.next();
                while let Some(next) = chars.next() {
                    if next == '\u{07}' {
                        break;
                    }
                    if next == '\u{1b}' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "chunkwake-logs-{name}-{}-{unique}.log",
            std::process::id()
        ))
    }

    #[test]
    fn missing_file_is_not_an_error() {
        let path = temp_path("missing");
        let tail = tail(&path, 10);
        assert!(tail.enabled);
        assert!(!tail.exists);
        assert!(tail.lines.is_empty());
        assert!(tail.error.is_none());
        assert_eq!(tail.size, 0);
    }

    #[test]
    fn returns_last_lines_and_marks_truncated() {
        let path = temp_path("tail");
        std::fs::write(&path, "one\ntwo\nthree\nfour\n").unwrap();
        let tail = tail(&path, 2);
        assert!(tail.exists);
        assert_eq!(tail.lines, ["three", "four"]);
        assert!(tail.truncated, "старые строки не попали в ответ");
        assert_eq!(tail.size, 19);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn short_file_is_not_truncated_and_keeps_unterminated_line() {
        let path = temp_path("short");
        std::fs::write(&path, "alpha\nbeta").unwrap();
        let tail = tail(&path, 10);
        assert_eq!(tail.lines, ["alpha", "beta"]);
        assert!(!tail.truncated);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn strips_crlf_ansi_and_bom() {
        let path = temp_path("ansi");
        let mut file = std::fs::File::create(&path).unwrap();
        write!(
            file,
            "\u{feff}\x1b[32m2026-12-28 10:00:00  INFO hello\x1b[0m\r\n\
             \x1b[31m2026-12-28 10:00:01 ERROR boom\x1b[0m\r\n"
        )
        .unwrap();
        drop(file);
        let tail = tail(&path, 10);
        assert_eq!(
            tail.lines,
            [
                "2026-12-28 10:00:00  INFO hello",
                "2026-12-28 10:00:01 ERROR boom"
            ]
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn huge_file_reads_tail_from_line_boundary() {
        let path = temp_path("huge");
        {
            let mut file = std::fs::File::create(&path).unwrap();
            for i in 0..5000 {
                let filler = "x".repeat(180);
                writeln!(file, "{i:05} {filler}").unwrap();
            }
        }
        let tail = tail(&path, 3);
        assert_eq!(tail.lines.len(), 3);
        assert!(tail.truncated);
        assert!(tail.lines[2].starts_with("04999 "));
        assert!(tail.lines[1].starts_with("04998 "));
        assert!(tail.lines[0].starts_with("04997 "));
        assert!(tail.lines.iter().all(|line| line.len() == 186));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn clamps_line_limit() {
        let path = temp_path("clamp");
        std::fs::write(&path, "a\nb\nc\n").unwrap();
        assert_eq!(tail(&path, 0).lines, ["c"]);
        let _ = std::fs::remove_file(&path);
        assert!(!LogTail::default().enabled);
    }
}
