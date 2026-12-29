// SPDX-License-Identifier: MPL-2.0
//! What the app did, in a file of its own that never grows far.
#[cfg(test)]
mod tests {
    use super::*;

    fn all(folder: &Path) -> String {
        let mut names: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        names.sort();
        let read = |p: &PathBuf| std::fs::read_to_string(p).unwrap();
        names.iter().map(read).collect()
    }

    #[test]
    fn the_log_has_the_event_and_none_of_the_words_of_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let canary = "canary-7f3a";
        let log = FileLog::new(dir.path(), LARGEST).unwrap();
        tracing::subscriber::with_default(log, || {
            let span = tracing::info_span!("save", format = "odg", file = canary, pages = 2);
            span.in_scope(|| {
                tracing::info!(bytes = 512, ok = true, path = %canary, "wrote a diagram");
                tracing::warn!(error = format!("{canary} is locked"), "could not save");
                tracing::debug!(label = canary, "not in the log");
            });
            tracing::info!(target: "another_library", "not in the log");
        });
        let text = all(dir.path());
        assert!(!text.contains(canary), "{text}");
        assert!(!text.contains("not in the log"));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].contains(" INFO "));
        assert!(lines[0].contains("save{format=odg pages=2}"), "{text}");
        assert!(lines[0].contains("wrote a diagram bytes=512 ok=true"));
        assert!(lines[1].contains(" WARN ") && lines[1].contains("could not save"));
        // What was left out is said, but not what it was.
        assert!(lines[1].contains("error=…"));
    }

    #[test]
    fn the_log_starts_anew_when_it_is_full() {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            let log = FileLog::new(dir.path(), 2_000).unwrap();
            tracing::subscriber::with_default(log, || {
                for i in 0..200 {
                    tracing::info!(i, "a line");
                }
            });
        }
        let sizes: Vec<u64> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .collect();
        assert_eq!(sizes.len(), KEPT + 1, "{sizes:?}");
        assert!(sizes.iter().all(|s| *s <= 2_000), "{sizes:?}");
        let newest = std::fs::read_to_string(dir.path().join(NAME)).unwrap();
        assert!(newest.trim_end().ends_with("i=199"), "{newest}");
    }

    #[test]
    fn a_time_is_written_in_utc() {
        let at = |s| stamp(std::time::UNIX_EPOCH + std::time::Duration::from_secs(s));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_826_154), "2000-02-29T12:09:14Z");
        assert_eq!(at(1_798_502_399), "2026-12-28T23:59:59Z");
    }
}
