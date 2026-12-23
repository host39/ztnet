use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The path of a program the member typed, or the name of a command.
pub fn find_program(text: &str) -> Result<PathBuf, String> {
    let search = std::env::var_os("PATH").unwrap_or_default();
    // Explorer's Copy as path adds quotes.
    find(text.trim_matches('"'), &search)
}

fn find(text: &str, search: &std::ffi::OsStr) -> Result<PathBuf, String> {
    let path = Path::new(text);
    if path.is_absolute() {
        return Ok(path.into());
    }
    if text.is_empty() || text.contains(['\\', '/']) {
        return Err(
            r"Enter a full path, such as C:\Program Files\Example\app.exe, or the name of a command"
                .into(),
        );
    }
    std::env::split_paths(search)
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| [folder.join(text), folder.join(format!("{text}.exe"))])
        .find(|path| path.is_file())
        .ok_or_else(|| format!("There is no command {text}. Enter its full path"))
}

/// The real path, because Windows names a running program by it.
pub fn resolve(path: &Path) -> Result<String, String> {
    let failed = |error: std::io::Error| format!("{}: {error}", path.display());
    let real = fs::canonicalize(path).map_err(failed)?;
    let wrong = || format!("{} is not a program", path.display());
    let text = real
        .to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
        .ok_or_else(|| format!("{} is not on a disk of this computer", path.display()))?;
    if text.starts_with("UNC\\") {
        return Err(format!(
            "{} is on another computer. Copy it to this one first",
            path.display()
        ));
    }
    let program = real
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
    if !program || !real.is_file() {
        return Err(wrong());
    }
    let mut start = Vec::new();
    fs::File::open(&real)
        .and_then(|file| file.take(2).read_to_end(&mut start))
        .map_err(failed)?;
    if start != b"MZ" {
        return Err(wrong());
    }
    Ok(text.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_programs_by_path_and_by_name() {
        let system = Path::new(r"C:\Windows\System32");
        let search = std::env::join_paths([Path::new("bin"), system]).expect("paths");
        assert_eq!(
            find(r"D:\Games\Game.exe", &search),
            Ok(r"D:\Games\Game.exe".into())
        );
        assert_eq!(find("curl", &search), Ok(system.join("curl.exe")));
        for wrong in ["", r"Games\Game.exe", r"\Game.exe", "no-such-command"] {
            assert!(find(wrong, &search).is_err(), "{wrong}");
        }
    }

    #[test]
    fn takes_the_real_file_of_a_program() {
        let real = resolve(Path::new(r"c:\windows\system32\CURL.EXE"));
        assert_eq!(
            real.map(|path| path.to_lowercase()),
            Ok(r"c:\windows\system32\curl.exe".into())
        );
        for wrong in [
            r"C:\Windows\System32",
            r"C:\Windows\win.ini",
            r"C:\missing.exe",
        ] {
            assert!(resolve(Path::new(wrong)).is_err(), "{wrong}");
        }
    }
}
